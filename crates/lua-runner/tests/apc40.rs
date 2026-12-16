// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The shipped APC40 MkII script's device section, against a stand-in Suhina: the eight knobs
//! turn the selected device's parameters in banks of eight, Bank left/right take the next or
//! previous eight, and Device left/right step along the chain (`docs/spec/selection.md` › What
//! controllers do with it, #1679). The script under test is the shipped file itself.
#![allow(clippy::unwrap_used, clippy::expect_used)] // a test harness

use std::cell::RefCell;
use std::rc::Rc;

use mlua::{Lua, LuaString, Value, Variadic};

/// One command the script asked for, with the fields the device section sends.
#[derive(Debug, Default, Clone, PartialEq)]
struct Command {
    id: String,
    track: Option<u32>,
    tracks: Vec<u32>,
    tracks_count: Option<u32>,
    track_name: Option<String>,
    device: Option<String>,
    param: Option<String>,
    value: Option<f64>,
    value_text: Option<String>,
    normalized: Option<f64>,
    assign: Option<String>,
    scene: Option<u64>,
    scene_by_id: bool,
    bpm: Option<f64>,
    db: Option<f64>,
    db_text: Option<String>,
    on: Option<bool>,
    level: Option<f64>,
    level_text: Option<String>,
    pan: Option<f64>,
    return_track: Option<u32>,
    gesture: Option<String>,
}

/// The Utility-like fixture's dials, in the panel's order.
const DIALS: &[&str] =
    &["dial6", "gain", "balance", "width", "midSide", "bassMonoFrequency", "dial7", "dial8", "dial9", "attack"];

/// What the script sent to its output port.
type Sends = Rc<RefCell<Vec<(String, Vec<u8>)>>>;

/// The stand-in's current tempo and cue level, which `read`s answer: a command changes these
/// before its answer, while a subscription can trail them.
struct Engine {
    tempo: f64,
    cue_db: Option<f64>,
    /// Commands the stand-in refuses this many times, as a full engine command queue does.
    refusals: Vec<(String, u32)>,
}

/// A stand-in Suhina: records commands and send-backs, and answers the script's subscriptions.
struct Fake {
    lua: Lua,
    commands: Rc<RefCell<Vec<Command>>>,
    sends: Sends,
    engine: Rc<RefCell<Engine>>,
    quit_reset: Rc<RefCell<Vec<Vec<u8>>>>,
}

impl Fake {
    fn new(script: &str) -> Self {
        let lua = Lua::new();
        let commands = Rc::new(RefCell::new(Vec::new()));
        let sends = Rc::new(RefCell::new(Vec::new()));
        let engine = Rc::new(RefCell::new(Engine { tempo: 120.0, cue_db: None, refusals: Vec::new() }));
        let suhina = lua.create_table().unwrap();
        // JSON null: a value that is neither nil nor false, as the runner's `suhina.null`.
        suhina.set("null", lua.create_table().unwrap()).unwrap();
        let quit_reset = Rc::new(RefCell::new(Vec::new()));
        let reset = Rc::clone(&quit_reset);
        suhina
            .set(
                "quit_reset",
                lua.create_function(move |_, messages: mlua::Table| {
                    let mut list = Vec::new();
                    for message in messages.sequence_values::<LuaString>() {
                        list.push(message?.as_bytes().to_vec());
                    }
                    *reset.borrow_mut() = list;
                    Ok(true)
                })
                .unwrap(),
            )
            .unwrap();

        let midi = lua.create_table().unwrap();
        midi.set(
            "parse",
            lua.create_function(|lua, bytes: LuaString| {
                let bytes = bytes.as_bytes();
                let message = lua.create_table()?;
                match bytes.first().copied() {
                    Some(status) if status & 0xF0 == 0x80 => {
                        message.set("kind", "note_off")?;
                        message.set("channel", status & 0x0F)?;
                        message.set("note", *bytes.get(1).unwrap_or(&0))?;
                        message.set("velocity", *bytes.get(2).unwrap_or(&0))?;
                    }
                    Some(status) if status & 0xF0 == 0x90 => {
                        message.set("kind", "note_on")?;
                        message.set("channel", status & 0x0F)?;
                        message.set("note", *bytes.get(1).unwrap_or(&0))?;
                        message.set("velocity", *bytes.get(2).unwrap_or(&0))?;
                    }
                    Some(status) if status & 0xF0 == 0xB0 => {
                        message.set("kind", "cc")?;
                        message.set("channel", status & 0x0F)?;
                        message.set("controller", *bytes.get(1).unwrap_or(&0))?;
                        message.set("value", *bytes.get(2).unwrap_or(&0))?;
                    }
                    _ => return Ok(Value::Nil),
                }
                Ok(Value::Table(message))
            })
            .unwrap(),
        )
        .unwrap();
        midi.set(
            "cc",
            lua.create_function(|lua, (channel, controller, value): (u8, u8, u8)| {
                lua.create_string([0xB0 | (channel & 0x0F), controller, value])
            })
            .unwrap(),
        )
        .unwrap();
        midi.set(
            "note_on",
            lua.create_function(|lua, (channel, note, velocity): (u8, u8, u8)| {
                lua.create_string([0x90 | (channel & 0x0F), note, velocity])
            })
            .unwrap(),
        )
        .unwrap();
        suhina.set("midi", midi).unwrap();

        let recorded = Rc::clone(&commands);
        let current = Rc::clone(&engine);
        suhina
            .set(
                "command",
                lua.create_function(move |_, args: Variadic<Value>| {
                    let id = args.first().and_then(text).unwrap_or_default();
                    let params = args.get(1).and_then(Value::as_table);
                    let field = |key: &str| params.and_then(|t| t.get::<Value>(key).ok());
                    let count = |key: &str| field(key).and_then(|v| number(&v)).map(|n| n as u32);
                    let text_field = |key: &str| field(key).and_then(|v| text(&v));
                    let tracks: Vec<u32> = field("tracks")
                        .and_then(|v| match v {
                            Value::Table(table) => Some(
                                table
                                    .sequence_values::<Value>()
                                    .filter_map(Result::ok)
                                    .filter_map(|v| number(&v))
                                    .map(|n| n as u32)
                                    .collect(),
                            ),
                            _ => None,
                        })
                        .unwrap_or_default();
                    let (scene, scene_by_id) = match field("scene") {
                        Some(Value::Table(table)) => (table.get::<Value>("id").ok().and_then(|id| number(&id)), true),
                        Some(v) => (number(&v), false),
                        None => (None, false),
                    };
                    let device = field("device").and_then(|v| match v {
                        Value::Integer(n) => Some(n.to_string()),
                        Value::Number(n) => Some(format!("{n:?}")),
                        Value::String(s) => Some(s.to_string_lossy().to_string()),
                        _ => None,
                    });
                    let command = Command {
                        id,
                        track: count("track"),
                        tracks,
                        tracks_count: count("tracks"),
                        track_name: field("track").and_then(|v| text(&v)),
                        device,
                        param: text_field("param"),
                        value: field("value").and_then(|v| number(&v)),
                        value_text: text_field("value"),
                        normalized: field("normalized").and_then(|v| number(&v)),
                        assign: text_field("assign"),
                        scene: scene.map(|n| n as u64),
                        scene_by_id,
                        bpm: field("bpm").and_then(|v| number(&v)),
                        db: field("db").and_then(|v| number(&v)),
                        db_text: text_field("db"),
                        on: field("on").and_then(|v| match v {
                            Value::Boolean(on) => Some(on),
                            _ => None,
                        }),
                        level: field("level").and_then(|v| number(&v)),
                        level_text: text_field("level"),
                        pan: field("pan").and_then(|v| number(&v)),
                        return_track: count("return"),
                        gesture: args.get(2).and_then(text),
                    };
                    let mut current = current.borrow_mut();
                    let refused = current.refusals.iter_mut().find(|(id, left)| *id == command.id && *left > 0).map(
                        |(_, left)| {
                            *left -= 1;
                            "the audio engine is not taking commands (queue full)".to_string()
                        },
                    );
                    if refused.is_none() {
                        if command.id == "transport.setTempo"
                            && let Some(bpm) = command.bpm
                        {
                            current.tempo = bpm;
                        } else if command.id == "output.setCueVolume" {
                            current.cue_db = command.db;
                        }
                    }
                    drop(current);
                    recorded.borrow_mut().push(command);
                    Ok(match refused {
                        Some(error) => (false, Some(error)),
                        None => (true, None),
                    })
                })
                .unwrap(),
            )
            .unwrap();
        let written = Rc::clone(&sends);
        suhina
            .set(
                "send",
                lua.create_function(move |_, (port, bytes): (String, LuaString)| {
                    written.borrow_mut().push((port.clone(), bytes.as_bytes().to_vec()));
                    Ok(true)
                })
                .unwrap(),
            )
            .unwrap();
        let next = Rc::new(RefCell::new(0u64));
        suhina
            .set(
                "subscribe",
                lua.create_function(move |_, _: Variadic<Value>| {
                    let mut next = next.borrow_mut();
                    *next += 1;
                    Ok(*next)
                })
                .unwrap(),
            )
            .unwrap();
        suhina.set("unsubscribe", lua.create_function(|_, _: Value| Ok(())).unwrap()).unwrap();
        let readable = Rc::clone(&engine);
        suhina
            .set(
                "read",
                lua.create_function(move |lua, args: Variadic<Value>| {
                    let id = args.first().and_then(text).unwrap_or_default();
                    let current = readable.borrow();
                    let value = match id.as_str() {
                        "launcher.state" => {
                            let state = lua.create_table()?;
                            state.set("tempo_bpm", current.tempo)?;
                            Value::Table(state)
                        }
                        "audio.info" => {
                            let state = lua.create_table()?;
                            let chosen = lua.create_table()?;
                            if let Some(db) = current.cue_db {
                                chosen.set("cue_db", db)?;
                            }
                            state.set("chosen", chosen)?;
                            Value::Table(state)
                        }
                        _ => Value::Nil,
                    };
                    Ok((value, Value::Nil))
                })
                .unwrap(),
            )
            .unwrap();
        for name in ["on_port_message", "on_state", "on_ports", "on_tick"] {
            suhina
                .set(
                    name,
                    lua.create_function(move |lua, handler: mlua::Function| {
                        lua.set_named_registry_value(name, handler)
                    })
                    .unwrap(),
                )
                .unwrap();
        }
        lua.globals().set("suhina", suhina).unwrap();
        lua.load(script).exec().unwrap();
        Self { lua, commands, sends, engine, quit_reset }
    }

    /// The ports opening, with one output to send LEDs on.
    fn ports(&self) {
        let inputs = self.lua.create_table().unwrap();
        let outputs = self.lua.create_table().unwrap();
        outputs.set(1, "APC40 mkII out").unwrap();
        let handler: mlua::Function = self.lua.named_registry_value("on_ports").unwrap();
        handler.call::<()>((inputs, outputs)).unwrap();
    }

    /// The controller unplugged: no input or output port is left.
    fn unplugged(&self) {
        let inputs = self.lua.create_table().unwrap();
        let outputs = self.lua.create_table().unwrap();
        let handler: mlua::Function = self.lua.named_registry_value("on_ports").unwrap();
        handler.call::<()>((inputs, outputs)).unwrap();
    }

    /// A selection state: `track`'s `device` with the Utility's parameters.
    fn selection(&self, token: u64, track: u32, path: u32) {
        self.selection_with_gain(token, track, path, 0.0);
    }

    /// The same with the first dial's Gain at `gain`, for the ring guard.
    fn selection_with_gain(&self, token: u64, track: u32, path: u32, gain: f64) {
        self.selection_with_id(token, track, path, 1_000 + u64::from(track) * 100 + u64::from(path), gain);
    }

    /// The same selection with an explicit device identity, for replacing a device at one path.
    fn selection_with_id(&self, token: u64, track: u32, path: u32, device_id: u64, gain: f64) {
        self.selection_with_dials(token, track, path, device_id, gain, DIALS);
    }

    /// The same selection with the dials the replacement device has.
    fn selection_with_dials(&self, token: u64, track: u32, path: u32, device_id: u64, gain: f64, dials: &[&str]) {
        let selection = self.lua.create_table().unwrap();
        selection.set("track", track).unwrap();
        selection.set("track_name", "Drums").unwrap();
        selection.set("device", self.selection_device(path, device_id, gain, dials)).unwrap();
        let handler: mlua::Function = self.lua.named_registry_value("on_state").unwrap();
        handler.call::<()>((token, selection)).unwrap();
    }

    /// The same selection with explicit previous/next device flags, for the arrow LEDs.
    fn selection_with_neighbors(&self, token: u64, track: u32, path: u32, previous: bool, next: bool) {
        let selection = self.lua.create_table().unwrap();
        selection.set("track", track).unwrap();
        selection.set("track_name", "Drums").unwrap();
        let device = self.selection_device(path, 1_000 + u64::from(track) * 100 + u64::from(path), 0.0, DIALS);
        device.set("previous", previous).unwrap();
        device.set("next", next).unwrap();
        selection.set("device", device).unwrap();
        let handler: mlua::Function = self.lua.named_registry_value("on_state").unwrap();
        handler.call::<()>((token, selection)).unwrap();
    }

    /// A selection of Main, or of a track named Main that is not Main, for the Master LED.
    fn selection_main(&self, token: u64, main: bool) {
        let selection = self.lua.create_table().unwrap();
        selection.set("track", 0).unwrap();
        selection.set("track_name", "Main").unwrap();
        selection.set("main", main).unwrap();
        let handler: mlua::Function = self.lua.named_registry_value("on_state").unwrap();
        handler.call::<()>((token, selection)).unwrap();
    }

    /// The locked device's next state, with an explicit identity at the locked path.
    fn locked_device_with_id(&self, path: u32, device_id: u64) {
        let handler: mlua::Function = self.lua.named_registry_value("on_state").unwrap();
        handler.call::<()>((8u64, self.selection_device(path, device_id, 0.0, DIALS))).unwrap();
    }

