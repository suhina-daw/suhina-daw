// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Context menus the views share. Every entry is a command, the same the CLI and MCP run.

use egui::{Id, Key, Ui, Vec2};
use serde_json::json;
use suhina_engine::model::{
    AudioInput, ClipId, InputChannels, MidiInput, MidiPort, Monitor, Rgb, SceneId, TimeSignature, TrackId,
};

use crate::interaction::color_picker;
use crate::kit::widgets::Action;
use crate::kit::{menu, theme};
use crate::settings::keymap::shown;

/// What a track's menu needs to know.
pub struct TrackMenu<'a> {
    pub track: TrackId,
    pub name: &'a str,
    /// The color the track shows, outlined among the swatches.
    pub color: Rgb,
    pub is_group: bool,
    /// A folder: it has no mixer channel, so there is nothing to route.
    pub folder: bool,
    /// The sends it has and what it can send to; `None` for an FX track and a folder.
    pub sends: Option<(&'a [crate::interaction::grid::SendKnob], &'a [crate::interaction::outputs::SendTarget])>,
    /// The tracks selected in the view; grouping takes them when this track is one of them.
    pub selection: &'a [TrackId],
    /// The groups the track can move into, with their names.
    pub into: &'a [(TrackId, String)],
    /// Takes the track out of its group, one level up; `None` when it is in none.
    pub out: Option<Action>,
    /// For a track that plays notes: what it hears while armed, and the MIDI ports there are.
    pub midi: Option<(&'a MidiInput, &'a [String])>,
    /// For a track that plays notes: where its notes also go (MIDI To), the MIDI output ports
    /// there are, and the other tracks it can send to.
    pub midi_out: Option<MidiTo<'a>>,
    /// For a track that plays audio: its audio input, and the channels the input device has
    /// (0 while none is open).
    pub audio: Option<(&'a AudioInput, u16)>,
    /// Whole tracks have been copied, so Paste can add them (#919).
    pub tracks_copied: bool,
    /// The project's devices that read a key (sidechain), for Sidechain to.
    pub key_readers: &'a [KeyReader],
    /// Whether the track is frozen; `None` for one that cannot be (a group, return or folder).
    pub frozen: Option<bool>,
    /// The other selected tracks that Freeze or Unfreeze takes with this one ([`freeze_with`]).
    pub freeze_with: &'a [TrackId],
}

/// The tracks of `selection` that Freeze or Unfreeze on `track` takes with it: those that can be
/// frozen and are as it is. `frozen` says what [`TrackMenu::frozen`] does of a track. Nothing when
/// `track` is not selected.
pub fn freeze_with(track: TrackId, selection: &[TrackId], frozen: impl Fn(TrackId) -> Option<bool>) -> Vec<TrackId> {
    let now = frozen(track);
    if now.is_none() || !selection.contains(&track) {
        return Vec::new();
    }
    selection.iter().copied().filter(|t| *t != track && frozen(*t) == now).collect()
}

/// What a track's MIDI To menu offers (`docs/spec/midi-output.md`).
#[derive(Clone, Copy)]
pub struct MidiTo<'a> {
    pub output: &'a suhina_engine::model::MidiOutput,
    pub ports: &'a [String],
    /// Each other track that plays notes: id, name, and whether it is refused.
    pub tracks: &'a [(TrackId, String, bool)],
}

/// The tracks `track`'s MIDI To can name: every other track that plays notes, with whether it
/// is refused because its own MIDI output leads back to `track`.
pub fn midi_targets(project: &suhina_engine::model::Project, track: TrackId) -> Vec<(TrackId, String, bool)> {
    project
        .tracks
        .iter()
        .filter(|t| t.id != track && t.content.notes && !t.folder)
        .map(|t| (t.id, project.shown_track_name(t.id), project.midi_route_cycles(track, t.id)))
        .collect()
}

/// How a track's MIDI To reads: "No output", the port, or the track's name, with the channel.
pub fn midi_output_text(output: &suhina_engine::model::MidiOutput, tracks: &[(TrackId, String, bool)]) -> String {
    use suhina_engine::model::MidiTarget;
    let to = match &output.target {
        MidiTarget::Nothing => return "No output".to_string(),
        MidiTarget::Port(name) => name.clone(),
        MidiTarget::Track(id) => {
            tracks.iter().find(|(t, ..)| t == id).map_or_else(|| "Missing track".into(), |(_, n, _)| n.clone())
        }
    };
    match output.channel {
        Some(channel) => format!("{to} · Ch {channel}"),
        None => format!("{to} · All"),
    }
}

/// The choices of a track's MIDI To: none, each other track (grayed when it would send the
/// notes back round), each output port (and the one chosen, if it is not there now); then
/// every channel or one. A pick runs `track.setMidiOutput`.
pub fn midi_output_choices(ui: &mut Ui, track: TrackId, to: MidiTo<'_>, actions: &mut Vec<Action>) {
    use suhina_engine::model::MidiTarget;
    let output = to.output;
    let mut pick = |ui: &mut Ui, label: &str, on: bool, params: serde_json::Value| {
        if menu::item(ui, label, on).clicked() && !on {
            let mut params = params;
            params["track"] = json!(track.0);
            actions.push(Action::new("track.setMidiOutput", params));
            ui.close();
        }
    };
    pick(ui, "No output", output.target == MidiTarget::Nothing, json!({ "to": "none" }));
    if !to.tracks.is_empty() {
        menu::separator(ui);
        menu::heading(ui, "Tracks");
    }
    for (id, name, refused) in to.tracks {
        let on = output.target == MidiTarget::Track(*id);
        ui.add_enabled_ui(!*refused, |ui| {
            pick(ui, name, on, json!({ "to": format!("track:{}", id.0) }));
        })
        .response
        .on_disabled_hover_text("This track sends its notes back to this one");
    }
    menu::separator(ui);
    menu::heading(ui, "MIDI ports");
    let chosen = match &output.target {
        MidiTarget::Port(name) if !to.ports.contains(name) => Some(name),
        _ => None,
    };
    for name in to.ports.iter().chain(chosen) {
        let label = if Some(name) == chosen { format!("{name} (not connected)") } else { name.clone() };
        pick(ui, &label, output.target == MidiTarget::Port(name.clone()), json!({ "to": name }));
    }
    if to.ports.is_empty() && chosen.is_none() {
        menu::hint(ui, "No MIDI output port found");
    }
    menu::separator(ui);
    pick(ui, "All channels", output.channel.is_none(), json!({ "channel": 0 }));
    let cell = Vec2::new(((ui.available_width() - 6.0) / 4.0).max(40.0), theme::ROW);
    for row in 0..4u8 {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            for channel in row * 4 + 1..=row * 4 + 4 {
                let on = output.channel == Some(channel);
                ui.allocate_ui(cell, |ui| pick(ui, &format!("Ch {channel}"), on, json!({ "channel": channel })));
            }
        });
    }
}

/// A device that reads a key (sidechain), as a track's Sidechain to menu lists it.
#[derive(Debug, Clone, PartialEq)]
pub struct KeyReader {
    /// Its track ([`TrackId::MAIN`] for the main channel's) and place among the track's devices.
    pub track: TrackId,
    pub device: usize,
    /// "Track › Device".
    pub label: String,
    /// The track it reads its key from now.
    pub source: Option<TrackId>,
    /// The tracks it cannot read from: its own, and those that play into it (a loop).
    pub refused: Vec<TrackId>,
}

