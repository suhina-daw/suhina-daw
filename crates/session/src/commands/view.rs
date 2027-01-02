// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The window actions a command may ask for: the detail area's show/hide, its Clip / Devices
//! switch, a selected clip's editor, the Arrangement's mixer and its zoom. A surface program's buttons
//! reach the window through these; the window runs the action at its next frame.

use super::*;

pub(super) static COMMANDS: &[CommandSpec] = &[
    CommandSpec {
        id: "view.detail",
        label: "Show or hide the detail area, as the window's Detail View button does",
        params: &[],
        kind: CommandKind::on(Target::Project, Effect::Change),
        run: toggle_detail,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "view.devices",
        label: "Switch the detail area between the shown clip and its track's devices, as Clip / Devices does",
        params: &[],
        kind: CommandKind::on(Target::Project, Effect::Change),
        run: toggle_devices,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "view.mixer",
        label: "Show or hide the Arrangement view's mixer, the strips under its timeline",
        params: &[optional("show", ParamType::Bool, "true shows it, false hides it; left out, it changes over")],
        kind: CommandKind::on(Target::Project, Effect::Change),
        run: show_mixer,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "view.state",
        label: "Read the window's detail area: whether it is open and whether it shows the track's devices, for a controller's Detail View and Clip/Device View LEDs; and the Arrangement view's mixer: whether it is on and whether it is drawn",
        params: &[],
        kind: CommandKind::READ,
        run: view_state,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "view.clip",
        label: "Show the selected clip in its editor, in the Launcher or the Arrangement as the clip is placed, opening the detail area",
        params: &[],
        kind: CommandKind::on(Target::Project, Effect::Change),
        run: show_clip,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "view.zoomHorizontalIn",
        label: "Zoom the Arrangement's timeline in around the playhead, as Ctrl and the wheel do",
        params: &[],
        kind: CommandKind::on(Target::Project, Effect::Change),
        run: zoom_horizontal_in,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "view.zoomHorizontalOut",
        label: "Zoom the Arrangement's timeline out around the playhead, as Ctrl and the wheel do",
        params: &[],
        kind: CommandKind::on(Target::Project, Effect::Change),
        run: zoom_horizontal_out,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "view.zoomVerticalIn",
        label: "Make the selected track's lane taller in the Arrangement, as Alt and the wheel do",
        params: &[],
        kind: CommandKind::on(Target::Project, Effect::Change),
        run: zoom_vertical_in,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "view.zoomVerticalOut",
        label: "Make the selected track's lane shorter in the Arrangement, as Alt and the wheel do",
        params: &[],
        kind: CommandKind::on(Target::Project, Effect::Change),
        run: zoom_vertical_out,
        policy: Policy::DEFAULT,
    },
];

/// Most window actions a session holds before a window drains them.
const MAX_VIEW_ACTIONS: usize = 8;

fn queue(session: &mut Session, id: &str, params: Value) -> Result<Value, CommandError> {
    if session.view_actions.len() >= MAX_VIEW_ACTIONS {
        return Err(format!(
            "the window already has {MAX_VIEW_ACTIONS} actions waiting; try again after its next frame"
        )
        .into());
    }
    session.view_actions.push((id.to_string(), params));
    Ok(json!({ "queued": true }))
}

fn toggle_detail(session: &mut Session, _: &Value) -> Result<Value, CommandError> {
    queue(session, "view.detail", json!({}))
}

fn toggle_devices(session: &mut Session, _: &Value) -> Result<Value, CommandError> {
    queue(session, "view.devices", json!({}))
}

fn view_state(session: &mut Session, _: &Value) -> Result<Value, CommandError> {
    let state = session.view_state();
    Ok(json!({
        "detail_open": state.detail_open,
        "detail_devices": state.detail_devices,
        "mixer": state.mixer,
        "mixer_drawn": state.mixer_drawn,
    }))
}

fn show_mixer(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let show = Args::new(params).opt_bool("show")?;
    queue(session, "view.mixer", show.map_or_else(|| json!({}), |show| json!({ "show": show })))
}

fn show_clip(session: &mut Session, _: &Value) -> Result<Value, CommandError> {
    if session.selected_clip().is_none() {
        return Err("no clip is selected; clip.select, or click a clip".into());
    }
    queue(session, "view.clip", json!({}))
}

fn zoom_horizontal_in(session: &mut Session, _: &Value) -> Result<Value, CommandError> {
    queue(session, "view.zoomHorizontalIn", json!({}))
}

fn zoom_horizontal_out(session: &mut Session, _: &Value) -> Result<Value, CommandError> {
    queue(session, "view.zoomHorizontalOut", json!({}))
}

fn zoom_vertical_in(session: &mut Session, _: &Value) -> Result<Value, CommandError> {
    queue(session, "view.zoomVerticalIn", json!({}))
}

fn zoom_vertical_out(session: &mut Session, _: &Value) -> Result<Value, CommandError> {
    queue(session, "view.zoomVerticalOut", json!({}))
}