    /// One Utility-like device reading at `path`, with `device_id`, its first dial's Gain at
    /// `gain`, and `dials` in the panel's order.
    fn selection_device(&self, path: u32, device_id: u64, gain: f64, panel_dials: &[&str]) -> mlua::Table {
        let device = self.lua.create_table().unwrap();
        device.set("path", path).unwrap();
        device.set("device_id", device_id).unwrap();
        device.set("enabled", true).unwrap();
        device.set("previous", true).unwrap();
        device.set("next", true).unwrap();
        // Nine dials with switches and a choice between them, in parameter order; the dials
        // list is the panel's own order, which a knob follows instead.
        let params = [
            ("gain", "continuous", -150.0, 35.0, gain),
            ("mono", "toggle", 0.0, 1.0, 0.0),
            ("balance", "continuous", -1.0, 1.0, 0.0),
            ("width", "continuous", 0.0, 4.0, 1.0),
            ("midSide", "continuous", -1.0, 1.0, 0.0),
            ("bassMonoFrequency", "continuous", 50.0, 500.0, 120.0),
            ("invertLeft", "toggle", 0.0, 1.0, 0.0),
            ("invertRight", "toggle", 0.0, 1.0, 0.0),
            ("channel", "choice", 0.0, 3.0, 0.0),
            ("dial6", "continuous", 0.0, 1.0, 0.0),
            ("dial7", "continuous", 0.0, 1.0, 0.0),
            ("dial8", "continuous", 0.0, 1.0, 0.0),
            ("dial9", "continuous", 0.0, 1.0, 0.0),
            ("attack", "continuous", 0.0005, 60.0, 0.001),
        ];
        let list = self.lua.create_table().unwrap();
        for (index, (id, kind, min, max, value)) in params.iter().enumerate() {
            let param = self.lua.create_table().unwrap();
            param.set("id", *id).unwrap();
            param.set("kind", *kind).unwrap();
            param.set("min", *min).unwrap();
            param.set("max", *max).unwrap();
            param.set("value", *value).unwrap();
            let normalized = if *id == "attack" { 0.5 } else { (*value - *min) / (*max - *min) };
            param.set("normalized", normalized).unwrap();
            param.set("unit", "").unwrap();
            list.set(index + 1, param).unwrap();
        }
        device.set("params", list).unwrap();
        let dials = self.lua.create_table().unwrap();
        for (index, id) in panel_dials.iter().enumerate() {
            dials.set(index + 1, *id).unwrap();
        }
        device.set("dials", dials).unwrap();
        device
    }

    /// A running plug-in's selection, as `project.selection` gives it: numeric parameter ids,
    /// the switches among the sliders, and the sliders' ids in `dials`.
    fn plugin_selection(&self, token: u64, track: u32, path: u32) {
        let selection = self.lua.create_table().unwrap();
        selection.set("track", track).unwrap();
        selection.set("track_name", "Serum").unwrap();
        let device = self.lua.create_table().unwrap();
        device.set("path", path).unwrap();
        device.set("enabled", true).unwrap();
        device.set("previous", true).unwrap();
        device.set("next", true).unwrap();
        let params = [
            (101, "Bypass", "toggle", 0.0, 1.0, 0.0, 1, false),
            (102, "Cutoff", "continuous", 0.0, 1.0, 0.5, 0, false),
            (103, "Mode", "continuous", 0.0, 3.0, 1.0, 3, true),
        ];
        let list = self.lua.create_table().unwrap();
        for (index, (id, name, kind, min, max, value, steps, is_list)) in params.iter().enumerate() {
            let param = self.lua.create_table().unwrap();
            param.set("id", *id).unwrap();
            param.set("name", *name).unwrap();
            param.set("kind", *kind).unwrap();
            param.set("min", *min).unwrap();
            param.set("max", *max).unwrap();
            param.set("value", *value).unwrap();
            param.set("steps", *steps).unwrap();
            param.set("list", *is_list).unwrap();
            param.set("unit", "").unwrap();
            list.set(index + 1, param).unwrap();
        }
        device.set("params", list).unwrap();
        let dials = self.lua.create_table().unwrap();
        dials.set(1, 102).unwrap();
        dials.set(2, 103).unwrap();
        device.set("dials", dials).unwrap();
        selection.set("device", device).unwrap();
        let handler: mlua::Function = self.lua.named_registry_value("on_state").unwrap();
        handler.call::<()>((token, selection)).unwrap();
    }

    /// One port message: CC 16 or a device-section note.
    fn message(&self, bytes: &[u8]) {
        self.message_at(bytes, 0);
    }

    /// One port message with its arrival timestamp in microseconds, for the tap tempo.
    fn message_at(&self, bytes: &[u8], timestamp: u64) {
        let handler: mlua::Function = self.lua.named_registry_value("on_port_message").unwrap();
        let bytes = self.lua.create_string(bytes).unwrap();
        handler.call::<()>((bytes, "APC40 mkII in", timestamp)).unwrap();
    }

    /// The tracks the project's subscription lists, so the track select buttons have ids.
    fn strips(&self, ids: &[u32]) {
        self.strips_with_pan(ids, 0.0);
    }

    /// The same with every track's pan at `pan`, for the pan rings.
    fn strips_with_pan(&self, ids: &[u32], pan: f64) {
        let strips = self.lua.create_table().unwrap();
        for (index, id) in ids.iter().enumerate() {
            let strip = self.lua.create_table().unwrap();
            strip.set("id", *id).unwrap();
            strip.set("pan", pan).unwrap();
            strip.set("crossfade_assign", "off").unwrap();
            strips.set(index + 1, strip).unwrap();
        }
        let handler: mlua::Function = self.lua.named_registry_value("on_state").unwrap();
        handler.call::<()>((3u64, strips)).unwrap();
    }

    /// The strips with their crossfade assigns, then the state read as one look.
    fn strips_assigns(&self, ids: &[(u32, &str)]) {
        let strips = self.lua.create_table().unwrap();
        for (index, (id, assign)) in ids.iter().enumerate() {
            let strip = self.lua.create_table().unwrap();
            strip.set("id", *id).unwrap();
            strip.set("pan", 0.0).unwrap();
            strip.set("crossfade_assign", *assign).unwrap();
            strips.set(index + 1, strip).unwrap();
        }
        let handler: mlua::Function = self.lua.named_registry_value("on_state").unwrap();
        handler.call::<()>((3u64, strips)).unwrap();
    }

    /// The launcher grid's scenes, each with its id, and no clips: enough for the scene
    /// launch buttons and their lights.
    fn launcher_grid(&self, scenes: &[(u64, &str)]) {
        self.launcher_grid_with_color(scenes, None);
    }

    /// The same grid with the clips' colour, as `project.launcher` gives the slot's own or its
    /// track's.
    fn launcher_grid_with_color(&self, scenes: &[(u64, &str)], color: Option<&str>) {
        self.launcher_grid_slots(scenes, color, true);
    }

    /// The same grid with the clips' colour and the clips disabled, as `project.launcher`
    /// reports a switched-off clip.
    fn launcher_grid_with_disabled_color(&self, scenes: &[(u64, &str)], color: Option<&str>) {
        self.launcher_grid_where_enabled(scenes, color, 8, |track| track < 2, false, None);
    }

    /// A grid whose first track's clips have the given launch mode, for gate and repeat pads.
    fn launcher_grid_launch_mode(&self, scenes: &[(u64, &str)], color: Option<&str>, mode: &str) {
        self.launcher_grid_where_enabled(scenes, color, 8, |track| track == 0, true, Some(mode));
    }

    fn launcher_grid_slots(&self, scenes: &[(u64, &str)], color: Option<&str>, clips: bool) {
        self.launcher_grid_tracks(scenes, color, clips, 8);
    }

    /// A wider grid, so the Bank Select arrows have somewhere to scroll.
    fn launcher_grid_big(&self, scenes: &[(u64, &str)]) {
        self.launcher_grid_tracks(scenes, None, true, 9);
    }

    /// Wide enough for the Shift arrow jumps, which move five scenes and eight tracks.
    fn launcher_grid_huge(&self, scenes: &[(u64, &str)]) {
        self.launcher_grid_tracks(scenes, None, true, 17);
    }

    fn launcher_grid_tracks(&self, scenes: &[(u64, &str)], color: Option<&str>, clips: bool, track_count: u32) {
        self.launcher_grid_where(scenes, color, track_count, |track| clips && (track < 2 || track_count > 9));
    }

    /// A nine-track grid with a clip on the ninth track too, outside the 5x8 window.
    fn launcher_grid_with_offwindow_clip(&self, scenes: &[(u64, &str)]) {
        self.launcher_grid_where(scenes, None, 9, |track| track < 2 || track == 8);
    }

    fn launcher_grid_where(
        &self,
        scenes: &[(u64, &str)],
        color: Option<&str>,
        track_count: u32,
        has_clip: impl Fn(u32) -> bool,
    ) {
        self.launcher_grid_where_enabled(scenes, color, track_count, has_clip, true, None);
    }

    fn launcher_grid_where_enabled(
        &self,
        scenes: &[(u64, &str)],
        color: Option<&str>,
        track_count: u32,
        has_clip: impl Fn(u32) -> bool,
        enabled: bool,
        launch_mode: Option<&str>,
    ) {
        let grid = self.lua.create_table().unwrap();
        let list = self.lua.create_table().unwrap();
        for (index, (id, name)) in scenes.iter().enumerate() {
            let scene = self.lua.create_table().unwrap();
            scene.set("scene_id", *id).unwrap();
            scene.set("name", *name).unwrap();
            list.set(index + 1, scene).unwrap();
        }
        grid.set("scenes", list).unwrap();
        let tracks = self.lua.create_table().unwrap();
        for track in 0..track_count {
            let column = self.lua.create_table().unwrap();
            column.set("track", track + 1).unwrap();
            let slots = self.lua.create_table().unwrap();
            for scene in 0..scenes.len() {
                let slot = self.lua.create_table().unwrap();
                if has_clip(track) {
                    slot.set("clip", "Clip").unwrap();
                    slot.set("enabled", enabled).unwrap();
                    if let Some(color) = color {
                        slot.set("color", color).unwrap();
                    }
                    if let Some(mode) = launch_mode {
                        slot.set("launch_mode", mode).unwrap();
                    }
                }
                slot.set("stop_button", true).unwrap();
                slots.set(scene + 1, slot).unwrap();
            }
            column.set("slots", slots).unwrap();
            tracks.set(track + 1, column).unwrap();
        }
        grid.set("tracks", tracks).unwrap();
        let handler: mlua::Function = self.lua.named_registry_value("on_state").unwrap();
        handler.call::<()>((1u64, grid)).unwrap();
    }

    /// A Launcher grid with explicit track ids, in Launcher-column order.
    fn launcher_grid_ids(&self, track_ids: &[u32]) {
        self.launcher_grid_ids_clips(track_ids, false);
    }

    /// The same grid, each column holding a clip when `with_clips` is true, for Session Overview.
    fn launcher_grid_ids_clips(&self, track_ids: &[u32], with_clips: bool) {
        let grid = self.lua.create_table().unwrap();
        let scenes = self.lua.create_table().unwrap();
        let scene = self.lua.create_table().unwrap();
        scene.set("scene_id", 10_u64).unwrap();
        scene.set("name", "Scene").unwrap();
        scenes.set(1, scene).unwrap();
        grid.set("scenes", scenes).unwrap();
        let tracks = self.lua.create_table().unwrap();
        for (index, track) in track_ids.iter().enumerate() {
            let column = self.lua.create_table().unwrap();
            column.set("track", *track).unwrap();
            let slots = self.lua.create_table().unwrap();
            let slot = self.lua.create_table().unwrap();
            if with_clips {
                slot.set("clip", "Clip").unwrap();
                slot.set("enabled", true).unwrap();
                slot.set("color", "#ffffff").unwrap();
                slot.set("launch_mode", "trigger").unwrap();
            } else {
                slot.set("stop_button", true).unwrap();
            }
            slots.set(1, slot).unwrap();
            column.set("slots", slots).unwrap();
            tracks.set(index + 1, column).unwrap();
        }
        grid.set("tracks", tracks).unwrap();
        let handler: mlua::Function = self.lua.named_registry_value("on_state").unwrap();
        handler.call::<()>((1u64, grid)).unwrap();
    }

    /// Strips where `folder` is a presentation folder (role null) and the others are mixer tracks.
    fn strips_with_folder(&self, ids: &[u32], folder: u32) {
        let strips = self.lua.create_table().unwrap();
        let suhina: mlua::Table = self.lua.globals().get("suhina").unwrap();
        let null: Value = suhina.get("null").unwrap();
        for (index, id) in ids.iter().enumerate() {
            let strip = self.lua.create_table().unwrap();
            strip.set("id", *id).unwrap();
            strip.set("pan", 0.0).unwrap();
            strip.set("crossfade_assign", "off").unwrap();
            if *id == folder {
                strip.set("role", null.clone()).unwrap();
            } else {
                strip.set("role", "return").unwrap();
            }
            strips.set(index + 1, strip).unwrap();
        }
        let handler: mlua::Function = self.lua.named_registry_value("on_state").unwrap();
        handler.call::<()>((3u64, strips)).unwrap();
    }

    /// The launcher's state: which track (0 to 7) plays which scene (0 to 4), the rest idle.
    fn launcher_state(&self, playing: &[(u32, u32)]) {
        self.launcher_state_tempo(playing, 120.0);
    }

    /// The launcher's state with the tempo its `tempo_bpm` reports, as the engine now has it.
    fn launcher_state_tempo(&self, playing: &[(u32, u32)], tempo_bpm: f64) {
        self.engine.borrow_mut().tempo = tempo_bpm;
        self.report_launcher_state_tempo(playing, tempo_bpm);
    }

    /// The same reading without changing the engine: feedback the subscription delivers late.
    fn report_launcher_state_tempo(&self, playing: &[(u32, u32)], tempo_bpm: f64) {
        self.report_launcher_state(playing, &[], None, tempo_bpm);
    }

    /// A reading with a queued clip on each named track, and optionally a queued stop.
    fn launcher_state_queued(&self, playing: &[(u32, u32)], queued: &[(u32, u32)]) {
        self.report_launcher_state(playing, queued, None, 120.0);
    }

    /// A reading with a stop queued on `track`.
    fn launcher_state_stop(&self, playing: &[(u32, u32)], track: u32) {
        self.report_launcher_state(playing, &[], Some(track), 120.0);
    }

    /// A stopped transport reading, as after starting and stopping or before the first start.
    fn launcher_state_stopped(&self, playing: &[(u32, u32)]) {
        self.report_launcher_state_running(playing, &[], None, 120.0, false);
    }

    fn report_launcher_state(&self, playing: &[(u32, u32)], queued: &[(u32, u32)], stop: Option<u32>, tempo_bpm: f64) {
        self.report_launcher_state_running(playing, queued, stop, tempo_bpm, true);
    }

    fn report_launcher_state_running(
        &self,
        playing: &[(u32, u32)],
        queued: &[(u32, u32)],
        stop: Option<u32>,
        tempo_bpm: f64,
        running: bool,
    ) {
        let state = self.lua.create_table().unwrap();
        state.set("running", running).unwrap();
        state.set("tempo_bpm", tempo_bpm).unwrap();
        let tracks = self.lua.create_table().unwrap();
        for track in 0..8u32 {
            let column = self.lua.create_table().unwrap();
            if let Some((_, scene)) = playing.iter().find(|(t, _)| *t == track) {
                let now = self.lua.create_table().unwrap();
                now.set("scene", *scene).unwrap();
                column.set("playing", now).unwrap();
            }
            if stop == Some(track) {
                column.set("queued", "stop").unwrap();
            } else if let Some((_, scene)) = queued.iter().find(|(t, _)| *t == track) {
                let next = self.lua.create_table().unwrap();
                next.set("scene", *scene).unwrap();
                column.set("queued", next).unwrap();
            }
            tracks.set(track + 1, column).unwrap();
        }
        state.set("tracks", tracks).unwrap();
        let handler: mlua::Function = self.lua.named_registry_value("on_state").unwrap();
        handler.call::<()>((2u64, state)).unwrap();
    }