/// The devices on the project's tracks (not inside a device group) that read a key, in track
/// order, Main's last (`docs/spec/sidechain.md` › Choosing a source).
pub fn key_readers(project: &suhina_engine::model::Project) -> Vec<KeyReader> {
    use suhina_engine::model::ChannelRole;
    let mut readers = Vec::new();
    let owners =
        project.tracks.iter().filter_map(|t| t.channel.map(|c| (t.id, c, project.shown_track_name(t.id)))).chain(
            project
                .channels
                .iter()
                .find(|c| c.role == ChannelRole::Master)
                .map(|c| (TrackId::MAIN, c.id, "Main".to_owned())),
        );
    for (track, channel_id, name) in owners {
        let Some(channel) = project.channel(channel_id) else { continue };
        let mut refused = None;
        for (index, device) in channel.devices.iter().enumerate() {
            if device.clip_host || !suhina_session::reads_a_key(device) {
                continue;
            }
            // One walk per reading channel: its own track and the tracks it plays into. The
            // views build this list every frame, so never a walk per track.
            let refused = refused
                .get_or_insert_with(|| {
                    let after = project.channels_after(channel_id);
                    project
                        .tracks
                        .iter()
                        .filter_map(|t| t.channel.map(|c| (t.id, c)))
                        .filter(|&(_, c)| c == channel_id || after.contains(&c))
                        .map(|(t, _)| t)
                        .collect::<Vec<_>>()
                })
                .clone();
            let source = device
                .inputs
                .first()
                .and_then(|i| project.tracks.iter().find(|t| t.channel == Some(i.source.channel())))
                .map(|t| t.id);
            readers.push(KeyReader {
                track,
                device: index,
                label: format!("{name} › {}", device.name),
                source,
                refused,
            });
        }
    }
    readers
}

/// How a key's tap point reads in the menus.
pub fn tap_label(tap: suhina_engine::model::TapPoint) -> &'static str {
    match tap {
        suhina_engine::model::TapPoint::PreFx => "Before its devices",
        suhina_engine::model::TapPoint::PostFx => "After its devices",
        suhina_engine::model::TapPoint::PostFader => "After its fader",
    }
}

/// A device's sidechain choices (`device.setKey`, `device.clearKey`): no key, or one of the
/// tracks it can read; with a key, where on the track it is read and how loud. The device
/// panel's Sidechain button and the device's menu show the same.
pub fn sidechain_choices(
    ui: &mut Ui,
    track: TrackId,
    device: &serde_json::Value,
    side: &crate::detail::detail_view::SidechainBox,
    actions: &mut Vec<Action>,
) {
    ui.set_min_width(180.0);
    let key = side.key.as_ref();
    let set = |source: TrackId, tap: suhina_engine::model::TapPoint, gain: f64| {
        Action::new(
            "device.setKey",
            json!({ "track": track.0, "device": device, "source": source.0, "tap": tap.name(), "gain": gain }),
        )
    };
    if menu::item(ui, "None", key.is_none()).clicked() {
        if key.is_some() {
            actions.push(Action::new("device.clearKey", json!({ "track": track.0, "device": device })));
        }
        ui.close();
    }
    let (tap, gain) = key.map_or((suhina_engine::model::TapPoint::default(), 0.0), |k| (k.tap, k.gain_db));
    egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
        for (source, name) in &side.sources {
            let on = key.is_some_and(|k| k.track == *source);
            if menu::item(ui, name, on).clicked() {
                if !on {
                    actions.push(set(*source, tap, gain));
                }
                ui.close();
            }
        }
    });
    if side.sources.is_empty() {
        menu::hint(ui, "No other track to read");
    }
    let Some(key) = key else { return };
    menu::separator(ui);
    for choice in suhina_engine::model::TapPoint::ALL {
        if menu::item(ui, tap_label(choice), key.tap == choice).clicked() {
            if key.tap != choice {
                actions.push(set(key.track, choice, key.gain_db));
            }
            ui.close();
        }
    }
    menu::separator(ui);
    // The key's level: a drag or a typed value, one undo step when it is let go.
    let id = Id::unique(("key-gain", track, device.to_string()));
    let mut draft: f64 = ui.ctx().data(|d| d.get_temp(id)).unwrap_or(key.gain_db.max(-60.0));
    let response = ui
        .horizontal(|ui| {
            crate::kit::controls::text(ui, "Gain");
            let number = egui::DragValue::new(&mut draft).range(-60.0..=24.0).speed(0.1).suffix(" dB").max_decimals(1);
            crate::kit::widgets::number_input(ui, None, number)
        })
        .inner;
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, "Sidechain gain"));
    ui.ctx().data_mut(|d| d.insert_temp(id, draft));
    if response.drag_stopped() || (response.lost_focus() && !response.dragged()) {
        if (draft - key.gain_db).abs() > 1e-9 {
            actions.push(set(key.track, key.tap, draft));
        }
        ui.ctx().data_mut(|d| d.remove::<f64>(id));
    }
}

/// How a track's audio input reads: "No input", "In 3" or "In 1/2", with its monitoring.
pub fn audio_input_text(input: &AudioInput) -> String {
    let channels = match input.channels {
        InputChannels::None => return "No input".to_string(),
        InputChannels::Mono(c) => format!("In {c}"),
        InputChannels::Stereo(c) => format!("In {c}/{}", c.saturating_add(1)),
    };
    let monitor = match input.monitor {
        Monitor::Auto => "Auto",
        Monitor::In => "Monitor in",
        Monitor::Off => "Monitor off",
    };
    format!("{channels} · {monitor}")
}

/// The picks of a track's audio input (ADR 0017): none, each channel of the input device, each
/// neighbouring pair. A pick runs `track.setAudioInput`; with no device open, the first eight
/// appear, so a project's choices are setable before an interface is there. The list is what
/// the track's menu and the strip's dropdown both offer.
pub fn audio_input_picks(input: &AudioInput, channels: u16) -> Vec<(String, serde_json::Value)> {
    let mut picks = vec![("No input".to_string(), json!({ "input": "none" }))];
    let channels = if channels == 0 { 8 } else { channels };
    let chosen = match input.channels {
        InputChannels::None => 0,
        InputChannels::Mono(c) => c,
        InputChannels::Stereo(c) => c.saturating_add(1),
    };
    let shown = channels.max(chosen);
    for c in 1..=shown {
        picks.push((format!("In {c}"), json!({ "input": c.to_string() })));
    }
    for c in (1..shown).step_by(2) {
        let pair = format!("{c}/{}", c + 1);
        picks.push((format!("In {pair}"), json!({ "input": pair })));
    }
    picks
}

/// The three monitor choices, as the track's menu lists them (Auto first, reading like a
/// sentence about what is heard) and the strip's three buttons carry them.
pub fn audio_monitor_picks() -> Vec<(&'static str, serde_json::Value)> {
    vec![
        ("Monitor auto (while armed)", json!({ "monitor": "auto" })),
        ("Monitor in", json!({ "monitor": "in" })),
        ("Monitor off", json!({ "monitor": "off" })),
    ]
}

/// Whether the params say what `input` listens to, so the menu and the strip tick their picks.
pub fn audio_is(input: &AudioInput, params: &serde_json::Value) -> bool {
    if let Some(monitor) = params.get("monitor").and_then(serde_json::Value::as_str) {
        return input.monitor
            == match monitor {
                "in" => Monitor::In,
                "off" => Monitor::Off,
                _ => Monitor::Auto,
            };
    }
    let text = params.get("input").and_then(serde_json::Value::as_str).unwrap_or("");
    match (text, input.channels) {
        ("none", InputChannels::None) => true,
        ("", _) => false,
        (text, InputChannels::Mono(c)) => text == c.to_string(),
        (text, InputChannels::Stereo(c)) => *text == format!("{c}/{}", c.saturating_add(1)),
        (_, InputChannels::None) => false,
    }
}