    /// The record state, as `record.state` gives it: whether the arrangement records.
    fn record_state(&self, arrangement: bool) {
        self.record_state_with(arrangement, None);
    }

    /// The same with a take running into `track`'s slot of `scene`, for the second press.
    fn record_slot_take(&self, track: u32, scene: u32) {
        self.record_state_with(false, Some((track, scene)));
    }

    /// The audio output's state: the cue's level in dB, or null for silence, as the engine now
    /// has it.
    fn audio_info(&self, cue_db: Option<f64>) {
        self.engine.borrow_mut().cue_db = cue_db;
        self.report_audio_info(cue_db);
    }

    /// The same reading without changing the engine: cue feedback the subscription delivers late.
    fn report_audio_info(&self, cue_db: Option<f64>) {
        let state = self.lua.create_table().unwrap();
        let chosen = self.lua.create_table().unwrap();
        if let Some(db) = cue_db {
            chosen.set("cue_db", db).unwrap();
        }
        state.set("chosen", chosen).unwrap();
        let handler: mlua::Function = self.lua.named_registry_value("on_state").unwrap();
        handler.call::<()>((6u64, state)).unwrap();
    }

    /// The window's detail-area state, as `view.state` gives it.
    fn view_state(&self, detail_open: bool, detail_devices: bool) {
        let state = self.lua.create_table().unwrap();
        state.set("detail_open", detail_open).unwrap();
        state.set("detail_devices", detail_devices).unwrap();
        let handler: mlua::Function = self.lua.named_registry_value("on_state").unwrap();
        handler.call::<()>((7u64, state)).unwrap();
    }

    /// The locked device's next subscription state: it is gone, as `device.read` answers null.
    fn locked_missing(&self) {
        let suhina: mlua::Table = self.lua.globals().get("suhina").unwrap();
        let null: Value = suhina.get("null").unwrap();
        let handler: mlua::Function = self.lua.named_registry_value("on_state").unwrap();
        handler.call::<()>((8u64, null)).unwrap();
    }

    fn record_state_with(&self, arrangement: bool, slot_take: Option<(u32, u32)>) {
        let state = self.lua.create_table().unwrap();
        state.set("arrangement", arrangement).unwrap();
        let takes = self.lua.create_table().unwrap();
        if let Some((track, scene)) = slot_take {
            let take = self.lua.create_table().unwrap();
            take.set("track", track).unwrap();
            let into = self.lua.create_table().unwrap();
            into.set("scene", scene).unwrap();
            take.set("into", into).unwrap();
            takes.set(1, take).unwrap();
        }
        state.set("takes", takes).unwrap();
        let handler: mlua::Function = self.lua.named_registry_value("on_state").unwrap();
        handler.call::<()>((5u64, state)).unwrap();
    }

    /// Strips with their armed state and sends: each send's return id and level in dB.
    fn strips_mixer(&self, entries: &[(u32, bool, &[f64])]) {
        let entries: Vec<(u32, f64, bool, &[f64])> =
            entries.iter().map(|(id, armed, levels)| (*id, 0.0, *armed, *levels)).collect();
        self.strips_mixer_with_pan(&entries);
    }

    /// The same with each strip's pan, for the encoder rings.
    fn strips_mixer_with_pan(&self, entries: &[(u32, f64, bool, &[f64])]) {
        let strips = self.lua.create_table().unwrap();
        for track in 0..8u32 {
            let strip = self.lua.create_table().unwrap();
            let (id, pan, armed, levels) = entries
                .get(track as usize)
                .map_or((track + 1, 0.0, false, &[][..]), |(id, pan, armed, levels)| (*id, *pan, *armed, *levels));
            strip.set("id", id).unwrap();
            strip.set("pan", pan).unwrap();
            strip.set("armed", armed).unwrap();
            strip.set("crossfade_assign", "off").unwrap();
            let sends = self.lua.create_table().unwrap();
            for (index, level) in levels.iter().enumerate() {
                let send = self.lua.create_table().unwrap();
                send.set("return", 100 + index as u32).unwrap();
                send.set("level_db", *level).unwrap();
                sends.set(index + 1, send).unwrap();
            }
            strip.set("sends", sends).unwrap();
            strips.set(track + 1, strip).unwrap();
        }
        let handler: mlua::Function = self.lua.named_registry_value("on_state").unwrap();
        handler.call::<()>((3u64, strips)).unwrap();
    }

    fn last_command(&self) -> Command {
        self.commands.borrow().last().cloned().unwrap_or_default()
    }

    fn commands(&self) -> Vec<String> {
        self.commands.borrow().iter().map(|c| c.id.clone()).collect()
    }

    /// Makes the stand-in refuse `id` the next `times` times, as a full command queue does.
    fn refuse_command(&self, id: &str, times: u32) {
        self.engine.borrow_mut().refusals.push((id.to_string(), times));
    }

    /// Calls the script's tick handler, as the host's heartbeat does.
    fn tick(&self) {
        let handler: mlua::Function = self.lua.named_registry_value("on_tick").unwrap();
        handler.call::<()>(()).unwrap();
    }

    fn send_value(&self, status: u8, control: u8) -> Option<u8> {
        self.sends.borrow().iter().rev().find_map(|(_, bytes)| match bytes.as_slice() {
            [s, c, v] if *s == status && *c == control => Some(*v),
            _ => None,
        })
    }

    /// The latest LED value written to a note on `channel` (0 is the primary channel).
    fn last_note(&self, channel: u8, note: u8) -> Option<u8> {
        self.send_value(0x90 | (channel & 0x0F), note)
    }

    /// The latest ring value written to `controller` on channel 0.
    fn last_cc(&self, controller: u8) -> Option<u8> {
        self.send_value(0xB0, controller)
    }

    /// The latest note LED value written after `before` messages.
    fn note_since(&self, before: usize, channel: u8, note: u8) -> Option<u8> {
        let status = 0x90 | (channel & 0x0F);
        self.sends.borrow()[before..].iter().rev().find_map(|(_, bytes)| match bytes.as_slice() {
            [s, n, v] if *s == status && *n == note => Some(*v),
            _ => None,
        })
    }

    /// The latest ring value written after `before` messages.
    fn cc_since(&self, before: usize, controller: u8) -> Option<u8> {
        self.sends.borrow()[before..].iter().rev().find_map(|(_, bytes)| match bytes.as_slice() {
            [0xB0, c, v] if *c == controller => Some(*v),
            _ => None,
        })
    }

    fn knob(&self, knob: u8, value: u8) {
        self.message(&[0xB0, 16 + knob, value]);
    }

    fn encoder(&self, track: u8, value: u8) {
        self.message(&[0xB0, 48 + track, value]);
    }

    fn press(&self, note: u8) {
        self.message(&[0x90, note, 127]);
    }

    fn release(&self, note: u8) {
        self.message(&[0x80, note, 0]);
    }
}

#[test]
fn the_device_knobs_turn_the_selected_devices_parameters_in_banks_of_eight() {
    let fake = Fake::new(include_str!("../../../packs/apc40-mkii/script.lua"));
    fake.ports();
    // The selection the window and commands share: track 1, the Utility at path 0.
    fake.selection(4, 1, 0);

    // The first knob, full: the panel's first dial, not the parameter list's first.
    fake.knob(0, 127);
    let command = fake.last_command();
    assert_eq!(command.id, "device.setParam", "{command:?}");
    assert_eq!(command.track, Some(1), "{command:?}");
    assert_eq!(command.device.as_deref(), Some("0"), "{command:?}");
    assert_eq!(command.param.as_deref(), Some("dial6"), "{command:?}");
    assert_eq!(command.value, None, "a dial with a normalized position: {command:?}");
    assert!((command.normalized.unwrap_or_default() - 1.0).abs() < 1e-6, "{command:?}");
    assert_eq!(command.gesture.as_deref(), Some("apc40-mkii device 1:0:dial6"), "{command:?}");

    // The panel's second dial is Gain; the switch between them in the parameter list is skipped.
    fake.knob(1, 127);
    let command = fake.last_command();
    assert_eq!(command.param.as_deref(), Some("gain"), "{command:?}");
    assert_eq!(command.value, None, "{command:?}");
    assert!((command.normalized.unwrap_or_default() - 1.0).abs() < 1e-6, "{command:?}");
    // Bank right, then the first knob: the ninth dial.
    fake.press(61);
    fake.knob(0, 127);
    let command = fake.last_command();
    assert_eq!(command.param.as_deref(), Some("dial9"), "{command:?}");
    // Bank left, then the first knob at zero: the first dial at its minimum.
    fake.press(60);
    fake.knob(0, 0);
    let command = fake.last_command();
    assert_eq!(command.param.as_deref(), Some("dial6"), "{command:?}");
    assert!(command.normalized.unwrap_or_default() < 0.001, "{command:?}");
}

/// A plug-in's generated panel gives its sliders to the knobs, in the panel's order: a switch
/// between them stays on the panel, and a numeric parameter id reaches `device.setParam` as the
/// text it takes (#1679).
#[test]
fn a_plugins_sliders_take_the_device_knobs_in_panel_order() {
    let fake = Fake::new(include_str!("../../../packs/apc40-mkii/script.lua"));
    fake.ports();
    fake.plugin_selection(4, 2, 1);
    // The first knob at half: the panel's first slider, not the switch before it.
    fake.knob(0, 64);
    let command = fake.last_command();
    assert_eq!(command.id, "device.setParam", "{command:?}");
    assert_eq!(command.track, Some(2), "{command:?}");
    assert_eq!(command.device.as_deref(), Some("1"), "{command:?}");
    assert_eq!(command.param.as_deref(), Some("102"), "the numeric id as text: {command:?}");
    assert_eq!(command.normalized, None, "a plug-in takes its own value: {command:?}");
    assert!((command.value.unwrap_or_default() - 64.0 / 127.0).abs() < 1e-6, "{command:?}");
    // The next slider, a list of four: its value is across the plug-in's range.
    fake.knob(1, 127);
    let command = fake.last_command();
    assert_eq!(command.param.as_deref(), Some("103"), "{command:?}");
    assert!((command.value.unwrap_or_default() - 3.0).abs() < 1e-6, "{command:?}");
    // Halfway along the four-choice list snaps to the panel's step, not 1.5118 between them.
    fake.knob(1, 64);
    let command = fake.last_command();
    assert_eq!(command.param.as_deref(), Some("103"), "{command:?}");
    assert!((command.value.unwrap_or_default() - 2.0).abs() < 1e-6, "{command:?}");
}

/// A logarithmic dial sends the reading's normalized position, not a linear value: its knob
/// position is the panel's, and its ring draws that same position (#1718).
#[test]
fn a_log_dial_sends_and_draws_its_normalized_position() {
    let fake = Fake::new(include_str!("../../../packs/apc40-mkii/script.lua"));
    fake.ports();
    fake.selection(4, 1, 0);
    // Bank right: its second knob is the stand-in's tenth dial, the logarithmic attack.
    let before = fake.sends.borrow().len();
    fake.press(61);
    assert!(
        fake.sends.borrow()[before..].iter().any(|(_, bytes)| bytes.as_slice() == [0xB0, 17, 64].as_slice()),
        "the reading's 0.5 draws at 64: {:?}",
        &fake.sends.borrow()[before..]
    );
    let after_knob = fake.sends.borrow().len();
    fake.knob(1, 64);
    let command = fake.last_command();
    assert_eq!(command.param.as_deref(), Some("attack"), "{command:?}");
    assert_eq!(command.value, None, "{command:?}");
    assert!((command.normalized.unwrap_or_default() - 64.0 / 127.0).abs() < 1e-6, "{command:?}");
    assert!(
        !fake.sends.borrow()[after_knob..].iter().any(|(_, bytes)| bytes.as_slice() == [0xB0, 17, 64].as_slice()),
        "the turn does not write the ring: {:?}",
        &fake.sends.borrow()[after_knob..]
    );
}

#[test]
fn the_device_arrows_select_the_previous_and_next_device() {
    let fake = Fake::new(include_str!("../../../packs/apc40-mkii/script.lua"));
    fake.ports();
    fake.selection(4, 1, 0);
    fake.press(59);
    assert_eq!(fake.last_command().id, "device.selectNext", "{:?}", fake.commands());
    fake.press(58);
    assert_eq!(fake.last_command().id, "device.selectPrevious", "{:?}", fake.commands());
}

/// A strip past the Launcher columns is a return and selects its own track; a surface index
/// with no strip at all still controls nothing, so a stale index cannot pick another track.
#[test]
fn a_return_strip_selects_its_track_and_an_absent_strip_does_nothing() {
    let fake = Fake::new(include_str!("../../../packs/apc40-mkii/script.lua"));
    fake.ports();
    fake.strips(&[10, 2, 3]);
    fake.launcher_grid_ids(&[2, 3]);
    // The two columns map by id past the group at the head of the project's track list.
    fake.message(&[0x90, 51, 127]);
    assert_eq!(fake.last_command().track, Some(2), "{:?}", fake.last_command());
    fake.message(&[0x91, 51, 127]);
    assert_eq!(fake.last_command().track, Some(3), "{:?}", fake.last_command());
    // The third strip has no Launcher column, so it is a return and selects its track.
    fake.message(&[0x92, 51, 127]);
    assert_eq!(fake.last_command().track, Some(10), "{:?}", fake.last_command());
    // A fourth surface index has no strip at all.
    let before = fake.commands().len();
    fake.message(&[0x93, 51, 127]);
    assert_eq!(fake.commands().len(), before, "the absent strip sent a command: {:?}", fake.commands());
}

/// The Master LED follows the selection's `main` flag, not a track's name, and the Device arrows
/// follow whether each direction has a device.
#[test]
fn master_and_device_arrow_leds_follow_the_selection_flags() {
    let fake = Fake::new(include_str!("../../../packs/apc40-mkii/script.lua"));
    fake.ports();
    fake.selection_main(4, false);
    assert!(
        !fake.sends.borrow().iter().any(|(_, bytes)| bytes.as_slice() == [0x90, 80, 127].as_slice()),
        "a track named Main is not the main channel: {:?}",
        fake.sends.borrow()
    );
    fake.selection_main(4, true);
    assert!(
        fake.sends.borrow().iter().any(|(_, bytes)| bytes.as_slice() == [0x90, 80, 127].as_slice()),
        "the main channel lights Master: {:?}",
        fake.sends.borrow()
    );
    fake.selection_with_neighbors(4, 1, 0, false, true);
    assert!(
        fake.sends.borrow().iter().any(|(_, bytes)| bytes.as_slice() == [0x90, 58, 0].as_slice()),
        "Device Left is dark at the chain's start: {:?}",
        fake.sends.borrow()
    );
    assert!(
        fake.sends.borrow().iter().any(|(_, bytes)| bytes.as_slice() == [0x90, 59, 127].as_slice()),
        "Device Right is lit when a next device exists: {:?}",
        fake.sends.borrow()
    );
    fake.selection_with_neighbors(4, 1, 0, true, false);
    assert!(
        fake.sends.borrow().iter().any(|(_, bytes)| bytes.as_slice() == [0x90, 58, 127].as_slice()),
        "Device Left is lit when a previous device exists: {:?}",
        fake.sends.borrow()
    );
    assert!(
        fake.sends.borrow().iter().any(|(_, bytes)| bytes.as_slice() == [0x90, 59, 0].as_slice()),
        "Device Right is dark at the chain's end: {:?}",
        fake.sends.borrow()
    );
}

/// The Detail View and Clip/Device View LEDs follow the window's detail area, including changes
/// made without the controller.
#[test]
fn the_view_leds_follow_the_window() {
    let fake = Fake::new(include_str!("../../../packs/apc40-mkii/script.lua"));
    fake.ports();
    let before = fake.sends.borrow().len();
    fake.view_state(true, true);
    assert_eq!(fake.note_since(before, 0, 65), Some(127), "Detail View lights while the area is open");
    assert_eq!(fake.note_since(before, 0, 64), Some(127), "Clip/Device View lights while devices show");
    // A clip view: the Detail LED stays on, the Clip/Device LED goes dark.
    let before = fake.sends.borrow().len();
    fake.view_state(true, false);
    assert_eq!(fake.note_since(before, 0, 64), Some(0), "Clip view clears Clip/Device in a new write");
    assert_eq!(fake.last_note(0, 65), Some(127), "Detail View stays lit");
    // Closed: both go dark, each written after the close.
    let before = fake.sends.borrow().len();
    fake.view_state(false, false);
    assert_eq!(fake.note_since(before, 0, 65), Some(0), "closing clears Detail View in a new write");
    assert_eq!(fake.last_note(0, 64), Some(0), "Clip/Device stays dark after closing");
    assert_eq!(fake.note_since(before, 0, 64), None, "Clip/Device is not rewritten while already dark");
}

#[test]
fn the_track_and_master_select_buttons_set_the_selection() {
    let fake = Fake::new(include_str!("../../../packs/apc40-mkii/script.lua"));
    fake.ports();
    fake.strips(&[7, 8]);
    // Track select button 1, then master: the commands the window and MCP run.
    fake.press(51);
    let command = fake.last_command();
    assert_eq!(command.id, "track.select", "{command:?}");
    assert_eq!(command.track, Some(7), "{command:?}");
    fake.press(80);
    let command = fake.last_command();
    assert_eq!(command.id, "track.select", "{command:?}");
    assert_eq!(command.track_name.as_deref(), Some("main"), "{command:?}");
}

/// A clip pad takes the colour the window gives its clip — the clip's own or its track's —
/// snapped to the hardware's palette, not a fixed white (#1677).
#[test]
fn the_clip_pads_take_the_colours_the_window_shows() {
    let fake = Fake::new(include_str!("../../../packs/apc40-mkii/script.lua"));
    fake.ports();
    let before = fake.sends.borrow().len();
    fake.launcher_grid_with_color(&[(10, "Intro")], Some("#ff0000"));
    let sent = fake.sends.borrow()[before..].to_vec();
    assert!(
        sent.iter().any(|(_, bytes)| bytes.as_slice() == [0x90, 32, 5].as_slice()),
        "the first track's clip is red: {sent:?}"
    );
    assert!(
        sent.iter().any(|(_, bytes)| bytes.as_slice() == [0x90, 33, 5].as_slice()),
        "the second track's clip is red too: {sent:?}"
    );
    let before = fake.sends.borrow().len();
    fake.launcher_grid_with_color(&[(10, "Intro")], Some("#00ff00"));
    let sent = fake.sends.borrow()[before..].to_vec();
    assert!(
        sent.iter().any(|(_, bytes)| bytes.as_slice() == [0x90, 32, 21].as_slice()),
        "the palette's green: {sent:?}"
    );
    // A clip the project gives no colour is the old white.
    let before = fake.sends.borrow().len();
    fake.launcher_grid_with_color(&[(10, "Intro")], None);
    assert!(
        fake.sends.borrow()[before..].iter().any(|(_, bytes)| bytes.as_slice() == [0x90, 32, 3].as_slice()),
        "no colour is white: {:?}",
        &fake.sends.borrow()[before..]
    );
}

/// A vivid clip color takes the palette's vivid entry, not the pale sibling a raw sRGB distance
/// picks: #ff9939 goes to velocity 96 (#ff7f00), not 8 (#ffbd6c).
#[test]
fn a_vivid_clip_color_takes_the_vivid_palette_entry() {
    let fake = Fake::new(include_str!("../../../packs/apc40-mkii/script.lua"));
    fake.ports();
    let before = fake.sends.borrow().len();
    fake.launcher_grid_with_color(&[(10, "Intro")], Some("#ff9939"));
    let sent = fake.sends.borrow()[before..].to_vec();
    assert!(
        sent.iter().any(|(_, bytes)| bytes.as_slice() == [0x90, 32, 96].as_slice()),
        "the orange clip takes the vivid palette orange: {sent:?}"
    );
    assert!(
        sent.iter().all(|(_, bytes)| bytes.as_slice() != [0x90, 32, 8].as_slice()),
        "the orange clip does not take the pale palette orange: {sent:?}"
    );
}

/// A dark purple clip stays purple instead of taking the blue entry beside it: #775dbd goes to
/// velocity 69 (#2500cc), not 92 (#3151c6).
#[test]
fn a_dark_purple_clip_stays_purple() {
    let fake = Fake::new(include_str!("../../../packs/apc40-mkii/script.lua"));
    fake.ports();
    let before = fake.sends.borrow().len();
    fake.launcher_grid_with_color(&[(10, "Intro")], Some("#775dbd"));
    let sent = fake.sends.borrow()[before..].to_vec();
    assert!(
        sent.iter().any(|(_, bytes)| bytes.as_slice() == [0x90, 32, 69].as_slice()),
        "the dark purple clip takes the dark purple entry: {sent:?}"
    );
    assert!(
        sent.iter().all(|(_, bytes)| bytes.as_slice() != [0x90, 32, 92].as_slice()),
        "the dark purple clip does not take the blue entry beside it: {sent:?}"
    );
}

/// A disabled clip takes a darker entry than the same clip enabled, even when its color is
/// already near the palette's dark end: #2a1a4a goes to velocity 51 when enabled and 47 when
/// disabled (#0f0030 to #000019), so the pad still dims.
#[test]
fn a_disabled_clip_takes_a_darker_entry_than_its_enabled_color() {
    let fake = Fake::new(include_str!("../../../packs/apc40-mkii/script.lua"));
    fake.ports();
    let before = fake.sends.borrow().len();
    fake.launcher_grid_with_color(&[(10, "Intro")], Some("#2a1a4a"));
    let sent = fake.sends.borrow()[before..].to_vec();
    assert!(
        sent.iter().any(|(_, bytes)| bytes.as_slice() == [0x90, 32, 51].as_slice()),
        "the enabled clip takes the dark purple entry: {sent:?}"
    );
    let before = fake.sends.borrow().len();
    fake.launcher_grid_with_disabled_color(&[(10, "Intro")], Some("#2a1a4a"));
    let sent = fake.sends.borrow()[before..].to_vec();
    assert!(
        sent.iter().any(|(_, bytes)| bytes.as_slice() == [0x90, 32, 47].as_slice()),
        "the disabled clip takes a darker entry: {sent:?}"
    );
    assert!(
        sent.iter().all(|(_, bytes)| bytes.as_slice() != [0x90, 32, 51].as_slice()),
        "the disabled clip does not keep the enabled entry: {sent:?}"
    );
}

/// A scene launch button lights green while its whole row plays, and a press on a lit one stops
/// that scene; a blank one launches it (#1677).
#[test]
fn the_scene_launch_buttons_light_and_toggle_their_scene() {
    let fake = Fake::new(include_str!("../../../packs/apc40-mkii/script.lua"));
    fake.ports();
    fake.launcher_grid(&[(10, "Intro"), (11, "Verse"), (12, "Chorus"), (13, "Bridge"), (14, "Out")]);
    // Both tracks play scene 1 (the second row): its launch button is green, the first blank.
    let before = fake.sends.borrow().len();
    fake.launcher_state(&[(0, 1), (1, 1)]);
    let sent = fake.sends.borrow()[before..].to_vec();
    assert!(
        sent.iter().any(|(_, bytes)| bytes.as_slice() == [0x90, 83, 21].as_slice()),
        "the playing scene lights green: {sent:?}"
    );
    assert!(
        !sent.iter().any(|(_, bytes)| bytes.as_slice() == [0x90, 82, 21].as_slice()),
        "a stopped scene is not lit: {sent:?}"
    );
    // A press on the lit scene stops the row it launched.
    fake.press(83);
    let command = fake.last_command();
    assert_eq!(command.id, "scene.stop", "{command:?}");
    assert_eq!(command.scene, Some(11), "{command:?}");
    // Stopped, it goes blank, and a press launches it again.
    let before = fake.sends.borrow().len();
    fake.launcher_state(&[]);
    assert!(
        fake.sends.borrow()[before..].iter().any(|(_, bytes)| bytes.as_slice() == [0x90, 83, 0].as_slice()),
        "the stopped scene blanks: {:?}",
        &fake.sends.borrow()[before..]
    );
    fake.press(83);
    let command = fake.last_command();
    assert_eq!(command.id, "scene.launch", "{command:?}");
    assert_eq!(command.scene, Some(11), "{command:?}");
    // A clip outside the eight-track window still counts: the scene is not fully playing, so
    // its visible button is blank and a press launches rather than stops.
    fake.launcher_grid_with_offwindow_clip(&[(10, "Intro")]);
    let before = fake.sends.borrow().len();
    fake.launcher_state(&[(0, 0), (1, 0)]);
    let sent = fake.sends.borrow()[before..].to_vec();
    assert!(
        !sent.iter().any(|(_, bytes)| bytes.as_slice() == [0x90, 82, 21].as_slice()),
        "the ninth track's stopped clip keeps the scene blank: {sent:?}"
    );
    fake.press(82);
    assert_eq!(fake.last_command().id, "scene.launch", "{:?}", fake.commands());
}

/// Pan, Sends and User take the eight encoders: pan, a return's send (paged by another Sends
/// press), and nothing in User mode, where the encoders are left alone. Their buttons light the
/// open mode.
#[test]
fn the_encoder_modes_take_pan_sends_and_user() {
    let fake = Fake::new(include_str!("../../../packs/apc40-mkii/script.lua"));
    fake.ports();
    fake.strips_mixer(&[(7, false, &[-6.0, -12.0])]);
    assert!(
        fake.sends.borrow().iter().any(|(_, bytes)| bytes.as_slice() == [0x90, 87, 127].as_slice()),
        "Pan is the open mode: {:?}",
        fake.sends.borrow()
    );
    // Pan: the first encoder at full left.
    fake.encoder(0, 0);
    let command = fake.last_command();
    assert_eq!(command.id, "track.setPan", "{command:?}");
    assert_eq!(command.tracks, [7], "{command:?}");
    assert!((command.pan.unwrap_or_default() + 1.0).abs() < 1e-6, "{command:?}");
    // Sends: the first send, full up.
    fake.press(88);
    fake.release(88);
    fake.encoder(0, 127);
    let command = fake.last_command();
    assert_eq!(command.id, "track.setSend", "{command:?}");
    assert_eq!(command.track, Some(7), "{command:?}");
    assert_eq!(command.return_track, Some(100), "{command:?}");
    assert!((command.level.unwrap_or_default()).abs() < 1e-6, "{command:?}");
    assert_eq!(command.gesture.as_deref(), Some("apc40-mkii send 7:100"), "{command:?}");
    // Sends again pages to the second return; its bottom is silence.
    fake.press(88);
    fake.release(88);
    fake.encoder(0, 0);
    let command = fake.last_command();
    assert_eq!(command.id, "track.setSend", "{command:?}");
    assert_eq!(command.return_track, Some(101), "{command:?}");
    assert_eq!(command.level, None, "silence has no numeric level: {command:?}");
    assert_eq!(command.level_text.as_deref(), Some("-inf"), "silence is the '-inf' text: {command:?}");
    // Pan again, and the knob is a pan once more.
    fake.press(87);
    fake.encoder(0, 127);
    let command = fake.last_command();
    assert_eq!(command.id, "track.setPan", "{command:?}");
    assert_eq!(command.tracks, [7], "{command:?}");
    assert!(command.pan.unwrap_or_default() > 0.9, "{command:?}");
    // User: lit, the rings off, and the encoders send no command at all.
    fake.press(89);
    assert!(
        fake.sends.borrow().iter().any(|(_, bytes)| bytes.as_slice() == [0x90, 89, 127].as_slice()),
        "User lights: {:?}",
        fake.sends.borrow()
    );
    let before = fake.commands.borrow().len();
    fake.encoder(0, 64);
    assert_eq!(fake.commands.borrow().len(), before, "User leaves the encoder alone: {:?}", fake.commands());
}

/// Holding Sends and pressing a Track Select chooses that send page; the track is not selected
/// and the release does not page again.
#[test]
fn holding_sends_and_a_track_select_chooses_the_send_page() {
    let fake = Fake::new(include_str!("../../../packs/apc40-mkii/script.lua"));
    fake.ports();
    fake.strips_mixer(&[(7, false, &[-6.0, -12.0])]);
    fake.press(88);
    fake.message(&[0x92, 51, 127]);
    assert!(
        !fake.commands().iter().any(|id| id == "track.select"),
        "the Track Select chooses a send while Sends is held: {:?}",
        fake.commands()
    );
    fake.encoder(0, 127);
    assert_eq!(fake.last_command().return_track, Some(101), "{:?}", fake.last_command());
    // The release is not another page: the second send stays under the encoder.
    fake.release(88);
    fake.encoder(0, 127);
    assert_eq!(fake.last_command().return_track, Some(101), "{:?}", fake.last_command());
}

/// A ring value reported for one mode is not an echo of the next mode's value: returning to Pan
/// restores its ring rather than leaving the Sends position in place.
#[test]
fn changing_an_encoders_mode_forgets_its_old_echoes() {
    let fake = Fake::new(include_str!("../../../packs/apc40-mkii/script.lua"));
    fake.ports();
    fake.strips_mixer(&[(7, false, &[-60.0])]);
    // The pan is centred: its ring is at 64, and the encoder reports that same value.
    fake.encoder(0, 64);
    fake.press(88);
    let before = fake.sends.borrow().len();
    fake.press(87);
    let sent = &fake.sends.borrow()[before..];
    assert!(
        sent.iter().any(|(_, bytes)| bytes.as_slice() == [0xB0, 48, 64].as_slice()),
        "the pan's ring is written again: {sent:?}"
    );
}