/// The choices of a track's audio input (ADR 0017): none, each channel of the input device,
/// each neighbouring pair; then its monitoring. A pick runs `track.setAudioInput`.
pub fn audio_input_choices(ui: &mut Ui, track: TrackId, input: &AudioInput, channels: u16, actions: &mut Vec<Action>) {
    let mut pick = |ui: &mut Ui, label: &str, on: bool, params: serde_json::Value| {
        if menu::item(ui, label, on).clicked() && !on {
            let mut params = params;
            params["track"] = json!(track.0);
            actions.push(Action::new("track.setAudioInput", params));
            ui.close();
        }
    };
    for (label, params) in audio_input_picks(input, channels) {
        pick(ui, &label, audio_is(input, &params), params);
    }
    if channels == 0 {
        menu::hint(ui, "No input device: choose one in Settings › Audio");
    }
    menu::separator(ui);
    for (label, params) in audio_monitor_picks() {
        pick(ui, label, audio_is(input, &params), params);
    }
}

/// How a track's MIDI input reads: "All ports", the port, or "No input", with the channel.
pub fn midi_input_text(input: &MidiInput) -> String {
    let port = match &input.port {
        MidiPort::All => "All ports",
        MidiPort::Named(name) => name.as_str(),
        MidiPort::Nothing => "No input",
    };
    let source = match input.channel {
        Some(channel) if input.port != MidiPort::Nothing => format!("{port} · Ch {channel}"),
        _ => port.to_string(),
    };
    format!("{source} · {}", monitor_name(input.monitor))
}

pub fn monitor_name(monitor: Monitor) -> &'static str {
    match monitor {
        Monitor::Auto => "Auto",
        Monitor::In => "On",
        Monitor::Off => "Off",
    }
}

pub fn midi_monitor_explanation(monitor: Monitor) -> &'static str {
    match monitor {
        Monitor::Auto => "Hear MIDI when this track is ready to record.",
        Monitor::In => "Hear MIDI even when recording is not enabled.",
        Monitor::Off => "Live MIDI is silent. You can still record it.",
    }
}

/// Input monitoring is independent of record arm and headphone cue.
pub fn midi_monitor_choices(ui: &mut Ui, track: TrackId, monitor: Monitor, actions: &mut Vec<Action>) {
    ui.set_min_width(280.0);
    ui.set_max_width(280.0);
    menu::heading(ui, "Hear your MIDI keyboard");
    menu::separator(ui);
    let mut explained = monitor;
    for (mode, value, text) in
        [(Monitor::Auto, "auto", "Automatic"), (Monitor::In, "in", "Always on"), (Monitor::Off, "off", "Off")]
    {
        let response = menu::item(ui, text, monitor == mode);
        if response.hovered() || response.has_focus() {
            explained = mode;
        }
        if response.clicked() {
            if monitor != mode {
                actions.push(Action::new("track.setMidiInput", json!({"track": track.0, "monitor": value})));
            }
            ui.close();
        }
    }
    menu::separator(ui);
    // Two lines' room whichever is explained, so the menu keeps its height as the pointer moves.
    let (room, _) = ui.allocate_exact_size(egui::vec2(280.0, 30.0), egui::Sense::hover());
    ui.scope_builder(egui::UiBuilder::new().max_rect(room), |ui| {
        menu::note(ui, midi_monitor_explanation(explained), Some(280.0));
    });
}

/// The choices of a track's MIDI input (ADR 0017): every port, each port there is (and the one
/// chosen, if it is not there now), none; then every channel or one. A pick runs
/// `track.setMidiInput`.
pub fn midi_input_choices(ui: &mut Ui, track: TrackId, input: &MidiInput, ports: &[String], actions: &mut Vec<Action>) {
    let mut pick = |ui: &mut Ui, label: &str, on: bool, params: serde_json::Value| {
        if menu::item(ui, label, on).clicked() && !on {
            let mut params = params;
            params["track"] = json!(track.0);
            actions.push(Action::new("track.setMidiInput", params));
            ui.close();
        }
    };
    pick(ui, "All ports", input.port == MidiPort::All, json!({ "port": "all" }));
    let chosen = match &input.port {
        MidiPort::Named(name) if !ports.contains(name) => Some(name),
        _ => None,
    };
    for name in ports.iter().chain(chosen) {
        let label = if Some(name) == chosen { format!("{name} (not connected)") } else { name.clone() };
        pick(ui, &label, input.port == MidiPort::Named(name.clone()), json!({ "port": name }));
    }
    pick(ui, "No input", input.port == MidiPort::Nothing, json!({ "port": "none" }));
    menu::separator(ui);
    pick(ui, "All channels", input.channel.is_none(), json!({ "channel": 0 }));
    // The sixteen channels four to a row, each a quarter of the menu's width.
    let cell = Vec2::new(((ui.available_width() - 6.0) / 4.0).max(40.0), theme::ROW);
    for row in 0..4u8 {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            for channel in row * 4 + 1..=row * 4 + 4 {
                let on = input.channel == Some(channel);
                ui.allocate_ui(cell, |ui| pick(ui, &format!("Ch {channel}"), on, json!({ "channel": channel })));
            }
        });
    }
    menu::separator(ui);
    midi_monitor_choices(ui, track, input.monitor, actions);
}