/// A settled send turn forgets its reports, as a pan's does: a later change back to an old
/// position still writes the ring.
#[test]
fn a_settled_send_turn_forgets_its_reports() {
    let fake = Fake::new(include_str!("../../../packs/apc40-mkii/script.lua"));
    fake.ports();
    fake.strips_mixer(&[(7, false, &[-6.0])]);
    fake.press(88);
    fake.encoder(0, 127);
    fake.encoder(0, 64);
    for _ in 0..12 {
        fake.strips_mixer(&[(7, false, &[-30.0])]);
    }
    let settled = fake.sends.borrow().len();
    // The window restores the send to 0 dB, the position the encoder reported first.
    fake.strips_mixer(&[(7, false, &[0.0])]);
    assert!(
        fake.sends.borrow()[settled..].iter().any(|(_, bytes)| bytes.as_slice() == [0xB0, 48, 127].as_slice()),
        "the settled send turn's old report does not swallow a later change: {:?}",
        &fake.sends.borrow()[settled..]
    );
}

/// The Record button records the arrangement and lights while it does; Session Record arms
/// empty pads on armed tracks to record and lights while it is armed or a slot take runs.
#[test]
fn the_record_and_session_buttons_toggle_their_lights() {
    let fake = Fake::new(include_str!("../../../packs/apc40-mkii/script.lua"));
    fake.ports();
    fake.strips_mixer(&[(7, true, &[])]);
    fake.record_state(false);
    fake.press(93);
    let command = fake.last_command();
    assert_eq!(command.id, "transport.record", "{command:?}");
    assert_eq!(command.on, Some(true), "{command:?}");
    fake.record_state(true);
    assert!(
        fake.sends.borrow().iter().any(|(_, bytes)| bytes.as_slice() == [0x90, 93, 127].as_slice()),
        "the record light follows the arrangement: {:?}",
        fake.sends.borrow()
    );
    fake.press(102);
    assert!(
        fake.sends.borrow().iter().any(|(_, bytes)| bytes.as_slice() == [0x90, 102, 127].as_slice()),
        "Session Record lights: {:?}",
        fake.sends.borrow()
    );
    // An empty pad on the armed first track records instead of launching.
    fake.launcher_grid_ids(&[7]);
    fake.press(32);
    let command = fake.last_command();
    assert_eq!(command.id, "clip.record", "{command:?}");
    assert_eq!(command.track, Some(7), "{command:?}");
    assert_eq!(command.scene, Some(0), "{command:?}");
    // The take running, the same pad ends it; the Session Record light already says a take runs.
    fake.record_slot_take(7, 0);
    fake.press(32);
    assert_eq!(fake.last_command().id, "clip.launch", "{:?}", fake.commands());
    // Disarmed for session record, the same empty pad with a stop button stops the track.
    fake.record_state(false);
    fake.press(102);
    fake.press(32);
    assert_eq!(fake.last_command().id, "clip.launch", "{:?}", fake.commands());
    // The record button stops the arrangement once the state says it records.
    fake.record_state(true);
    fake.press(93);
    let command = fake.last_command();
    assert_eq!(command.id, "transport.record", "{command:?}");
    assert_eq!(command.on, Some(false), "{command:?}");
}

/// The tempo knob is relative and steps a BPM a click; the nudge buttons step it too; the tap
/// tempo takes the spacing of two taps.
#[test]
fn the_tempo_knob_nudge_and_tap_tempo_set_the_tempo() {
    let fake = Fake::new(include_str!("../../../packs/apc40-mkii/script.lua"));
    fake.ports();
    fake.launcher_state_tempo(&[], 120.0);
    fake.message_at(&[0xB0, 13, 1], 1);
    let command = fake.last_command();
    assert_eq!(command.id, "transport.setTempo", "{command:?}");
    assert!((command.bpm.unwrap_or_default() - 121.0).abs() < 1e-6, "{command:?}");
    assert_eq!(command.gesture.as_deref(), Some("apc40-mkii tempo"), "{command:?}");
    fake.launcher_state_tempo(&[], 121.0);
    fake.message_at(&[0xB0, 13, 127], 2);
    assert!((fake.last_command().bpm.unwrap_or_default() - 120.0).abs() < 1e-6, "{:?}", fake.last_command());
    fake.launcher_state_tempo(&[], 120.0);
    fake.press(101);
    assert!((fake.last_command().bpm.unwrap_or_default() - 121.0).abs() < 1e-6, "{:?}", fake.last_command());
    // A second click before the engine reports the first still adds a BPM.
    fake.press(101);
    assert!((fake.last_command().bpm.unwrap_or_default() - 122.0).abs() < 1e-6, "{:?}", fake.last_command());
    fake.launcher_state_tempo(&[], 122.0);
    fake.press(100);
    assert!((fake.last_command().bpm.unwrap_or_default() - 121.0).abs() < 1e-6, "{:?}", fake.last_command());
    fake.launcher_state_tempo(&[], 121.0);
    // Two taps half a second apart are 120 BPM.
    fake.message_at(&[0x90, 99, 127], 1_000_000);
    fake.message_at(&[0x90, 99, 127], 1_500_000);
    let command = fake.last_command();
    assert_eq!(command.id, "transport.setTempo", "{command:?}");
    assert!((command.bpm.unwrap_or_default() - 120.0).abs() < 1e-6, "{command:?}");
}

/// Relative steps read the value the engine now has rather than matching delayed feedback:
/// reversed bursts can repeat a target, and an edit elsewhere can return to the burst's start.
#[test]
fn relative_tempo_steps_follow_the_engine_not_an_echo() {
    let fake = Fake::new(include_str!("../../../packs/apc40-mkii/script.lua"));
    fake.ports();
    fake.launcher_state_tempo(&[], 120.0);
    // 121, 122, then back to 121: feedback for the first two arrives after all three commands
    // and repeats the final value, which must not make the next click skip to 123.
    fake.press(101);
    fake.press(101);
    fake.press(100);
    fake.report_launcher_state_tempo(&[], 121.0);
    fake.report_launcher_state_tempo(&[], 122.0);
    fake.press(101);
    assert!((fake.last_command().bpm.unwrap_or_default() - 122.0).abs() < 1e-6, "{:?}", fake.last_command());
    // An edit elsewhere back to the burst's start is the base for the next click.
    fake.launcher_state_tempo(&[], 120.0);
    fake.press(101);
    assert!((fake.last_command().bpm.unwrap_or_default() - 121.0).abs() < 1e-6, "{:?}", fake.last_command());
}

/// The metronome button asks the session to toggle, so a fast second press before the
/// subscribed state returns still toggles instead of sending the same value again.
#[test]
fn rapid_metronome_presses_ask_to_toggle_each_time() {
    let fake = Fake::new(include_str!("../../../packs/apc40-mkii/script.lua"));
    fake.ports();
    fake.press(90);
    fake.press(90);
    let commands = fake.commands.borrow();
    assert_eq!(commands.len(), 2, "{commands:?}");
    assert!(
        commands.iter().all(|command| command.id == "transport.setMetronome" && command.on.is_none()),
        "{commands:?}"
    );
}

/// The cue level is a relative knob: a dB a click, silence at its bottom and +12 at its top.
#[test]
fn the_cue_knob_steps_the_cue_volume() {
    let fake = Fake::new(include_str!("../../../packs/apc40-mkii/script.lua"));
    fake.ports();
    fake.audio_info(Some(0.0));
    fake.message(&[0xB0, 47, 1]);
    let command = fake.last_command();
    assert_eq!(command.id, "output.setCueVolume", "{command:?}");
    assert!((command.db.unwrap_or_default() - 1.0).abs() < 1e-6, "{command:?}");
    // A second click before the output reports the first still moves another dB.
    fake.message(&[0xB0, 47, 1]);
    assert!((fake.last_command().db.unwrap_or_default() - 2.0).abs() < 1e-6, "{:?}", fake.last_command());
    fake.audio_info(Some(2.0));
    fake.audio_info(Some(-6.0));
    fake.message(&[0xB0, 47, 127]);
    let command = fake.last_command();
    assert!((command.db.unwrap_or_default() + 7.0).abs() < 1e-6, "{command:?}");
    fake.audio_info(Some(12.0));
    fake.message(&[0xB0, 47, 1]);
    assert!((fake.last_command().db.unwrap_or_default() - 12.0).abs() < 1e-6, "{:?}", fake.last_command());
    // Silence climbs one step to -59 dB.
    fake.audio_info(None);
    fake.message(&[0xB0, 47, 1]);
    assert!((fake.last_command().db.unwrap_or_default() + 59.0).abs() < 1e-6, "{:?}", fake.last_command());
}

/// The cue steps read the output now too: repeated delayed feedback and an edit back to the
/// starting level cannot make the next click skip a step.
#[test]
fn relative_cue_steps_follow_the_output_not_an_echo() {
    let fake = Fake::new(include_str!("../../../packs/apc40-mkii/script.lua"));
    fake.ports();
    fake.audio_info(Some(0.0));
    fake.message(&[0xB0, 47, 1]);
    fake.message(&[0xB0, 47, 1]);
    fake.message(&[0xB0, 47, 127]);
    fake.report_audio_info(Some(1.0));
    fake.report_audio_info(Some(2.0));
    fake.message(&[0xB0, 47, 1]);
    assert!((fake.last_command().db.unwrap_or_default() - 2.0).abs() < 1e-6, "{:?}", fake.last_command());
    fake.audio_info(Some(0.0));
    fake.message(&[0xB0, 47, 1]);
    assert!((fake.last_command().db.unwrap_or_default() - 1.0).abs() < 1e-6, "{:?}", fake.last_command());
}

/// The four Bank Select arrows move the 5x8 window over the launcher: scenes up and down,
/// tracks left and right.
#[test]
fn the_bank_select_arrows_move_the_window() {
    let fake = Fake::new(include_str!("../../../packs/apc40-mkii/script.lua"));
    fake.ports();
    fake.launcher_grid_big(&[(10, "A"), (11, "B"), (12, "C"), (13, "D"), (14, "E"), (15, "F")]);
    fake.press(82);
    assert_eq!(fake.last_command().scene, Some(10), "{:?}", fake.last_command());
    fake.press(95);
    fake.press(82);
    assert_eq!(fake.last_command().scene, Some(11), "{:?}", fake.last_command());
    fake.press(94);
    fake.press(82);
    assert_eq!(fake.last_command().scene, Some(10), "{:?}", fake.last_command());
    fake.press(96);
    fake.press(32);
    let command = fake.last_command();
    assert_eq!(command.id, "clip.launch", "{command:?}");
    assert_eq!(command.track, Some(2), "{command:?}");
    fake.press(97);
    fake.press(32);
    assert_eq!(fake.last_command().track, Some(1), "{:?}", fake.last_command());
}

/// Device Lock keeps the device section on its device while the selection moves; without it
/// the device buttons follow the selection.
#[test]
fn the_device_buttons_follow_the_device_lock() {
    let fake = Fake::new(include_str!("../../../packs/apc40-mkii/script.lua"));
    fake.ports();
    fake.selection(4, 1, 0);
    fake.press(62);
    let command = fake.last_command();
    assert_eq!(command.id, "device.setEnabled", "{command:?}");
    assert_eq!(command.track, Some(1), "{command:?}");
    fake.press(63);
    assert!(
        fake.sends.borrow().iter().any(|(_, bytes)| bytes.as_slice() == [0x90, 63, 127].as_slice()),
        "Device Lock lights: {:?}",
        fake.sends.borrow()
    );
    fake.selection(4, 2, 1);
    fake.press(62);
    let command = fake.last_command();
    assert_eq!(command.track, Some(1), "the locked track: {command:?}");
    assert_eq!(command.device.as_deref(), Some("0"), "{command:?}");
    // Unlocked, the same press follows the selection again.
    fake.press(63);
    fake.press(62);
    let command = fake.last_command();
    assert_eq!(command.track, Some(2), "{command:?}");
    assert_eq!(command.device.as_deref(), Some("1"), "{command:?}");
    // Clip / Devices and Detail View ask the window's own actions.
    fake.press(64);
    assert_eq!(fake.last_command().id, "view.devices", "{:?}", fake.commands());
    fake.press(65);
    assert_eq!(fake.last_command().id, "view.detail", "{:?}", fake.commands());
}

/// The device-arrow LEDs follow the selected device even while Device Lock holds the knobs and
/// buttons on another device, because the arrows step the session selection.
#[test]
fn device_arrow_leds_follow_the_selection_while_the_device_is_locked() {
    let fake = Fake::new(include_str!("../../../packs/apc40-mkii/script.lua"));
    fake.ports();
    // Lock a device that stands alone: both arrows are dark for it.
    fake.selection_with_neighbors(4, 1, 0, false, false);
    fake.press(63);
    assert_eq!(fake.last_note(0, 58), Some(0), "the locked device has no previous device");
    assert_eq!(fake.last_note(0, 59), Some(0), "the locked device has no next device");
    let before = fake.sends.borrow().len();
    // The selection moves to the first of two devices on another track.
    fake.selection_with_neighbors(4, 2, 1, false, true);
    assert_eq!(fake.note_since(before, 0, 59), Some(127), "Device Right lights for the selected device's next");
    assert_eq!(fake.last_note(0, 58), Some(0), "Device Left stays dark for the selected device's start");
    let before = fake.sends.borrow().len();
    fake.selection_with_neighbors(4, 2, 1, true, false);
    assert_eq!(fake.note_since(before, 0, 58), Some(127), "Device Left lights for the selected device's previous");
    assert_eq!(fake.note_since(before, 0, 59), Some(0), "Device Right goes dark for the selected device's end");
    // The device buttons still act on the locked device.
    fake.press(62);
    assert_eq!(fake.last_command().track, Some(1), "the locked device took the button: {:?}", fake.last_command());
}

/// A locked device that is removed or replaced reports no device; the lock releases and the
/// section follows the current selection again.
#[test]
fn a_missing_locked_device_releases_the_lock() {
    let fake = Fake::new(include_str!("../../../packs/apc40-mkii/script.lua"));
    fake.ports();
    fake.selection(4, 1, 0);
    fake.press(63);
    fake.selection(4, 2, 1);
    fake.locked_missing();
    assert!(
        fake.sends.borrow().iter().any(|(_, bytes)| bytes.as_slice() == [0x90, 63, 0].as_slice()),
        "the lock goes dark: {:?}",
        fake.sends.borrow()
    );
    fake.press(62);
    let command = fake.last_command();
    assert_eq!(command.track, Some(2), "the selected device is controlled again: {command:?}");
    assert_eq!(command.device.as_deref(), Some("1"), "{command:?}");
}

/// Unlocking a device whose bank was moved leaves the newly selected device on its first bank,
/// or within its own last bank when Shift+Bank holds it.
#[test]
fn unlocking_device_lock_reconciles_the_bank() {
    let fake = Fake::new(include_str!("../../../packs/apc40-mkii/script.lua"));
    fake.ports();
    fake.selection(4, 1, 0);
    fake.press(61);
    fake.press(63);
    fake.selection(4, 2, 1);
    fake.press(63);
    fake.knob(0, 127);
    assert_eq!(fake.last_command().param.as_deref(), Some("dial6"), "{:?}", fake.last_command());
}

/// Shift+Bank keeps the parameter bank across a device change; without it another device starts
/// at its first bank.
#[test]
fn the_bank_lock_holds_the_parameter_bank() {
    let fake = Fake::new(include_str!("../../../packs/apc40-mkii/script.lua"));
    fake.ports();
    fake.selection(4, 1, 0);
    fake.press(61);
    fake.press(98);
    fake.press(103);
    assert!(
        fake.sends.borrow().iter().any(|(_, bytes)| bytes.as_slice() == [0x90, 103, 127].as_slice()),
        "Shift+Bank shows the parameter lock on the Bank LED: {:?}",
        fake.sends.borrow()
    );
    fake.release(98);
    fake.selection(4, 2, 1);
    fake.knob(0, 127);
    assert_eq!(fake.last_command().param.as_deref(), Some("dial9"), "{:?}", fake.last_command());
    // Unlocked, the next device's bank starts at its first dial.
    fake.press(98);
    fake.press(103);
    fake.release(98);
    fake.selection(4, 2, 0);
    fake.knob(0, 127);
    assert_eq!(fake.last_command().param.as_deref(), Some("dial6"), "{:?}", fake.last_command());
}

/// Replacing a locked device at the same path is another device: its bank starts over, or is
/// held within its own last bank, even though the selection's path did not move.
#[test]
fn a_device_replaced_at_the_same_path_reconciles_the_bank() {
    let fake = Fake::new(include_str!("../../../packs/apc40-mkii/script.lua"));
    fake.ports();
    fake.selection_with_id(4, 1, 0, 10, 0.0);
    fake.press(61);
    fake.press(63);
    fake.selection_with_id(4, 1, 0, 11, 0.0);
    fake.locked_device_with_id(0, 11);
    fake.knob(0, 127);
    assert_eq!(fake.last_command().param.as_deref(), Some("dial6"), "{:?}", fake.last_command());

    // With Shift+Bank the old bank is held only while the replacement has one.
    let fake = Fake::new(include_str!("../../../packs/apc40-mkii/script.lua"));
    fake.ports();
    fake.selection_with_id(4, 1, 0, 12, 0.0);
    fake.press(61);
    fake.press(98);
    fake.press(103);
    fake.release(98);
    fake.press(63);
    fake.selection_with_dials(4, 1, 0, 13, 0.0, &["gain"]);
    fake.locked_device_with_id(0, 13);
    fake.knob(0, 127);
    assert_eq!(fake.last_command().param.as_deref(), Some("gain"), "{:?}", fake.last_command());
}

/// Bank makes the Bank Select arrows jump five scenes and eight tracks; Shift does not.
#[test]
fn bank_makes_the_bank_select_arrows_jump() {
    let fake = Fake::new(include_str!("../../../packs/apc40-mkii/script.lua"));
    fake.ports();
    let scenes: Vec<(u64, &str)> = (0..11).map(|i| (10 + i, "Scene")).collect();
    fake.launcher_grid_huge(&scenes);
    fake.press(103);
    fake.press(95);
    fake.press(82);
    assert_eq!(fake.last_command().scene, Some(15), "five scenes down: {:?}", fake.last_command());
    fake.press(94);
    fake.press(82);
    assert_eq!(fake.last_command().scene, Some(10), "five scenes up: {:?}", fake.last_command());
    fake.press(96);
    let command = fake.last_command();
    assert_eq!(command.id, "surface.setWindow", "{command:?}");
    assert_eq!(command.track, Some(8), "eight tracks right: {command:?}");
    // Bank off, the same arrow moves one track.
    fake.press(103);
    fake.press(97);
    fake.press(32);
    assert_eq!(fake.last_command().track, Some(8), "one track left after Bank: {:?}", fake.last_command());
    // Shift+Right moves one track: Shift enters Session Overview, it does not jump.
    fake.press(98);
    fake.press(96);
    let command = fake.last_command();
    assert_eq!(command.id, "surface.setWindow", "{command:?}");
    assert_eq!(command.track, Some(8), "Shift does not jump: {command:?}");
    fake.message(&[0x80, 98, 0]);
}

/// The Bank LED shows the 8/5 jump, or the parameter lock while Shift is held.
#[test]
fn the_bank_led_shows_the_jump_or_the_shift_bank_lock() {
    let fake = Fake::new(include_str!("../../../packs/apc40-mkii/script.lua"));
    fake.ports();
    let before = fake.sends.borrow().len();
    fake.press(103);
    assert_eq!(fake.note_since(before, 0, 103), Some(127), "Bank lights the 8/5 jump");
    let before = fake.sends.borrow().len();
    fake.press(103);
    assert_eq!(fake.note_since(before, 0, 103), Some(0), "Bank goes dark when the jump is off");
    let before = fake.sends.borrow().len();
    fake.press(98);
    fake.press(103);
    assert_eq!(fake.note_since(before, 0, 103), Some(127), "Shift+Bank shows the parameter lock");
    let before = fake.sends.borrow().len();
    fake.release(98);
    assert_eq!(fake.note_since(before, 0, 103), Some(0), "the Bank LED returns to the jump state");
}

/// Shift and a Track Select button set the global launch quantisation, and the track is not
/// selected while Shift is held.
#[test]
fn shift_track_select_sets_the_global_quantization() {
    let fake = Fake::new(include_str!("../../../packs/apc40-mkii/script.lua"));
    fake.ports();
    fake.strips(&[7, 8, 9]);
    fake.press(98);
    fake.message(&[0x92, 51, 127]);
    let command = fake.last_command();
    assert_eq!(command.id, "launcher.setQuantization", "{command:?}");
    assert_eq!(command.value_text.as_deref(), Some("4 bars"), "{command:?}");
    // Every track's button has its own setting.
    fake.press(51);
    assert_eq!(fake.last_command().value_text.as_deref(), Some("none"), "{:?}", fake.last_command());
    fake.message(&[0x97, 51, 127]);
    assert_eq!(fake.last_command().value_text.as_deref(), Some("1/16"), "{:?}", fake.last_command());
    // Released, the same button selects its track again.
    fake.message(&[0x80, 98, 0]);
    fake.message(&[0x92, 51, 127]);
    let command = fake.last_command();
    assert_eq!(command.id, "track.select", "{command:?}");
    assert_eq!(command.track, Some(9), "{command:?}");
}

/// Shift and a device button jump to that bank of the hardware's eight, clamped to the last the
/// device has, and the button's normal action does not run.
#[test]
fn shift_device_buttons_jump_the_banks() {
    let fake = Fake::new(include_str!("../../../packs/apc40-mkii/script.lua"));
    fake.ports();
    fake.selection(4, 1, 0);
    fake.press(98);
    // Device Right is Bank 2 (the stand-in's second bank).
    fake.press(59);
    fake.knob(0, 127);
    assert_eq!(fake.last_command().param.as_deref(), Some("dial9"), "{:?}", fake.last_command());
    // Device Left is Bank 1.
    fake.press(58);
    fake.knob(0, 127);
    assert_eq!(fake.last_command().param.as_deref(), Some("dial6"), "{:?}", fake.last_command());
    // Dev On/Off is Bank 5, clamped here to the last; it does not switch the device.
    fake.press(62);
    assert!(
        !fake.commands().iter().any(|id| id == "device.setEnabled"),
        "Shift+Dev On/Off must not switch the device: {:?}",
        fake.commands()
    );
    // Dev Lock is Bank 6; it does not lock the device.
    fake.press(63);
    assert!(
        !fake.sends.borrow().iter().any(|(_, bytes)| bytes.as_slice() == [0x90, 63, 127].as_slice()),
        "Shift+Dev Lock must not lock: {:?}",
        fake.sends.borrow()
    );
    // Clip/Dev and Detail are Banks 7 and 8; they do not ask the window for their views.
    fake.press(64);
    fake.press(65);
    assert!(
        !fake.commands().iter().any(|id| id == "view.devices" || id == "view.detail"),
        "Shift+view buttons must jump banks: {:?}",
        fake.commands()
    );
}

/// Shift+Play stops a running transport and returns to the start without playing, even when the
/// subscribed running flag is stale or absent.
#[test]
fn shift_play_returns_to_the_start_without_playing() {
    for state in ["running", "stopped", "absent"] {
        let fake = Fake::new(include_str!("../../../packs/apc40-mkii/script.lua"));
        fake.ports();
        match state {
            "running" => fake.launcher_state(&[]),
            "stopped" => fake.launcher_state_stopped(&[]),
            _ => {}
        }
        fake.press(98);
        fake.press(91);
        let commands = fake.commands();
        assert!(commands.iter().any(|id| id == "transport.stop"), "{state}: {commands:?}");
        assert!(commands.iter().any(|id| id == "transport.setPosition"), "{state}: {commands:?}");
        assert_eq!(fake.last_command().id, "transport.setPosition", "{state}: {commands:?}");
        assert!(!commands.iter().any(|id| id == "transport.play"), "Shift+Play does not start: {commands:?}");
    }
}

/// Shift turns the pads into Session Overview: a pad is an 8x5 matrix, colored off, green for
/// playing, amber for the current matrix and red for clips elsewhere, and a press selects it.
#[test]
fn shift_shows_session_overview_and_selects_a_matrix() {
    let fake = Fake::new(include_str!("../../../packs/apc40-mkii/script.lua"));
    fake.ports();
    let scenes: Vec<(u64, &str)> = (0..11).map(|i| (10 + i, "Scene")).collect();
    fake.launcher_grid_huge(&scenes);
    fake.press(98);
    // The current matrix has clips but nothing plays yet: amber.
    assert!(
        fake.sends.borrow().iter().any(|(_, bytes)| bytes.as_slice() == [0x90, 32, 8].as_slice()),
        "the current matrix is amber: {:?}",
        fake.sends.borrow()
    );
    // The next matrix has clips but is not current and plays nothing: red.
    assert!(
        fake.sends.borrow().iter().any(|(_, bytes)| bytes.as_slice() == [0x90, 33, 5].as_slice()),
        "another matrix is red: {:?}",
        fake.sends.borrow()
    );
    // A matrix past the clips is off.
    assert!(
        fake.sends.borrow().iter().any(|(_, bytes)| bytes.as_slice() == [0x90, 7, 0].as_slice()),
        "an empty matrix is off: {:?}",
        fake.sends.borrow()
    );
    // A clip playing inside the current matrix turns its pad green.
    fake.launcher_state(&[(0, 0)]);
    assert!(
        fake.sends.borrow().iter().any(|(_, bytes)| bytes.as_slice() == [0x90, 32, 21].as_slice()),
        "a playing matrix is green: {:?}",
        fake.sends.borrow()
    );
    // Pressing a matrix pad moves the window there, without launching a clip.
    fake.press(33);
    let command = fake.last_command();
    assert_eq!(command.id, "surface.setWindow", "{command:?}");
    assert_eq!(command.track, Some(8), "{command:?}");
    // Letting Shift go restores the clip pads, here the second track's static white.
    fake.message(&[0x80, 98, 0]);
    assert!(
        fake.sends.borrow().iter().any(|(_, bytes)| bytes.as_slice() == [0x90, 33, 3].as_slice()),
        "the clip pad is back: {:?}",
        fake.sends.borrow()
    );
}

/// The Launcher box follows the surface's window: the script reports where it starts, and the
/// Bank Select arrows move it.
#[test]
fn the_launcher_window_is_reported_to_the_window() {
    let fake = Fake::new(include_str!("../../../packs/apc40-mkii/script.lua"));
    fake.ports();
    fake.launcher_grid_big(&[(10, "A"), (11, "B"), (12, "C"), (13, "D"), (14, "E"), (15, "F")]);
    let command = fake.last_command();
    assert_eq!(command.id, "surface.setWindow", "{command:?}");
    assert_eq!((command.track, command.scene), (Some(0), Some(0)), "{command:?}");
    fake.press(95);
    let command = fake.last_command();
    assert_eq!(command.id, "surface.setWindow", "{command:?}");
    assert_eq!((command.track, command.scene), (Some(0), Some(1)), "{command:?}");
    fake.press(96);
    let command = fake.last_command();
    assert_eq!((command.track, command.scene), (Some(1), Some(1)), "{command:?}");
}

/// Unplugging the controller clears the Launcher outline; plugging it back in reports the
/// window again.
#[test]
fn unplugging_the_controller_clears_the_launcher_window() {
    let fake = Fake::new(include_str!("../../../packs/apc40-mkii/script.lua"));
    fake.ports();
    fake.launcher_grid(&[(10, "Intro")]);
    assert_eq!(fake.last_command().id, "surface.setWindow");
    fake.unplugged();
    assert_eq!(fake.last_command().id, "surface.clearWindow", "{:?}", fake.commands());
    fake.ports();
    assert_eq!(fake.last_command().id, "surface.setWindow", "{:?}", fake.commands());
}

/// CC 15 sets the crossfader, and a track's note 66 button cycles A, B and off; the strip
/// reading lights it yellow on A and orange on B.
#[test]
fn the_crossfader_and_the_ab_button_drive_their_commands() {
    let fake = Fake::new(include_str!("../../../packs/apc40-mkii/script.lua"));
    fake.ports();
    fake.selection(4, 1, 0);
    fake.strips_assigns(&[(7, "off")]);
    fake.message(&[0xB0, 15, 127]);
    let command = fake.last_command();
    assert_eq!(command.id, "mixer.setCrossfader", "{command:?}");
    assert!((command.value.unwrap_or_default() - 1.0).abs() < 1e-6, "{command:?}");
    assert_eq!(command.gesture.as_deref(), Some("apc40-mkii crossfader"), "{command:?}");
    // The A/B button on the first track's channel (0) turns off into A.
    fake.press(66);
    let command = fake.last_command();
    assert_eq!(command.id, "track.setCrossfadeAssign", "{command:?}");
    assert_eq!(command.assign.as_deref(), Some("a"), "{command:?}");
    // The reading says A: the button burns yellow. Then A turns into B, orange.
    fake.strips_assigns(&[(7, "a")]);
    assert!(
        fake.sends.borrow().iter().any(|(_, bytes)| bytes.as_slice() == [0x90, 66, 1].as_slice()),
        "A lights yellow: {:?}",
        fake.sends.borrow()
    );
    fake.press(66);
    assert_eq!(fake.last_command().assign.as_deref(), Some("b"));
    fake.strips_assigns(&[(7, "b")]);
    assert!(
        fake.sends.borrow().iter().any(|(_, bytes)| bytes.as_slice() == [0x90, 66, 2].as_slice()),
        "B lights orange: {:?}",
        fake.sends.borrow()
    );
    // B turns off, and the LED goes dark; off starts again at A.
    fake.press(66);
    assert_eq!(fake.last_command().assign.as_deref(), Some("off"));
    fake.strips_assigns(&[(7, "off")]);
    assert!(
        fake.sends.borrow().iter().any(|(_, bytes)| bytes.as_slice() == [0x90, 66, 0].as_slice()),
        "off is dark: {:?}",
        fake.sends.borrow()
    );
    fake.press(66);
    assert_eq!(fake.last_command().assign.as_deref(), Some("a"));
}

/// The Application/Configuration mode hands every LED to the host, so a knob's ring follows its
/// parameter without the device's own ring updates fighting it.
#[test]
fn the_program_uses_the_application_configuration_mode() {
    let fake = Fake::new(include_str!("../../../packs/apc40-mkii/script.lua"));
    fake.ports();
    let mode = [0xF0, 0x47, 0x7F, 0x29, 0x60, 0x00, 0x04, 0x41];
    assert!(
        fake.sends.borrow().iter().any(|(_, bytes)| bytes.starts_with(&mode)),
        "the Application/Configuration mode is sent: {:?}",
        fake.sends.borrow()
    );
}