/// The menu of a track header or column: name, color, group, ungroup, move into or out of a
/// group, delete.
pub fn track_menu(ui: &mut Ui, menu: &TrackMenu<'_>, actions: &mut Vec<Action>) {
    let track = menu.track.0;
    // A compact menu: as wide as its widest item needs, never the window's width.
    ui.set_min_width(180.0);
    ui.spacing_mut().item_spacing.y = 2.0;
    ui.spacing_mut().button_padding.y = 2.0;

    // Name: edited in place, applied with Enter.
    let id = Id::unique(("rename", track));
    let mut text = menu::draft(ui, id, menu.name);
    let response = crate::kit::widgets::text_input(
        ui,
        egui::TextEdit::singleline(&mut text)
            .hint_text("Name")
            .desired_width(200.0)
            .event_filter(crate::kit::menu::field_keys()),
    );
    if response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
        let name = text.trim();
        if !name.is_empty() && name != menu.name {
            actions.push(Action::new("track.rename", json!({ "track": track, "name": name })));
        }
        ui.close();
        return;
    }
    menu::keep_draft(ui, id, menu.name, text);

    // Color: the palette every color choice offers.
    // A color picked with several tracks selected colors them all.
    let single = [menu.track];
    let selected = if menu.selection.contains(&menu.track) { menu.selection } else { &single };
    color_picker::track_row(ui, menu.color, selected, actions);
    // A group's tracks, at any depth, and their clips: its color, so the group reads as one in
    // every view.
    if menu.is_group && menu::command(ui, menu::icons::COLOR, "Recolor group", None, true).clicked() {
        // The color the group shows: one it was never given is worked out from its place.
        let params = json!({ "track": track, "color": color_picker::hex(menu.color), "clips": true });
        actions.push(Action::new("track.colorGroup", params));
        ui.close();
    }
    // The track's clips, or with several tracks selected every one's: back to their track's
    // color, or named after it; one undo step for them all (one gesture).
    let now = ui.input(|i| i.time);
    let each = |id: &'static str, params: &dyn Fn(u32) -> serde_json::Value, actions: &mut Vec<Action>| {
        let gesture = (selected.len() > 1).then(|| crate::interaction::commands::gesture(format_args!("{id} {now}")));
        for t in selected {
            let mut own = params(t.0);
            if let Some(gesture) = &gesture {
                own["gesture"] = gesture.clone();
            }
            actions.push(Action::new(id, own));
        }
    };
    if menu::command(ui, menu::icons::COLOR, "Assign track color to all clips", None, true).clicked() {
        each("clip.setColor", &|t| json!({ "track": t, "color": "none" }), actions);
        ui.close();
    }
    if menu::command(ui, menu::icons::RENAME, "Assign track name to clips", None, true).clicked() {
        each("track.renameClips", &|t| json!({ "track": t }), actions);
        ui.close();
    }
    if let Some(frozen) = menu.frozen {
        let (label, command) = match (frozen, menu.freeze_with.is_empty()) {
            (false, true) => ("Freeze", "track.freeze"),
            (false, false) => ("Freeze selected tracks", "track.freeze"),
            (true, true) => ("Unfreeze", "track.unfreeze"),
            (true, false) => ("Unfreeze selected tracks", "track.unfreeze"),
        };
        if menu::command(ui, if frozen { menu::icons::UNFREEZE } else { menu::icons::FREEZE }, label, None, true)
            .clicked()
        {
            let tracks: Vec<u32> = std::iter::once(track).chain(menu.freeze_with.iter().map(|t| t.0)).collect();
            actions.push(Action::new(command, json!({ "tracks": tracks })));
            ui.close();
        }
    }
    if let Some((input, channels)) = menu.audio {
        menu::Entry::new(&format!("Audio input: {}", audio_input_text(input))).icon(menu::icons::INPUT).submenu(
            ui,
            |ui| {
                audio_input_choices(ui, menu.track, input, channels, actions);
            },
        );
    }
    if let Some((input, ports)) = menu.midi {
        menu::Entry::new(&format!("MIDI input: {}", midi_input_text(input))).icon(menu::icons::INPUT).submenu(
            ui,
            |ui| {
                midi_input_choices(ui, menu.track, input, ports, actions);
            },
        );
    }
    if let Some(to) = menu.midi_out {
        menu::Entry::new(&format!("MIDI To: {}", midi_output_text(to.output, to.tracks)))
            .icon(menu::icons::OUTPUT)
            .submenu(ui, |ui| {
                midi_output_choices(ui, menu.track, to, actions);
            });
    }
    if menu::command(ui, menu::icons::ADD, "Add Faust device…", Some(&shown("Ctrl+Shift+F")), true).clicked() {
        actions.push(Action::new("ui.addFaust", json!({ "track": track })));
        ui.close();
    }
    // The devices on other tracks that can read this track as their key (sidechain): a pick
    // sets it, a picked one clears it again; the device's own Sidechain choice is the same.
    let readers: Vec<&KeyReader> =
        menu.key_readers.iter().filter(|r| !r.refused.contains(&menu.track) && !menu.is_group).collect();
    if !readers.is_empty() {
        menu::Entry::new("Sidechain to").icon(menu::icons::KEY).submenu(ui, |ui| {
            ui.set_min_width(240.0);
            // A search field over a list that scrolls, as the parameter chooser has: a project
            // with many keyed devices listed them all, taller than the screen.
            let query_id = egui::Id::unique(("sidechain-to-query", menu.track.0));
            // The search starts empty each time the menu opens: what was typed is kept only
            // while it stays open, frame after frame.
            let frame = ui.ctx().cumulative_frame_nr();
            let last: Option<u64> = ui.data(|d| d.get_temp(query_id.with("frame")));
            if last.is_none_or(|last| last + 1 < frame) {
                ui.data_mut(|d| {
                    d.remove::<String>(query_id);
                    d.remove::<bool>(query_id.with("shown"));
                });
            }
            ui.data_mut(|d| d.insert_temp(query_id.with("frame"), frame));
            let mut query: String = ui.data(|d| d.get_temp(query_id)).unwrap_or_default();
            let field = crate::kit::widgets::text_input(
                ui,
                egui::TextEdit::singleline(&mut query)
                    .id(query_id.with("field"))
                    .hint_text("Search devices")
                    .desired_width(f32::INFINITY),
            );
            field.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Search devices"));
            if !ui.data(|d| d.get_temp::<bool>(query_id.with("shown")).unwrap_or(false)) {
                field.request_focus();
                ui.data_mut(|d| d.insert_temp(query_id.with("shown"), true));
            }
            ui.data_mut(|d| d.insert_temp(query_id, query.clone()));
            let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
            let shown: Vec<&&KeyReader> = readers
                .iter()
                .filter(|r| {
                    let label = r.label.to_lowercase();
                    words.iter().all(|w| label.contains(w.as_str()))
                })
                .collect();
            let height = (ui.ctx().content_rect().height() * 0.5).max(120.0);
            egui::ScrollArea::vertical().max_height(height).auto_shrink([true, true]).show(ui, |ui| {
                if shown.is_empty() {
                    menu::hint(ui, "No device matches");
                }
                for reader in shown {
                    let on = reader.source == Some(menu.track);
                    if menu::item(ui, &reader.label, on).clicked() {
                        let at = json!({ "track": reader.track.0, "device": reader.device });
                        if on {
                            actions.push(Action::new("device.clearKey", at));
                        } else {
                            let mut params = at;
                            params["source"] = json!(track);
                            actions.push(Action::new("device.setKey", params));
                        }
                        ui.data_mut(|d| {
                            d.remove::<String>(query_id);
                            d.remove::<bool>(query_id.with("shown"));
                        });
                        ui.close();
                    }
                }
            });
        });
    }
    menu::separator(ui);

    let selected = menu.selection.contains(&menu.track) && menu.selection.len() > 1;
    // The selection when this track is among it, else this track alone.
    let tracks: Vec<u32> = if selected { menu.selection.iter().map(|t| t.0).collect() } else { vec![track] };
    gather_items(ui, menu, selected, &tracks, actions);
    if let Some((sends, targets)) = menu.sends {
        menu::Entry::new("Send to").icon(menu::icons::SEND).marked(!sends.is_empty()).submenu(ui, |ui| {
            let of = crate::interaction::outputs::SendsOf { track: menu.track, sends, selection: menu.selection };
            crate::interaction::outputs::send_list(ui, &of, targets, actions);
        });
    }
    // A bus of its own for the tracks, which stay where they are (`docs/spec/buses.md`).
    if !menu.folder && menu::command(ui, menu::icons::BUS, "Route to new bus", None, true).clicked() {
        actions.push(Action::new("bus.add", json!({ "tracks": tracks })));
        ui.close();
    }
    menu::separator(ui);
    insert_items(ui, Some(menu.track), actions);
    menu::separator(ui);
    // Cut, copy and duplicate take the selected tracks when this one is among them (#919).
    for (icon, label, keys, command) in [
        (menu::icons::CUT, "Cut", "Ctrl+X", "track.cut"),
        (menu::icons::COPY, "Copy", "Ctrl+C", "track.copy"),
        (menu::icons::DUPLICATE, "Duplicate", "Ctrl+D", "track.duplicate"),
    ] {
        if menu::command(ui, icon, label, Some(&shown(keys)), true).clicked() {
            actions.push(Action::new(command, json!({ "tracks": tracks })));
            ui.close();
        }
    }
    if menu::command(ui, menu::icons::PASTE, "Paste", Some(&shown("Ctrl+V")), menu.tracks_copied).clicked() {
        actions.push(Action::new("track.paste", json!({ "after": track })));
        ui.close();
    }
    menu::separator(ui);
    // On a selected track it deletes the selection, as Cut does, in one undo step (#1188).
    if menu::command(ui, menu::icons::DELETE, "Delete track", None, true).clicked() {
        actions.push(Action::new("track.delete", json!({ "tracks": tracks })));
        ui.close();
    }
}