/// A project change that moves another track under the encoders forgets the old track's echo
/// history, as scrolling does: a centered pan still moves the hardware from the knob's old end.
#[test]
fn a_project_driven_window_move_refreshes_the_encoder_rings() {
    let fake = Fake::new(include_str!("../../../packs/apc40-mkii/script.lua"));
    fake.ports();
    fake.strips(&[1, 2, 3, 4, 5, 6, 7, 8, 9]);
    fake.launcher_grid_big(&[(10, "A"), (11, "B"), (12, "C"), (13, "D"), (14, "E"), (15, "F")]);
    fake.press(96);
    // The first encoder reports a centered pan and then its other end; the hardware is now at
    // 0 while the old track's echo history still contains 64.
    fake.message(&[0xB0, 48, 64]);
    fake.message(&[0xB0, 48, 0]);
    fake.sends.borrow_mut().clear();
    // Deleting a track leaves eight, so the window clamps from offset 1 to 0. The first
    // encoder now shows the first track's centered pan.
    fake.strips(&[1, 2, 3, 4, 5, 6, 7, 8]);
    fake.launcher_grid_tracks(&[(10, "A"), (11, "B"), (12, "C"), (13, "D"), (14, "E"), (15, "F")], None, true, 8);
    assert!(
        fake.sends.borrow().iter().any(|(_, bytes)| bytes.as_slice() == [0xB0, 48, 64].as_slice()),
        "the new track's ring is written: {:?}",
        fake.sends.borrow()
    );
}

/// The script registers its own quit reset: every note and controller off on every channel, so
/// the host does not need this device's LED map (surface-programs.md › Quitting).
#[test]
fn the_script_registers_its_quit_reset() {
    let fake = Fake::new(include_str!("../../../packs/apc40-mkii/script.lua"));
    let reset = fake.quit_reset.borrow();
    assert_eq!(reset.len(), 16 * (128 + 128), "every channel's notes and controllers");
    assert!(reset.iter().any(|m| m.as_slice() == [0x90, 50, 0]), "the strip button's LED is reset");
    assert!(reset.iter().any(|m| m.as_slice() == [0xB0, 0, 0]), "the first controller is zeroed");
}

#[test]
fn a_knobs_own_report_is_not_written_back_to_its_ring() {
    let fake = Fake::new(include_str!("../../../packs/apc40-mkii/script.lua"));
    fake.ports();
    fake.selection(4, 1, 0);
    // The gain is the panel's second dial: its knob reports 64, and the session's gain trails
    // with the same position on that knob's ring.
    fake.knob(1, 64);
    let after_knob = fake.sends.borrow().len();
    let gain = -150.0 + (64.0 / 127.0) * 185.0;
    // The turn has to settle before a reading can write; the knob's own position never is.
    for _ in 0..12 {
        fake.selection_with_gain(4, 1, 0, gain);
    }
    assert!(
        !fake.sends.borrow()[after_knob..].iter().any(|(_, bytes)| bytes.as_slice() == [0xB0, 17, 64].as_slice()),
        "the knob's own ring is not yanked: {:?}",
        &fake.sends.borrow()[after_knob..]
    );
    // A value the knob never reported — the window set the gain to its maximum — writes.
    fake.selection_with_gain(4, 1, 0, 35.0);
    assert!(
        fake.sends.borrow()[after_knob..].iter().any(|(_, bytes)| bytes.as_slice() == [0xB0, 17, 127].as_slice()),
        "a change from elsewhere writes the ring: {:?}",
        &fake.sends.borrow()[after_knob..]
    );
}

/// Once a turn has settled, its reports are no longer an echo guard: a later change that lands
/// on one of those positions must still write the ring (#1719 review).
#[test]
fn a_settled_turn_forgets_its_reports() {
    let fake = Fake::new(include_str!("../../../packs/apc40-mkii/script.lua"));
    fake.ports();
    fake.selection(4, 1, 0);
    let gain = |position: f64| -150.0 + (position / 127.0) * 185.0;
    fake.knob(1, 64);
    fake.knob(1, 100);
    for _ in 0..12 {
        fake.selection_with_gain(4, 1, 0, gain(100.0));
    }
    let settled = fake.sends.borrow().len();
    // The window sets the gain to the position the knob reported before its last turn: that is
    // a change, not an echo, and the ring shows it.
    fake.selection_with_gain(4, 1, 0, gain(64.0));
    assert!(
        fake.sends.borrow()[settled..].iter().any(|(_, bytes)| bytes.as_slice() == [0xB0, 17, 64].as_slice()),
        "the settled turn's old report does not swallow a later change: {:?}",
        &fake.sends.borrow()[settled..]
    );
}

/// The pan encoder's ring has the same guard and the same clearing once its turn settles.
#[test]
fn a_settled_pan_turn_forgets_its_reports() {
    let fake = Fake::new(include_str!("../../../packs/apc40-mkii/script.lua"));
    fake.ports();
    fake.strips(&[7]);
    fake.message(&[0xB0, 48, 32]);
    fake.message(&[0xB0, 48, 64]);
    for _ in 0..12 {
        fake.strips_with_pan(&[7], 0.0);
    }
    let settled = fake.sends.borrow().len();
    fake.strips_with_pan(&[7], (32.0 - 64.0) / 63.5);
    assert!(
        fake.sends.borrow()[settled..].iter().any(|(_, bytes)| bytes.as_slice() == [0xB0, 48, 32].as_slice()),
        "the settled pan turn's old report does not swallow a later change: {:?}",
        &fake.sends.borrow()[settled..]
    );
}

#[test]
fn the_knobs_ring_shows_the_parameters_position() {
    let fake = Fake::new(include_str!("../../../packs/apc40-mkii/script.lua"));
    fake.ports();
    fake.selection(4, 1, 0);
    // The first knob's ring: the single-dot style, then the gain's position (0 dB of -150..35,
    // about 109 of 127).
    let sends = fake.sends.borrow();
    let cc = |controller: u8, value: u8| {
        sends.iter().any(|(_, bytes)| bytes.as_slice() == [0xB0, controller, value].as_slice())
    };
    assert!(cc(24, 1), "the first knob's ring style: {:?}", *sends);
    assert!(cc(16, 0), "the first dial's position: {:?}", *sends);
    assert!(cc(17, 103), "the second dial, Gain, at 0 dB: {:?}", *sends);
}

/// Return tracks take the strips after the Launcher columns: their faders, pan, mute and select
/// work, their Stop/Arm buttons and clip pads do nothing, and the window reports the launcher
/// columns it still covers.
#[test]
fn return_tracks_take_the_strips_after_the_launcher_columns() {
    let fake = Fake::new(include_str!("../../../packs/apc40-mkii/script.lua"));
    fake.ports();
    fake.strips(&[10, 11, 20, 21]);
    fake.launcher_grid_ids(&[10, 11]);
    let command = fake.last_command();
    assert_eq!(command.id, "surface.setWindow", "{command:?}");
    assert_eq!(command.tracks_count, Some(2), "two launcher columns are covered: {command:?}");
    // The third strip is the first return.
    fake.message(&[0xB2, 7, 127]);
    let command = fake.last_command();
    assert_eq!(command.id, "track.setVolume", "{command:?}");
    assert_eq!(command.tracks, [20], "{command:?}");
    assert_eq!(command.db, Some(6.0), "{command:?}");
    fake.message(&[0xB0, 50, 127]);
    let command = fake.last_command();
    assert_eq!(command.id, "track.setPan", "{command:?}");
    assert_eq!(command.tracks, [20], "{command:?}");
    fake.message(&[0x92, 50, 127]);
    let command = fake.last_command();
    assert_eq!(command.id, "track.setMute", "{command:?}");
    assert_eq!(command.tracks, [20], "{command:?}");
    fake.message(&[0x92, 51, 127]);
    let command = fake.last_command();
    assert_eq!(command.id, "track.select", "{command:?}");
    assert_eq!(command.track, Some(20), "{command:?}");
    // A return has no clip Stop and cannot be armed.
    let before = fake.commands().len();
    fake.message(&[0x92, 52, 127]);
    fake.message(&[0x92, 48, 127]);
    assert_eq!(fake.commands().len(), before, "a return has no Stop or Arm: {:?}", fake.commands());
    // Its pads are dark and do nothing; a launcher column's pad still launches.
    fake.message(&[0x90, 34, 127]);
    assert_eq!(fake.commands().len(), before, "a return pad does nothing: {:?}", fake.commands());
    fake.message(&[0x90, 32, 127]);
    let command = fake.last_command();
    assert_eq!(command.id, "clip.launch", "{command:?}");
    assert_eq!(command.track, Some(10), "{command:?}");
}

/// A presentation folder has no mixer channel and takes no surface strip: the returns still
/// follow the Launcher columns, not the folder.
#[test]
fn presentation_folders_take_no_strip() {
    let fake = Fake::new(include_str!("../../../packs/apc40-mkii/script.lua"));
    fake.ports();
    fake.strips_with_folder(&[50, 10, 11, 20, 21], 50);
    fake.launcher_grid_ids(&[10, 11]);
    let command = fake.last_command();
    assert_eq!(command.id, "surface.setWindow", "{command:?}");
    assert_eq!(command.tracks_count, Some(2), "only the launcher columns are outlined: {command:?}");
    // The third strip is the first return, not the folder that comes before the columns in the
    // project's track list.
    fake.message(&[0x92, 51, 127]);
    let command = fake.last_command();
    assert_eq!(command.id, "track.select", "{command:?}");
    assert_eq!(command.track, Some(20), "{command:?}");
}

/// Moving a track reorders the Launcher columns: the strips' controls and LEDs follow the new
/// order, and the returns stay after them.
#[test]
fn moving_a_track_updates_which_strip_controls_it() {
    let fake = Fake::new(include_str!("../../../packs/apc40-mkii/script.lua"));
    fake.ports();
    fake.strips(&[10, 11, 20]);
    fake.launcher_grid_ids(&[10, 11]);
    fake.message(&[0x90, 51, 127]);
    assert_eq!(fake.last_command().id, "track.select");
    assert_eq!(fake.last_command().track, Some(10));

    // The project now lists track 11 before track 10: the first strip controls track 11.
    fake.launcher_grid_ids(&[11, 10]);
    fake.strips(&[11, 10, 20]);
    fake.message(&[0x90, 51, 127]);
    assert_eq!(fake.last_command().id, "track.select");
    assert_eq!(fake.last_command().track, Some(11));
    fake.message(&[0xB0, 7, 127]);
    let command = fake.last_command();
    assert_eq!(command.id, "track.setVolume");
    assert_eq!(command.tracks, [11]);
    // The third strip is still the return.
    fake.message(&[0x92, 51, 127]);
    assert_eq!(fake.last_command().id, "track.select");
    assert_eq!(fake.last_command().track, Some(20));
}

/// A window that shows only returns has no launcher columns to outline, so the outline clears
/// and comes back when the window returns to the Launcher columns; Session Overview marks no
/// matrix as the current one while the window covers no Launcher column.
#[test]
fn overview_marks_no_matrix_current_on_a_returns_only_window() {
    let fake = Fake::new(include_str!("../../../packs/apc40-mkii/script.lua"));
    fake.ports();
    let ids: Vec<u32> = [10, 20, 21, 22, 23, 24, 25, 26, 27].to_vec();
    fake.strips(&ids);
    fake.launcher_grid_ids_clips(&[10], true);
    fake.press(96);
    assert_eq!(fake.last_command().id, "surface.clearWindow", "{:?}", fake.commands());
    let before = fake.sends.borrow().len();
    fake.press(98);
    let sent = &fake.sends.borrow()[before..];
    assert!(
        sent.iter().any(|(_, bytes)| bytes.as_slice() == [0x90, 32, 5].as_slice()),
        "a matrix with clips is red when the window is elsewhere: {sent:?}"
    );
    assert!(
        !sent.iter().any(|(_, bytes)| bytes.as_slice() == [0x90, 32, 8].as_slice()),
        "the matrix is not amber without a visible Launcher column: {sent:?}"
    );
}

/// A window that shows only returns has no launcher columns to outline, so the outline clears
/// and comes back when the window returns to the Launcher columns.
#[test]
fn a_window_on_returns_clears_the_launcher_outline() {
    let fake = Fake::new(include_str!("../../../packs/apc40-mkii/script.lua"));
    fake.ports();
    let ids: Vec<u32> = (10..20).collect();
    fake.strips(&ids);
    fake.launcher_grid_ids(&[10]);
    fake.press(96);
    assert_eq!(fake.last_command().id, "surface.clearWindow", "{:?}", fake.commands());
    fake.press(97);
    assert_eq!(fake.last_command().id, "surface.setWindow", "{:?}", fake.commands());
}

/// Stop All Clips runs the launcher's own stop command.
#[test]
fn stop_all_clips_stops_every_launched_clip() {
    let fake = Fake::new(include_str!("../../../packs/apc40-mkii/script.lua"));
    fake.ports();
    fake.press(81);
    assert_eq!(fake.last_command().id, "launcher.stopAll", "{:?}", fake.commands());
}

/// A page or operator change can shrink the dial list under one device identity; the open bank
/// then clamps to the last bank instead of leaving all eight knobs dark.
#[test]
fn a_shrinking_dial_list_clamps_the_bank() {
    let fake = Fake::new(include_str!("../../../packs/apc40-mkii/script.lua"));
    fake.ports();
    fake.selection(4, 1, 0);
    // Two banks of the stand-in's ten dials: Bank Right opens the second.
    fake.press(61);
    // The same device now shows one bank, as a page or operator change would.
    fake.selection_with_dials(4, 1, 0, 1_100, 0.0, &["gain"]);
    fake.knob(0, 127);
    let command = fake.last_command();
    assert_eq!(command.id, "device.setParam", "{command:?}");
    assert_eq!(command.param.as_deref(), Some("gain"), "the bank clamped to its first: {command:?}");
}

/// Two sends are two gestures: paging from one return to another must not fold both turns into
/// one undo step.
#[test]
fn each_return_has_its_own_send_gesture() {
    let fake = Fake::new(include_str!("../../../packs/apc40-mkii/script.lua"));
    fake.ports();
    fake.strips_mixer(&[(7, false, &[-6.0, -12.0])]);
    fake.press(88);
    fake.release(88);
    fake.encoder(0, 127);
    fake.press(88);
    fake.release(88);
    fake.encoder(0, 127);
    let sends: Vec<Command> =
        fake.commands.borrow().iter().filter(|command| command.id == "track.setSend").cloned().collect();
    assert_eq!(sends.len(), 2, "{sends:?}");
    assert_eq!(sends[0].return_track, Some(100), "{sends:?}");
    assert_eq!(sends[1].return_track, Some(101), "{sends:?}");
    assert_ne!(sends[0].gesture, sends[1].gesture, "each return is its own undo step: {sends:?}");
}