/// Group, folder, Ungroup and the moves into and out of a group: what puts `tracks`, the selected
/// ones or this one, inside another track.
fn gather_items(ui: &mut Ui, menu: &TrackMenu<'_>, selected: bool, tracks: &[u32], actions: &mut Vec<Action>) {
    let track = menu.track.0;
    let group_label = if selected { "Group selected tracks" } else { "Group" };
    if menu::command(ui, menu::icons::GROUP, group_label, Some(&shown("Ctrl+G")), true).clicked() {
        actions.push(Action::new("track.group", json!({ "tracks": tracks })));
        ui.close();
    }
    // A folder only gathers the tracks in view; they play as before (#1416).
    let folder_label = if selected { "Put selected tracks in a folder" } else { "Put in a folder" };
    if menu::command(ui, menu::icons::FOLDER, folder_label, None, true).clicked() {
        actions.push(Action::new("track.folder", json!({ "tracks": tracks })));
        ui.close();
    }
    if menu.is_group && menu::command(ui, menu::icons::UNGROUP, "Ungroup", None, true).clicked() {
        actions.push(Action::new("track.ungroup", json!({ "track": track })));
        ui.close();
    }
    if !menu.into.is_empty() {
        menu::Entry::new("Move into group").icon(menu::icons::INDENT).submenu(ui, |ui| {
            for (group, name) in menu.into {
                if menu::entry(ui, name, None, true).clicked() {
                    actions.push(Action::new("track.setGroup", json!({ "track": track, "group": group.0 })));
                    ui.close();
                }
            }
        });
    }
    if let Some(out) = &menu.out
        && menu::command(ui, menu::icons::OUTDENT, "Move out of group", None, true).clicked()
    {
        actions.push(out.clone());
        ui.close();
    }
}

/// Insert audio track, Insert MIDI track (after `after`, or after the regular tracks), Insert
/// FX track and Insert bus, as the track menus and the empty space's menu offer them.
pub fn insert_items(ui: &mut Ui, after: Option<TrackId>, actions: &mut Vec<Action>) {
    for (icon, kind, label, keys) in [
        (menu::icons::AUDIO, "audio", "Insert audio track", "Ctrl+T"),
        (menu::icons::MIDI, "midi", "Insert MIDI track", "Ctrl+Shift+T"),
    ] {
        if menu::command(ui, icon, label, Some(&shown(keys)), true).clicked() {
            let mut params = json!({ "kind": kind });
            if let Some(after) = after {
                params["after"] = json!(after.0);
            }
            actions.push(Action::new("track.add", params));
            ui.close();
        }
    }
    if menu::command(ui, menu::icons::FX, "Insert FX track", None, true).clicked() {
        actions.push(Action::new("return.add", json!({})));
        ui.close();
    }
    if menu::command(ui, menu::icons::BUS, "Insert bus", None, true).clicked() {
        actions.push(Action::new("bus.add", json!({})));
        ui.close();
    }
}

/// Whether clip menus carry the name field to rename in place (Settings › Arrangement › Name
/// field in clip menus); off, they carry Rename, which asks for the name. The window sets it.
pub const NAME_FIELD: &str = "menu-name-field";

fn name_field_on(ui: &Ui) -> bool {
    ui.ctx().data(|d| d.get_temp::<bool>(Id::unique(NAME_FIELD))).unwrap_or(false)
}

/// The Rename item: the window asks for the clip's new name (`ui.renameClip`), as Ctrl+R does.
fn rename_item(ui: &mut Ui, target: serde_json::Value, name: &str, actions: &mut Vec<Action>) {
    if menu::command(ui, menu::icons::RENAME, "Rename", Some(&shown("Ctrl+R")), true).clicked() {
        let mut params = target;
        params["name"] = json!(name);
        actions.push(Action::new("ui.renameClip", params));
        ui.close();
    }
}

/// What a clip menu offers of linking (#1414): Unlink for a linked copy, Link for clips that play
/// the same material from contents of their own.
#[derive(Debug, Clone, Copy, Default)]
pub struct ClipLinks {
    /// The clicked clip is a linked copy.
    pub linked: bool,
    /// The clips the menu acts on play the same notes or audio, not yet one content.
    pub linkable: bool,
}

/// The menu of arrangement clips; `stack` is true when the stacking setting for the clips' kind
/// is on, so their copies leave the clips they land on as they are. `clips` is the selection the
/// click fell in, or the one clip it fell on; `enabled` is whether the clicked clip plays now, and
/// `links` what it offers of linking ([`ClipLinks`]).
#[allow(clippy::too_many_arguments)]
pub fn clip_menu(
    ui: &mut Ui,
    track: TrackId,
    clips: &[(TrackId, ClipId)],
    stack: bool,
    enabled: bool,
    links: ClipLinks,
    name: &str,
    actions: &mut Vec<Action>,
) {
    let ClipLinks { linked, linkable } = links;
    if clips.is_empty() {
        return;
    }
    let list: Vec<serde_json::Value> = clips.iter().map(|(_, clip)| json!({ "clip": clip.0 })).collect();
    ui.set_min_width(140.0);
    // The clips' color: the track menu's palette and More colors, or back to their tracks'
    // color. One command for them all: one undo step, and a large selection takes it at once.
    let ids: Vec<_> = clips.iter().map(|(_, clip)| *clip).collect();
    color_picker::clip_row(ui, None, &ids, actions);
    if menu::command(ui, menu::icons::COLOR, "Track color", None, true).clicked() {
        actions.push(Action::new("clip.setColorMany", json!({ "clips": list.clone(), "color": "none" })));
        ui.close();
    }
    menu::separator(ui);
    // One clip in the menu (a click on it, or the only one selected): Rename, or with the
    // setting on a field that renames it, applied with Enter or Rename, as a slot's clip's is.
    if let [(_, clip)] = clips
        && !name_field_on(ui)
    {
        rename_item(ui, json!({ "clip": clip.0 }), name, actions);
        menu::separator(ui);
    } else if let [(_, clip)] = clips {
        let id = Id::unique(("clip-rename", clip.0));
        let mut draft: String = ui.ctx().data(|d| d.get_temp(id)).unwrap_or_else(|| name.to_string());
        let field =
            crate::kit::widgets::text_input(ui, egui::TextEdit::singleline(&mut draft).id(id).desired_width(140.0));
        ui.ctx().data_mut(|d| d.insert_temp(id, draft.clone()));
        field.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, format!("Rename clip {}", name)));
        let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        // An empty draft clears the name: the command takes it.
        // Drawn every frame, Enter or not, so the rows under it keep their place.
        let clicked = menu::command(ui, menu::icons::RENAME, "Rename", None, true).clicked();
        if (enter || clicked) && draft.trim() != name.trim() {
            actions.push(Action::new("clip.rename", json!({ "clip": clip.0, "name": draft.trim() })));
            ui.ctx().data_mut(|d| d.remove::<String>(id));
            ui.close();
        }
        menu::separator(ui);
    }
    if menu::Entry::new("Copy").icon(menu::icons::COPY).key(Some(&shown("Ctrl+C"))).show(ui).clicked() {
        actions.push(Action::new("clip.copy", json!({ "clips": list.clone() })));
        ui.close();
    }
    if menu::Entry::new("Duplicate").icon(menu::icons::DUPLICATE).key(Some(&shown("Ctrl+D"))).show(ui).clicked() {
        let mut params = json!({ "clips": list.clone() });
        if stack {
            params["stack"] = json!(true);
        }
        actions.push(Action::new("clip.duplicate", params));
        ui.close();
    }
    if menu::Entry::new("Duplicate linked").icon(menu::icons::LINKED_COPY).show(ui).clicked() {
        let mut params = json!({ "clips": list.clone(), "linked": true });
        if stack {
            params["stack"] = json!(true);
        }
        actions.push(Action::new("clip.duplicate", params));
        ui.close();
    }
    // Clips that play the same notes or audio, not yet linked: one content from now on.
    if linkable && menu::Entry::new("Link").icon(menu::icons::LINK).show(ui).clicked() {
        actions.push(Action::new("clip.link", json!({ "clips": list.clone() })));
        ui.close();
    }
    if linked && menu::Entry::new("Unlink").icon(menu::icons::UNLINK).show(ui).clicked() {
        actions.push(Action::new("clip.unlink", json!({ "clips": list.clone() })));
        ui.close();
    }
    let mute = if enabled { "Mute" } else { "Unmute" };
    if menu::Entry::new(mute)
        .icon(if enabled { menu::icons::MUTE } else { menu::icons::UNMUTE })
        .key(Some("0"))
        .show(ui)
        .clicked()
    {
        actions.push(Action::new("clip.setEnabled", json!({ "clips": list.clone(), "enabled": !enabled })));
        ui.close();
    }
    menu::separator(ui);
    if menu::Entry::new("Add Faust device…").icon(menu::icons::ADD).key(Some(&shown("Ctrl+Shift+F"))).show(ui).clicked()
    {
        actions.push(Action::new("ui.addFaust", json!({ "track": track.0 })));
        ui.close();
    }
    if menu::Entry::new("Delete").icon(menu::icons::DELETE).key(Some("Del")).show(ui).clicked() {
        actions.push(Action::new("clip.delete", json!({ "clips": list })));
        ui.close();
    }
}

/// The editing part of an arrangement clip's menu: split it at `at`, the beat right-clicked on
/// (when it is inside the clip), and consolidate `joined` (the start and end of the selected
/// clips on its track, or of it alone) into a new clip.
#[allow(clippy::too_many_arguments)]
pub fn clip_edit_menu(
    ui: &mut Ui,
    track: TrackId,
    clip: ClipId,
    span: (f64, f64),
    joined: (f64, f64),
    at: Option<f64>,
    actions: &mut Vec<Action>,
) {
    let (start, length) = span;
    menu::separator(ui);
    let inside = at.filter(|beat| *beat > start && *beat < start + length);
    if menu::Entry::new("Split here").icon(menu::icons::SPLIT).enabled(inside.is_some()).show(ui).clicked()
        && let Some(beat) = inside
    {
        actions.push(Action::new("clip.split", json!({ "clip": clip.0, "at": beat })));
        ui.close();
    }
    if menu::Entry::new("Consolidate").icon(menu::icons::JOIN).key(Some(&shown("Ctrl+J"))).show(ui).clicked() {
        actions.push(Action::new("clip.consolidate", json!({ "track": track.0, "start": joined.0, "end": joined.1 })));
        ui.close();
    }
}

/// An audio clip's **Reverse audio**: `clips`, the audio clips the menu acts on, play backwards,
/// or forwards again when they are reversed, in one undo step.
pub fn reverse_item(ui: &mut Ui, clips: &[ClipId], actions: &mut Vec<Action>) {
    if menu::command(ui, menu::icons::REVERSE, "Reverse audio", None, !clips.is_empty()).clicked() {
        let list: Vec<_> = clips.iter().map(|clip| json!({ "clip": clip.0 })).collect();
        actions.push(Action::new("clip.reverse", json!({ "clips": list })));
        ui.close();
    }
}

/// The part of an audio clip's menu for its ARA plug-in (ADR 0033 › Amendment: several ARA
/// plug-ins on a track): **ARA ›** lists the installed plug-ins that edit clips (`plugins`, by name
/// and spec), the one the clip plays through (`edited`, its display name and spec) checked;
/// picking one opens the clip in it (`view.araEditor` with its spec, which the window does: the
/// clip plays through it from then on). An edited clip also has **Open in** and **Stop editing
/// with** its plug-in.
pub fn ara_menu(
    ui: &mut Ui,
    track: TrackId,
    clip: ClipId,
    plugins: &[(String, String)],
    in_use: &[(TrackId, String)],
    edited: Option<(&str, Option<&str>)>,
    actions: &mut Vec<Action>,
) {
    let same_editor = |name: &str, spec: &str| match edited {
        Some((_, Some(edited_spec))) => spec == edited_spec,
        Some((edited_name, None)) => name == edited_name,
        None => false,
    };
    menu::separator(ui);
    if let Some((plugin, _)) = edited {
        if menu::command(ui, menu::icons::WINDOW, &format!("Open in {plugin}"), Some("Alt+M"), true).clicked() {
            actions.push(Action::new("view.araEditor", json!({ "track": track.0, "clip": clip.0 })));
            ui.close();
        }
        if plugins.iter().any(|(name, spec)| !same_editor(name, spec)) {
            menu::Entry::new(&format!("Render {plugin} into")).icon(menu::icons::AUDIO).submenu(ui, |ui| {
                for (name, spec) in plugins.iter().filter(|(name, spec)| !same_editor(name, spec)) {
                    if menu::item(ui, name, false).clicked() {
                        actions.push(Action::new(
                            "view.araEditor",
                            json!({"track":track.0,"clip":clip.0,"plugin":spec,"render":true}),
                        ));
                        ui.close();
                    }
                }
            });
        }
        if menu::command(ui, menu::icons::CLOSE, &format!("Stop editing with {plugin}"), None, true).clicked() {
            actions.push(Action::new("clip.setAra", json!({ "clips": [{ "clip": clip.0 }], "on": false })));
            ui.close();
        }
    }
    menu::Entry::new("ARA").icon(menu::icons::RENAME).marked(edited.is_some()).submenu(ui, |ui| {
        if plugins.is_empty() {
            menu::hint(ui, "No ARA plug-in is installed; Settings › Plug-ins scans for them");
        }
        for (name, spec) in plugins {
            let used = in_use.iter().any(|(t, s)| *t == track && s == spec);
            let label = if used { format!("{name}  ·  In use") } else { name.clone() };
            if menu::item(ui, &label, used || same_editor(name, spec)).clicked() {
                actions
                    .push(Action::new("view.araEditor", json!({ "track": track.0, "clip": clip.0, "plugin": spec })));
                ui.close();
            }
        }
    });
}

/// What a scene's menu needs to know.
pub struct SceneMenu<'a> {
    /// Counted from 1, as commands take it.
    pub number: usize,
    pub name: &'a str,
    pub tempo_bpm: Option<f64>,
    pub time_signature: Option<TimeSignature>,
    /// How many scenes there are: one stays, so they cannot all be deleted.
    pub count: usize,
    /// The selected scenes, when this is one of them: Delete is for them all.
    pub picked: &'a [SceneId],
}