/// Playing clips blink green, queued clips blink yellow and a take's pad blinks red, using the
/// protocol's RGB type on the note's channel; a static pad keeps the primary channel.
#[test]
fn playing_queued_and_recording_pads_use_their_led_types() {
    let fake = Fake::new(include_str!("../../../packs/apc40-mkii/script.lua"));
    fake.ports();
    fake.strips(&[1, 2]);
    fake.launcher_grid(&[(10, "Intro")]);
    // Track 1's clip plays: its pad blinks green on the 1/24-note blinking channel (channel 11).
    fake.launcher_state(&[(0, 0)]);
    assert!(
        fake.sends.borrow().iter().any(|(_, bytes)| bytes.as_slice() == [0x9B, 32, 22].as_slice()),
        "the playing pad blinks from bright to green: {:?}",
        fake.sends.borrow()
    );
    assert!(
        fake.sends.borrow().iter().any(|(_, bytes)| bytes.as_slice() == [0x90, 32, 21].as_slice()),
        "the playing blink rests on the bright green primary: {:?}",
        fake.sends.borrow()
    );
    // Track 2's clip is queued: its pad blinks yellow.
    fake.launcher_state_queued(&[(0, 0)], &[(1, 0)]);
    assert!(
        fake.sends.borrow().iter().any(|(_, bytes)| bytes.as_slice() == [0x9B, 33, 13].as_slice()),
        "the queued pad blinks yellow: {:?}",
        fake.sends.borrow()
    );
    // A take into the first slot blinks that pad red.
    fake.record_slot_take(1, 0);
    assert!(
        fake.sends.borrow().iter().any(|(_, bytes)| bytes.as_slice() == [0x9B, 32, 5].as_slice()),
        "the recording pad blinks red: {:?}",
        fake.sends.borrow()
    );
}

/// An animated pad sends only the messages its new state needs: the primary colour goes dark
/// before an animation, a pulse or blink never writes off on the channel it leaves (which would
/// leave the pad flashing or dark), and returning to its clip colour writes the primary colour
/// again after an animation.
#[test]
fn animated_pads_leave_no_stale_animation_and_return_to_their_clip_colour() {
    let script = include_str!("../../../packs/apc40-mkii/script.lua");
    let fake = Fake::new(script);
    fake.ports();
    fake.strips(&[1]);
    let pad = |send: &(String, Vec<u8>)| send.1.len() == 3 && send.1[1] == 32 && send.1[0] & 0xF0 == 0x90;
    let before = fake.sends.borrow().len();
    fake.launcher_grid_with_color(&[(10, "Intro")], Some("#ff9939"));
    let sent: Vec<Vec<u8>> = fake.sends.borrow()[before..].iter().filter(|s| pad(s)).map(|s| s.1.clone()).collect();
    assert_eq!(sent.last().map(Vec::as_slice), Some([0x90, 32, 96].as_slice()), "orange solid: {sent:?}");

    // Playing: a bright-green primary goes down first, then the blinking channel takes the dark
    // green as the last message, so the pad stays bright while it blinks.
    let before = fake.sends.borrow().len();
    fake.launcher_state(&[(0, 0)]);
    let sent: Vec<Vec<u8>> = fake.sends.borrow()[before..].iter().filter(|s| pad(s)).map(|s| s.1.clone()).collect();
    assert_eq!(sent, vec![vec![0x90, 32, 21], vec![0x9B, 32, 22]], "playing blinks from bright to green: {sent:?}");

    // Stopped again: the clip colour returns on the primary channel, with no off after it.
    let before = fake.sends.borrow().len();
    fake.launcher_state(&[]);
    let sent: Vec<Vec<u8>> = fake.sends.borrow()[before..].iter().filter(|s| pad(s)).map(|s| s.1.clone()).collect();
    assert_eq!(sent, vec![vec![0x90, 32, 96]], "orange solid again, without a stale animation write: {sent:?}");

    // Queued blinks yellow against off, then playing switches to green blinking without clearing
    // the yellow blink off.
    let before = fake.sends.borrow().len();
    fake.launcher_state_queued(&[], &[(0, 0)]);
    let sent: Vec<Vec<u8>> = fake.sends.borrow()[before..].iter().filter(|s| pad(s)).map(|s| s.1.clone()).collect();
    assert_eq!(sent, vec![vec![0x90, 32, 0], vec![0x9B, 32, 13]], "queued blinks yellow: {sent:?}");
    let before = fake.sends.borrow().len();
    fake.launcher_state(&[(0, 0)]);
    let sent: Vec<Vec<u8>> = fake.sends.borrow()[before..].iter().filter(|s| pad(s)).map(|s| s.1.clone()).collect();
    assert_eq!(
        sent,
        vec![vec![0x90, 32, 21], vec![0x9B, 32, 22]],
        "playing blinks from bright to green without clearing the queued blink: {sent:?}"
    );
}

/// A playing trigger clip's pad press stops its track, as the window's launch control does; a
/// toggle clip sends clip.launch even while playing, and a gate or repeat clip sends
/// clip.release when its pad is let go.
#[test]
fn clip_pad_presses_stop_trigger_clips_and_release_gate_and_repeat_clips() {
    let script = include_str!("../../../packs/apc40-mkii/script.lua");
    let fake = Fake::new(script);
    fake.ports();
    fake.strips(&[1]);
    fake.launcher_grid_with_color(&[(10, "Intro")], Some("#ff9939"));
    fake.launcher_state(&[(0, 0)]);
    fake.press(32);
    let command = fake.last_command();
    assert_eq!(command.id, "track.stop", "a playing trigger pad stops its track: {command:?}");
    assert_eq!(command.track, Some(1), "{command:?}");
    let before = fake.commands.borrow().len();
    fake.release(32);
    assert_eq!(fake.commands.borrow().len(), before, "the trigger release sends nothing: {:?}", fake.commands());

    let fake = Fake::new(script);
    fake.ports();
    fake.strips(&[1]);
    fake.launcher_grid_launch_mode(&[(10, "Intro")], Some("#ff9939"), "toggle");
    fake.launcher_state(&[(0, 0)]);
    let before = fake.commands.borrow().len();
    fake.press(32);
    let command = fake.last_command();
    assert_eq!(command.id, "clip.launch", "a toggle pad relaunches and lets the engine stop it: {command:?}");
    assert!(fake.commands.borrow()[before..].iter().all(|c| c.id != "track.stop"), "{:?}", fake.commands());
    fake.release(32);
    assert_eq!(fake.last_command().id, "clip.launch", "a toggle release sends nothing: {:?}", fake.commands());

    for mode in ["gate", "repeat"] {
        let fake = Fake::new(script);
        fake.ports();
        fake.strips(&[1]);
        fake.launcher_grid_launch_mode(&[(10, "Intro")], Some("#ff9939"), mode);
        fake.press(32);
        let command = fake.last_command();
        assert_eq!(command.id, "clip.launch", "{mode}: {command:?}");
        assert_eq!((command.track, command.scene), (Some(1), Some(0)), "{mode}: {command:?}");
        fake.release(32);
        let command = fake.last_command();
        assert_eq!(command.id, "clip.release", "{mode}: {command:?}");
        assert_eq!(command.track, Some(1), "{mode}: {command:?}");
        assert_eq!(command.scene, Some(10), "{mode}: the release names the scene by its id: {command:?}");
        assert!(command.scene_by_id, "{mode}: the scene reference is an id: {command:?}");
    }
}

/// A held gate or repeat pad still releases its clip after a scene is inserted above it: the
/// release follows the scene's stable id rather than its old row number.
#[test]
fn held_gate_and_repeat_releases_follow_their_scene_after_an_insert() {
    let script = include_str!("../../../packs/apc40-mkii/script.lua");
    for mode in ["gate", "repeat"] {
        let fake = Fake::new(script);
        fake.ports();
        fake.strips(&[1]);
        fake.launcher_grid_launch_mode(&[(10, "Intro")], Some("#ff9939"), mode);
        fake.press(32);
        // A new scene is inserted above the held clip, moving it from row 0 to row 1.
        fake.launcher_grid_launch_mode(&[(12, "Inserted"), (10, "Intro")], Some("#ff9939"), mode);
        fake.release(32);
        let command = fake.last_command();
        assert_eq!(command.id, "clip.release", "{mode}: {command:?}");
        assert_eq!((command.track, command.scene), (Some(1), Some(10)), "{mode}: {command:?}");
        assert!(command.scene_by_id, "{mode}: the moved scene is named by its id: {command:?}");
    }
}

/// A refused `clip.release` is remembered and retried until the engine's command queue accepts
/// it, from a pad release and from a port change.
#[test]
fn refused_clip_releases_are_retried() {
    let script = include_str!("../../../packs/apc40-mkii/script.lua");
    for mode in ["gate", "repeat"] {
        let fake = Fake::new(script);
        fake.ports();
        fake.strips(&[1]);
        fake.launcher_grid_launch_mode(&[(10, "Intro")], Some("#ff9939"), mode);
        fake.press(32);
        fake.refuse_command("clip.release", 1);
        let before = fake.commands.borrow().len();
        fake.release(32);
        assert_eq!(
            fake.commands.borrow()[before..].iter().filter(|c| c.id == "clip.release").count(),
            1,
            "{mode}: the first release was refused: {:?}",
            fake.commands()
        );
        fake.tick();
        let releases: Vec<Command> =
            fake.commands.borrow()[before..].iter().filter(|c| c.id == "clip.release").cloned().collect();
        assert_eq!(releases.len(), 2, "{mode}: the tick retried the refused release: {:?}", fake.commands());
        assert!(releases.iter().all(|c| c.track == Some(1) && c.scene == Some(10) && c.scene_by_id));
    }

    for mode in ["gate", "repeat"] {
        let fake = Fake::new(script);
        fake.ports();
        fake.strips(&[1]);
        fake.launcher_grid_launch_mode(&[(10, "Intro")], Some("#ff9939"), mode);
        fake.press(32);
        fake.refuse_command("clip.release", 1);
        let before = fake.commands.borrow().len();
        fake.unplugged();
        let releases: Vec<Command> =
            fake.commands.borrow()[before..].iter().filter(|c| c.id == "clip.release").cloned().collect();
        assert_eq!(releases.len(), 2, "{mode}: the port change retried the refused release: {:?}", fake.commands());
        assert!(releases.iter().all(|c| c.track == Some(1) && c.scene == Some(10) && c.scene_by_id));
    }
}

/// A port change while a gate or repeat pad is held releases its clip instead of leaving it
/// playing or repeating forever.
#[test]
fn port_changes_release_held_gate_and_repeat_clips() {
    let script = include_str!("../../../packs/apc40-mkii/script.lua");
    for mode in ["gate", "repeat"] {
        let fake = Fake::new(script);
        fake.ports();
        fake.strips(&[1]);
        fake.launcher_grid_launch_mode(&[(10, "Intro")], Some("#ff9939"), mode);
        fake.press(32);
        let before = fake.commands.borrow().len();
        fake.unplugged();
        let released = fake.commands.borrow()[before..].iter().any(|command| {
            command.id == "clip.release" && command.track == Some(1) && command.scene == Some(10) && command.scene_by_id
        });
        assert!(released, "{mode}: a port change releases the held clip: {:?}", fake.commands());
    }
}

/// A stop queued at the next boundary blinks the track's Clip Stop button.
#[test]
fn a_queued_stop_blinks_the_clip_stop_button() {
    let fake = Fake::new(include_str!("../../../packs/apc40-mkii/script.lua"));
    fake.ports();
    fake.strips(&[7]);
    fake.launcher_grid(&[(10, "Intro")]);
    fake.launcher_state_stop(&[(0, 0)], 0);
    assert!(
        fake.sends.borrow().iter().any(|(_, bytes)| bytes.as_slice() == [0x90, 52, 2].as_slice()),
        "the Stop button blinks while the stop is queued: {:?}",
        fake.sends.borrow()
    );
}

/// The track and master faders use the window's volume law: 0 dB at 85 %, 40 dB a travel, and
/// the faster fall below 40 %, not a straight dB line.
#[test]
fn the_faders_follow_the_volume_fader_law() {
    let fake = Fake::new(include_str!("../../../packs/apc40-mkii/script.lua"));
    fake.ports();
    fake.strips(&[7]);
    // 108 of 127 is 85 %: 0 dB.
    fake.message(&[0xB0, 7, 108]);
    let command = fake.last_command();
    assert_eq!(command.id, "track.setVolume", "{command:?}");
    assert_eq!(command.tracks, [7], "{command:?}");
    assert_eq!(command.db, Some(0.0), "{command:?}");
    // Half travel is -13.8 dB on the law, not the -26.8 of a straight -60…+6 line.
    fake.message(&[0xB0, 7, 64]);
    assert_eq!(fake.last_command().db, Some(-13.8), "{:?}", fake.last_command());
    // The bottom is silence, which the command takes as the text "-inf".
    fake.message(&[0xB0, 7, 0]);
    let command = fake.last_command();
    assert_eq!(command.db, None, "{command:?}");
    assert_eq!(command.db_text.as_deref(), Some("-inf"), "{command:?}");
    // The master fader is the same law.
    fake.message(&[0xB0, 14, 108]);
    let command = fake.last_command();
    assert_eq!(command.id, "mixer.setMainVolume", "{command:?}");
    assert_eq!(command.db, Some(0.0), "{command:?}");
    fake.message(&[0xB0, 14, 127]);
    assert_eq!(fake.last_command().db, Some(6.0), "{:?}", fake.last_command());
    fake.message(&[0xB0, 14, 0]);
    let command = fake.last_command();
    assert_eq!(command.db, None, "{command:?}");
    assert_eq!(command.db_text.as_deref(), Some("-inf"), "{command:?}");
}

/// The send knob covers the send's own -70…0 dB range, and its ring uses the same range.
#[test]
fn the_send_knob_uses_the_send_range() {
    let fake = Fake::new(include_str!("../../../packs/apc40-mkii/script.lua"));
    fake.ports();
    fake.strips_mixer_with_pan(&[(7, 0.5, false, &[-35.0])]);
    let before = fake.sends.borrow().len();
    fake.press(88);
    assert_eq!(fake.cc_since(before, 48), Some(64), "a send at -35 dB writes its own half-way ring after Sends opens");
    assert_eq!(fake.last_cc(48), Some(64), "the latest ring write is the send's");
    // One click up is about -69.4 dB, not -59.5.
    fake.encoder(0, 1);
    let command = fake.last_command();
    assert_eq!(command.id, "track.setSend", "{command:?}");
    assert_eq!(command.level, Some(-69.4), "{command:?}");
    fake.encoder(0, 127);
    assert_eq!(fake.last_command().level, Some(0.0), "{:?}", fake.last_command());
}

fn text(value: &Value) -> Option<String> {
    match value {
        Value::String(s) => Some(s.to_string_lossy().to_string()),
        _ => None,
    }
}

fn number(value: &Value) -> Option<f64> {
    match value {
        Value::Integer(n) => Some(*n as f64),
        Value::Number(n) => Some(*n),
        _ => None,
    }
}