/// The menu of a scene's launch button: name, tempo, time signature, insert, duplicate, delete.
pub fn scene_menu(ui: &mut Ui, menu: &SceneMenu<'_>, actions: &mut Vec<Action>) {
    let scene = menu.number;
    // Bound the text edits even if the popup is offered the width of the window.
    ui.set_width(200.0);
    let tempo = menu.tempo_bpm.map(|bpm| format!("{bpm}")).unwrap_or_default();
    let signature = menu.time_signature.map(|ts| format!("{}/{}", ts.numerator, ts.denominator)).unwrap_or_default();
    let fields = [
        ("name", menu.name.to_string(), "Name", "Scene name", ""),
        ("tempo", tempo, "Tempo (BPM)", "Scene tempo", "No change"),
        ("signature", signature, "Time signature", "Scene time signature", "No change"),
    ];
    for (key, current, label, name, hint) in fields {
        let id = Id::unique(("scene-field", key, scene));
        let mut text = menu::draft(ui, id, &current);
        let edit = egui::TextEdit::singleline(&mut text).id(id).hint_text(hint);
        let response = menu::field(ui, Some(label), 90.0, edit);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, name));
        if key == "signature" {
            response.clone().on_hover_text("For example, 3/4. Clear to leave the time signature unchanged on launch.");
        } else if key == "tempo" {
            response.clone().on_hover_text("Clear to leave the tempo unchanged on launch.");
        }
        if response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
            if text.trim() != current {
                actions.extend(scene_field_action(key, scene - 1, &text));
            }
            ui.close();
            return;
        }
        menu::keep_draft(ui, id, &current, text);
    }
    menu::gap(ui);
    if menu::Entry::new("Insert scene below").icon(menu::icons::ADD).show(ui).clicked() {
        actions.push(Action::new("scene.insert", json!({ "scene": scene })));
        ui.close();
    }
    if menu::Entry::new("Duplicate scene").icon(menu::icons::DUPLICATE).show(ui).clicked() {
        actions.push(Action::new("scene.duplicate", json!({ "scene": scene - 1 })));
        ui.close();
    }
    let several = menu.picked.len() > 1;
    let deleted = menu.picked.len().max(1);
    let label = if several { format!("Delete {deleted} scenes") } else { "Delete scene".to_owned() };
    if menu::Entry::new(&label).icon(menu::icons::DELETE).enabled(menu.count > deleted).show(ui).clicked() {
        actions.push(if several {
            delete_scenes(menu.picked)
        } else {
            Action::new("scene.delete", json!({ "scene": scene - 1 }))
        });
        ui.close();
    }
}

/// Deletes `scenes` with the clips in their rows, in one undo step.
pub(crate) fn delete_scenes(scenes: &[SceneId]) -> Action {
    let ids: Vec<_> = scenes.iter().map(|id| json!({ "id": id.0 })).collect();
    Action::new("scene.delete", json!({ "scenes": ids }))
}

/// The command a scene menu field sends when its text is applied: a rename, a tempo or a time
/// signature, cleared by empty text. Text that is not a number or a time signature is sent as
/// it is, so the command says what is wrong with it.
/// `scene` counts from 0, as the commands do.
pub fn scene_field_action(field: &str, scene: usize, text: &str) -> Option<Action> {
    let text = text.trim();
    match field {
        "name" => Some(Action::new("scene.rename", json!({ "scene": scene, "name": text }))),
        "tempo" if text.is_empty() => Some(Action::new("scene.setTempo", json!({ "scene": scene }))),
        "tempo" => {
            let bpm = text.parse::<f64>().map_or_else(|_| json!(text), |bpm| json!(bpm));
            Some(Action::new("scene.setTempo", json!({ "scene": scene, "bpm": bpm })))
        }
        "signature" if text.is_empty() => Some(Action::new("scene.setTimeSignature", json!({ "scene": scene }))),
        "signature" => {
            let (numerator, denominator) = signature_parts(text);
            Some(Action::new(
                "scene.setTimeSignature",
                json!({ "scene": scene, "numerator": numerator, "denominator": denominator }),
            ))
        }
        _ => None,
    }
}

/// The signatures a time-signature menu offers to pick (`docs/spec/tempo-map.md` › Editing in
/// the window); any other is typed.
pub const TIME_SIGNATURES: [(u8, u8); 9] = [(2, 4), (3, 4), (4, 4), (5, 4), (6, 8), (7, 8), (9, 8), (12, 8), (15, 16)];

/// Text such as `6/8` as the numerator and denominator a command takes. A part that is not a
/// whole number is sent as the text it is, so the command says what is wrong with it.
fn signature_parts(text: &str) -> (serde_json::Value, serde_json::Value) {
    let (numerator, denominator) = text.trim().split_once('/').unwrap_or((text.trim(), ""));
    let part = |p: &str| p.trim().parse::<u64>().map_or_else(|_| json!(p.trim()), |n| json!(n));
    (part(numerator), part(denominator))
}

/// The command that sets the time signature from `bar` (counted from 1, as shown): the song's
/// start signature at bar 1, a change at any later bar (one already there is replaced).
pub fn time_signature_action(bar: u32, numerator: serde_json::Value, denominator: serde_json::Value) -> Action {
    if bar <= 1 {
        Action::new("transport.setTimeSignature", json!({ "numerator": numerator, "denominator": denominator }))
    } else {
        Action::new("timeSignature.add", json!({ "bar": bar, "numerator": numerator, "denominator": denominator }))
    }
}

/// What picking or typing the signature already in effect does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SameSignature {
    /// Nothing: it is already there.
    Nothing,
    /// Sets it all the same: at a bar the signature is only inherited by, a change of its own
    /// starts there, so a later edit before it no longer moves it.
    Set,
    /// Puts the clock back on the tempo map: a launched scene's signature drives it, and the
    /// project's is picked (`transport.followTempoMap`).
    FollowMap,
}

/// The command for a signature picked or typed for `bar` (counted from 1), `current` being the
/// one in effect there: [`time_signature_action`], or what `same` says for `current` itself.
pub fn signature_choice(
    bar: u32,
    current: TimeSignature,
    same: SameSignature,
    numerator: serde_json::Value,
    denominator: serde_json::Value,
) -> Option<Action> {
    if numerator != json!(current.numerator) || denominator != json!(current.denominator) {
        return Some(time_signature_action(bar, numerator, denominator));
    }
    match same {
        SameSignature::Nothing => None,
        SameSignature::Set => Some(time_signature_action(bar, numerator, denominator)),
        SameSignature::FollowMap => Some(Action::new("transport.followTempoMap", json!({}))),
    }
}

/// [`signature_choice`] from typed text such as `15/16`; `None` for empty text.
pub fn typed_time_signature_action(
    bar: u32,
    current: TimeSignature,
    same: SameSignature,
    text: &str,
) -> Option<Action> {
    if text.trim().is_empty() {
        return None;
    }
    let (numerator, denominator) = signature_parts(text);
    signature_choice(bar, current, same, numerator, denominator)
}

/// A time-signature menu for the signature from `bar` (counted from 1): a field that takes any
/// signature (Enter applies it) and the common ones, `current` ticked. Each choice is one
/// command and one undo step; `same` says what choosing `current` does.
pub fn time_signature_menu(
    ui: &mut Ui,
    bar: u32,
    current: TimeSignature,
    same: SameSignature,
    actions: &mut Vec<Action>,
) {
    ui.set_min_width(160.0);
    let id = Id::unique(("time-signature-field", bar));
    let shown = format!("{}/{}", current.numerator, current.denominator);
    let mut text = menu::draft(ui, id, &shown);
    let response = menu::field(ui, None, 0.0, egui::TextEdit::singleline(&mut text).hint_text("Such as 6/8"));
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Type a time signature"));
    if response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
        actions.extend(typed_time_signature_action(bar, current, same, &text));
        ui.close();
        return;
    }
    menu::keep_draft(ui, id, &shown, text);
    menu::gap(ui);
    time_signature_list(ui, bar, current, same, actions);
}

/// The common time signatures for the signature from `bar` (counted from 1), `current` ticked:
/// a pick is one command and closes the menu, `same` saying what picking `current` does. True
/// when one was picked.
pub fn time_signature_list(
    ui: &mut Ui,
    bar: u32,
    current: TimeSignature,
    same: SameSignature,
    actions: &mut Vec<Action>,
) -> bool {
    ui.set_min_width(72.0);
    for (numerator, denominator) in TIME_SIGNATURES {
        let on = current.numerator == numerator && current.denominator == denominator;
        if menu::item(ui, &format!("{numerator}/{denominator}"), on).clicked() {
            actions.extend(signature_choice(bar, current, same, json!(numerator), json!(denominator)));
            ui.close();
            return true;
        }
    }
    false
}

/// Where the fields of a device's menu start after their labels.
const DEVICE_FIELDS: f32 = 82.0;

/// A clip slot's right-click menu: copy its clip, or paste the copied clip into it (`scene`
/// from 1). Copy is grayed out on an empty slot, Paste while nothing has been copied.
/// The menu of a device in a track's chain: removing it takes it off the track, settings and
/// all.
/// A device's menu in the detail area; `branches` is how many branches it has when it is a
/// device group (`docs/spec/device-groups.md` › The device panel); `sidechain` its key choices
/// when it reads one.
#[allow(clippy::too_many_arguments)]
pub fn device_menu(
    ui: &mut Ui,
    track: TrackId,
    at: &crate::detail::detail_view::DeviceAt,
    branches: Option<usize>,
    is_builtin: bool,
    collect_instrument: bool,
    faust: bool,
    name: &str,
    sidechain: Option<&crate::detail::detail_view::SidechainBox>,
    actions: &mut Vec<Action>,
) {
    ui.set_min_width(140.0);
    let device = at.value();
    // Its name: edited in place, applied with Enter (`device.rename`), as a track's is.
    let id = Id::unique(("device-rename", track, device.to_string()));
    let mut text = menu::draft(ui, id, name);
    let edit = egui::TextEdit::singleline(&mut text).id(id).hint_text("Name");
    let response = menu::field(ui, Some("Device name"), DEVICE_FIELDS, edit);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, format!("Rename {name}")));
    if response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
        let renamed = text.trim();
        if !renamed.is_empty() && renamed != name {
            actions.push(Action::new("device.rename", json!({ "track": track.0, "device": device, "name": renamed })));
        }
        ui.close();
        return;
    }
    menu::keep_draft(ui, id, name, text);
    // Save as preset (`device.savePreset`, docs/decisions/0036-library-and-shipped-content.md ›
    // 5): the menu stays open while the name is typed, as a rename's field does.
    if is_builtin {
        let id = Id::unique(("save-preset", track, device.clone()));
        let mut draft: String = menu::draft(ui, id, "");
        let edit = egui::TextEdit::singleline(&mut draft).id(id).hint_text("New preset");
        let field = menu::field(ui, Some("Preset name"), DEVICE_FIELDS, edit);
        menu::keep_draft(ui, id, "", draft.clone());
        field.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, format!("Preset name for {name}")));
        let enter = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        // Drawn every frame, Enter or not, so the rows under it keep their place.
        let named = !draft.trim().is_empty();
        let clicked = menu::command(ui, menu::icons::SAVE, "Save as preset…", None, named).clicked();
        let collect = collect_instrument
            && menu::command(ui, menu::icons::IMPORT, "Save collected preset…", None, named).clicked();
        if (enter || clicked || collect) && named {
            actions.push(Action::new(
                "device.savePreset",
                json!({ "track": track.0, "device": device, "name": draft.trim(), "collect": collect }),
            ));
            ui.close();
        }
        menu::separator(ui);
    } else {
        menu::gap(ui);
    }
    // The key it reads (sidechain), as the panel's Sidechain button chooses it.
    if let Some(side) = sidechain {
        let label = side.key.as_ref().map_or("Sidechain: none".to_owned(), |k| format!("Sidechain: {}", k.name));
        menu::Entry::new(&label)
            .icon(menu::icons::KEY)
            .submenu(ui, |ui| sidechain_choices(ui, track, &device, side, actions));
        menu::separator(ui);
    }
    if faust && menu::command(ui, menu::icons::CODE, "Edit Faust source…", None, true).clicked() {
        actions.push(Action::new("ui.editFaustSource", json!({ "track": track.0, "device": device })));
        ui.close();
    }
    if menu::command(ui, menu::icons::GROUP, "Group", Some(&shown("Ctrl+G")), true).clicked() {
        actions.push(Action::new("device.group", json!({ "track": track.0, "device": device })));
        ui.close();
    }
    if let Some(branches) = branches {
        if menu::command(ui, menu::icons::UNGROUP, "Ungroup", Some(&shown("Ctrl+Shift+G")), branches == 1).clicked() {
            actions.push(Action::new("device.ungroup", json!({ "track": track.0, "device": device })));
            ui.close();
        }
        if menu::command(ui, menu::icons::BRANCH, "Add branch", None, true).clicked() {
            actions.push(Action::new("branch.add", json!({ "track": track.0, "device": device })));
            ui.close();
        }
    }
    if menu::command(ui, menu::icons::DUPLICATE, "Duplicate device", None, true).clicked() {
        actions.push(Action::new("device.duplicate", json!({ "track": track.0, "device": device })));
        ui.close();
    }
    if menu::command(ui, menu::icons::DELETE, "Remove device", None, true).clicked() {
        actions.push(Action::new("device.remove", json!({ "track": track.0, "device": device })));
        ui.close();
    }
}

/// A clip slot's menu. `clip` is the slot's clip and its own color, if it has one: the palette
/// and More colors color it as the arrangement clip's menu does, and Track color hands it back to
/// its track's.
#[allow(clippy::too_many_arguments)]
pub fn slot_menu(
    ui: &mut Ui,
    track: TrackId,
    scene: usize,
    name: &str,
    clip: Option<(ClipId, Option<Rgb>)>,
    can_paste: bool,
    actions: &mut Vec<Action>,
) {
    let has_clip = clip.is_some();
    ui.set_min_width(140.0);
    if let Some((clip, color)) = clip {
        color_picker::clip_row(ui, color, &[clip], actions);
        if menu::command(ui, menu::icons::COLOR, "Track color", None, true).clicked() {
            actions.push(Action::new("clip.setColor", json!({ "clip": clip.0, "color": "none" })));
            ui.close();
        }
        menu::separator(ui);
    }
    // Rename, or with the setting on the clip's name typed to rename: applied with Enter or
    // Rename, as a marker's is.
    if has_clip && !name_field_on(ui) {
        rename_item(ui, json!({ "track": track.0, "scene": scene }), name, actions);
    } else if has_clip {
        let id = Id::unique(("slot-rename", track, scene));
        let mut draft: String = ui.ctx().data(|d| d.get_temp(id)).unwrap_or_else(|| name.to_string());
        let field =
            crate::kit::widgets::text_input(ui, egui::TextEdit::singleline(&mut draft).id(id).desired_width(140.0));
        ui.ctx().data_mut(|d| d.insert_temp(id, draft.clone()));
        field.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, format!("Rename clip {}", name)));
        let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        // An empty draft clears the name: the command takes it.
        // Drawn every frame, Enter or not, so the rows under it keep their place.
        let clicked = menu::command(ui, menu::icons::RENAME, "Rename", None, true).clicked();
        if (enter || clicked) && draft.trim() != name.trim() {
            actions.push(Action::new("clip.rename", json!({ "track": track.0, "scene": scene, "name": draft.trim() })));
            ui.ctx().data_mut(|d| d.remove::<String>(id));
            ui.close();
        }
    }
    if menu::command(ui, menu::icons::COPY, "Copy", Some(&shown("Ctrl+C")), has_clip).clicked() {
        actions.push(Action::new("clip.copy", json!({ "track": track.0, "scene": scene })));
        ui.close();
    }
    if menu::command(ui, menu::icons::PASTE, "Paste", Some(&shown("Ctrl+V")), can_paste).clicked() {
        actions.push(Action::new("clip.paste", json!({ "track": track.0, "scene": scene })));
        ui.close();
    }
    // A MIDI or an audio clip alike, as the Delete key takes a selected slot's (#842).
    if menu::command(ui, menu::icons::DELETE, "Delete", Some("Del"), has_clip).clicked() {
        actions.push(Action::new("clip.delete", json!({ "track": track.0, "scene": scene })));
        ui.close();
    }
}

#[cfg(test)]
#[path = "menus_tests.rs"]
mod tests;
