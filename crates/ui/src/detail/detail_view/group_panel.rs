// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! A device group's panel: its branches with their volume, pan, mute and solo, its Mix and Gain.

use super::*;

/// Width of a device group's panel in a row, and of its Mix and Gain in the header.
pub(super) const GROUP_WIDTH: f32 = 260.0;

pub(super) const MIX_BOX: f32 = 62.0;

pub(super) const GAIN_BOX: f32 = 66.0;

/// Height of one branch's row in a group's panel, and of its Mix and Gain rows.
pub(super) const BRANCH_ROW: f32 = 20.0;

/// Width of a branch's M and S buttons, and of its volume and pan values.
pub(super) const BRANCH_BUTTON: f32 = 16.0;

pub(super) const BRANCH_VALUE: f32 = 44.0;

/// The branch of the group at `at` whose devices the chain shows, kept per group while the app
/// runs (the first one until another is clicked).
pub(super) fn shown_branch(ui: &Ui, track: TrackId, at: &DeviceAt, branches: usize) -> usize {
    let id = Id::unique(("group-branch", track.0, at));
    ui.data(|d| d.get_temp::<usize>(id)).unwrap_or(0).min(branches.saturating_sub(1))
}

/// The devices of `devices` as the chain shows them, in order: each device, and after a group
/// the devices of its shown branch, nested groups the same way.
pub(super) fn flattened<'a>(ui: &Ui, track: TrackId, devices: &'a [DeviceBox], out: &mut Vec<&'a DeviceBox>) {
    for device in devices {
        out.push(device);
        if let Some(group) = &device.group
            && let Some(branch) = group.branches.get(shown_branch(ui, track, &device.at, group.branches.len()))
        {
            flattened(ui, track, &branch.devices, out);
        }
    }
}

/// How tall a group's panel is: its header (with Mix and Gain), a row per branch and the row
/// that adds one, inside the border and padding (`insets`, from [`group_element`]) around them.
pub(super) fn group_height(group: &GroupBox, insets: [f32; 4]) -> f32 {
    let macros = if group.shows_macros() { MACRO_ROW } else { 0.0 };
    insets[0] + ROW + PAD + macros + (group.branches.len() + 1) as f32 * BRANCH_ROW + PAD + insets[2]
}

/// Height of a group's row of macro knobs, a knob and its name under it.
pub(super) const MACRO_ROW: f32 = 38.0;

/// A group's eight macro knobs in a row (`docs/spec/device-groups.md` › The device panel), each
/// with its name under it: dragged up and down (finer with Shift), back to 0 on a double-click.
/// Every frame of a drag sends `device.setParam` on `macro.N` with one gesture, so a playing
/// group is heard following it and the drag is one undo step. A macro that maps nothing is dim.
fn macro_row(
    ui: &Ui,
    painter: &egui::Painter,
    rect: Rect,
    track: TrackId,
    device: &DeviceBox,
    group: &GroupBox,
    actions: &mut Vec<Action>,
) {
    let at = device.at.value();
    let cell = rect.width() / group.macros.len().max(1) as f32;
    let look = crate::kit::element::DEVICE_CONTROL.attribute("kind", "knob").look();
    let dim = super::hint_ink();
    for (index, macro_) in group.macros.iter().enumerate() {
        let number = index + 1;
        let place = Rect::from_min_size(
            Pos2::new(rect.left() + cell * index as f32, rect.top()),
            Vec2::new(cell, rect.height()),
        );
        let size = (cell - 6.0).min(rect.height() - 14.0).max(8.0);
        let knob = Rect::from_center_size(Pos2::new(place.center().x, rect.top() + size / 2.0), Vec2::splat(size));
        let id = Id::unique(("group-macro", track.0, &device.at, index));
        let draft_id = id.with("draft");
        let shown = ui.data(|d| d.get_temp::<f64>(draft_id)).unwrap_or(macro_.value);
        let percent = format!("{:.0}%", shown * 100.0);
        let response = ui.interact(knob, id, Sense::click_and_drag()).on_hover_text(format!(
            "{} {percent}, mapping {} parameter{}: drag up or down, Shift for finer; double-click resets",
            macro_.name,
            macro_.mappings,
            if macro_.mappings == 1 { "" } else { "s" }
        ));
        response
            .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, format!("{} {percent}", macro_.name)));
        let param = format!("macro.{number}");
        let follows = device.macros.mapping(&param).is_some();
        held_by_macro(painter, &response, track, device, (&param, &macro_.name), actions);
        let mut next = None;
        if follows {
            ui.data_mut(|d| d.remove::<f64>(draft_id));
        } else if response.double_clicked() {
            ui.data_mut(|d| d.remove::<f64>(draft_id));
            next = Some(0.0);
        } else if response.dragged() {
            let fine = if ui.input(|i| i.modifiers.shift) { 0.1 } else { 1.0 };
            let moved = f64::from(response.drag_delta().y) / widgets::PARAMETER_DRAG_PIXELS * fine;
            let value = (shown - moved).clamp(0.0, 1.0);
            if value != shown {
                ui.data_mut(|d| d.insert_temp(draft_id, value));
                next = Some(value);
            }
        }
        if response.drag_stopped() {
            ui.data_mut(|d| d.remove::<f64>(draft_id));
        }
        if let Some(value) = next {
            actions.push(Action::new(
                "device.setParam",
                json!({
                    "track": track.0, "device": at, "param": format!("macro.{number}"), "value": value,
                    "gesture": commands::gesture(format_args!("param:{}:{at}:macro.{number}", track.0)),
                }),
            ));
        }
        let used = macro_.mappings > 0;
        let ring = if used { look.color() } else { dim };
        let radius = size * 9.0 / 22.0;
        painter.circle_filled(knob.center(), radius, look.background());
        painter.circle_stroke(knob.center(), radius, egui::Stroke::new(1.0, ring));
        let angle = (-135.0 + 270.0 * shown as f32).to_radians();
        let tip = knob.center() + Vec2::new(angle.sin(), -angle.cos()) * (radius - 1.0);
        let pointer = if used { look.accent() } else { dim };
        painter.line_segment([knob.center(), tip], egui::Stroke::new(1.5, pointer));
        let name = Rect::from_min_max(
            Pos2::new(place.left() + 1.0, knob.bottom() + 1.0),
            Pos2::new(place.right() - 1.0, place.bottom()),
        );
        widgets::text_in(
            &painter.with_clip_rect(name.intersect(painter.clip_rect())),
            name,
            Align2::CENTER_TOP,
            &macro_.name,
            theme::ui_font(theme::TEXT_TINY),
            if used { look.color() } else { dim },
        );
    }
}

/// For a control of a nested group's own parameter `(id, name)` (its Mix, Gain or a macro): its
/// right-click menu maps it to a macro of the group around it, or unmaps it, and a mapped one is
/// marked (`macro_map`).
fn held_by_macro(
    painter: &egui::Painter,
    response: &egui::Response,
    track: TrackId,
    device: &DeviceBox,
    (id, name): (&str, &str),
    actions: &mut Vec<Action>,
) {
    if device.macros.mapping(id).is_some() {
        crate::detail::macro_map::mark(painter, response.rect, crate::detail::device_canvas::colors().accent);
    }
    crate::detail::macro_map::menu(response, track, &device.macros, &[(id, name)], actions);
}

/// A group's panel to the theme: a `device[kind="group"]`, `[selected]` while selected and
/// `[muted]` while bypassed, as it is painted and as its size is worked out.
pub(super) fn group_element(device: &DeviceBox, selected: bool) -> crate::kit::element::Builder<'static> {
    crate::kit::element::DEVICE
        .attribute("kind", "group")
        .attr(crate::kit::element::Selected, selected)
        .attr(crate::kit::element::Muted, !device.enabled)
}

/// A value dragged sideways in a group's panel: the change a drag this frame makes, in
/// `per_point` units per point, and whether the drag is still on. A double-click asks for the
/// default.
pub(super) struct Dragged {
    pub(super) delta: f64,
    pub(super) dragging: bool,
    pub(super) ended: bool,
    pub(super) reset: bool,
    pub(super) response: egui::Response,
}

pub(super) fn value_row(
    ui: &Ui,
    painter: &egui::Painter,
    rect: Rect,
    id: Id,
    label: &str,
    text: &str,
    per_point: f64,
) -> Dragged {
    let response = ui.interact(rect, id, Sense::click_and_drag()).on_hover_text("Drag sideways; double-click resets");
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, format!("{label} {text}")));
    // A `value[kind="field"]` to the theme: its background, border and `color`; its name
    // `label[kind="hint"]`.
    let el = crate::kit::element::VALUE.attribute("kind", "field").response(&response).enter();
    let fill = el.hover_fade(widgets::hover(ui, &response), crate::kit::element::Look::background);
    let inner = el.paint_with(painter, rect, crate::kit::element::Native { radius: 0.0, fill }).content;
    let inner = inner.shrink2(Vec2::new(PAD / 2.0, 0.0));
    if !label.is_empty() {
        widgets::text_in(
            painter,
            inner,
            Align2::LEFT_CENTER,
            label,
            theme::ui_font(theme::TEXT_SMALL),
            super::hint_ink(),
        );
    }
    let align = if label.is_empty() { Align2::CENTER_CENTER } else { Align2::RIGHT_CENTER };
    let ink = el.color();
    widgets::text_in(painter, inner, align, text, theme::ui_font(theme::TEXT_SMALL), ink);
    drop(el);
    Dragged {
        delta: f64::from(response.drag_delta().x) * per_point,
        dragging: response.dragged() && !response.drag_stopped(),
        ended: response.drag_stopped(),
        reset: response.double_clicked(),
        response,
    }
}

/// The value a drag of a branch's row sends this frame, if it moves: every frame that moves it
/// sends it, so a playing group is heard following the drag (#763 › 4). A reset sends the default
/// (0 dB, or the center). The drag's calls share a gesture, so they make one undo step.
pub(super) fn branch_value(ui: &Ui, id: Id, stored: f64, dragged: &Dragged, min: f64, max: f64) -> Option<f64> {
    let draft = ui.data(|d| d.get_temp::<f64>(id));
    if dragged.reset {
        ui.data_mut(|d| d.remove::<f64>(id));
        return Some(0.0f64.clamp(min, max));
    }
    let last = draft.unwrap_or(stored);
    let next = (last + dragged.delta).clamp(min, max);
    if dragged.dragging {
        // Nothing moved yet (a drag that starts against a limit): no draft, and nothing to send.
        if draft.is_none() && next == stored {
            return None;
        }
        ui.data_mut(|d| d.insert_temp(id, next));
        return (next != last || draft.is_none()).then_some(next);
    }
    if dragged.ended {
        ui.data_mut(|d| d.remove::<f64>(id));
        return (next != last).then_some(next);
    }
    None
}

/// Where a loop's start or end may be dragged: the start from 0 to a quarter beat before the end,
/// the end from a quarter beat after the start. Never crossed (`max` at least `min`), so a loop
/// shorter than that (from a command or an import) does not make `f64::clamp` panic.
pub(super) fn loop_bounds(edit: ClipEdit, start: f64, end: f64) -> (f64, f64) {
    let (min, max) = match edit {
        ClipEdit::LoopStart => (0.0, (end - 0.25).min(120_000.0)),
        // Never past the longest loop, even for a start within a quarter beat of it.
        _ => ((start + 0.25).min(120_000.0), 120_000.0),
    };
    let min = if min.is_finite() { min } else { 0.0 };
    (min, if max.is_finite() { max.max(min) } else { min })
}

pub(super) fn pan_text(pan: f64) -> String {
    let amount = (pan.abs() * 50.0).round();
    if amount < 1.0 {
        "C".into()
    } else if pan < 0.0 {
        format!("{amount}L")
    } else {
        format!("{amount}R")
    }
}

pub(super) fn db_text(db: f64) -> String {
    if db.is_finite() { format!("{db:.1} dB") } else { "-inf dB".into() }
}

/// A device group's panel: its header (switch, name, Mix, Gain, remove), one row per branch
/// (its name, which shows its devices after the panel, its volume and pan, M and S) and a row
/// that adds a branch (`docs/spec/device-groups.md` › The device panel). Returns whether the
/// panel was clicked.
#[allow(clippy::too_many_arguments)]
pub(super) fn group_panel(
    ui: &mut Ui,
    painter: &egui::Painter,
    rect: Rect,
    track: TrackId,
    device: &DeviceBox,
    group: &GroupBox,
    selected: bool,
    actions: &mut Vec<Action>,
) -> bool {
    let at = device.at.value();
    let panel = ui
        .interact(rect, Id::unique(("device-panel", track.0, &device.at)), Sense::click_and_drag())
        .on_hover_text("Right-click for the group's menu; drag onto another track to move it there, Ctrl to copy it");
    if panel.drag_started_by(egui::PointerButton::Primary) && device.at.top() {
        crate::interaction::drop::start_device_carry(ui.ctx(), track, device.index);
    }
    panel.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Device {}", device.name)));
    let clicked = panel.clicked();
    // The device inside a group gets the same menu as one on the track itself, the preset
    // name's field included (`device.savePreset`).
    panel.context_menu(|ui| {
        menus::device_menu(
            ui,
            track,
            &device.at,
            Some(group.branches.len()),
            device.is_builtin,
            false,
            &device.name,
            None,
            actions,
        )
    });
    // A `device` to the theme, `[kind="group"]`, as a device's panel is; `device-header` its header.
    let device_el = group_element(device, selected).enter();
    let fill = crate::detail::detail_fill("panel");
    // What the panel holds goes in its content box, inside its border and padding, as in a
    // device's panel (#1336, #1477).
    let panel_box = rect;
    let rect = device_el.paint_with(painter, rect, crate::kit::element::Native { radius: 0.0, fill }).content;
    let header = Rect::from_min_size(rect.min, Vec2::new(rect.width(), ROW));
    // A double-click on the header folds the device to a strip (#1082); one on a control in it
    // (the switch, a button) or anywhere else in the panel does what it did.
    if panel.double_clicked() && panel.interact_pointer_pos().is_some_and(|p| header.contains(p)) {
        actions.push(Action::new(
            "device.setCollapsed",
            json!({ "track": track.0, "device": device.at.value(), "collapsed": true }),
        ));
    }
    let (bright, dim, off_name, header_fill) = {
        let header_el = crate::kit::element::DEVICE_HEADER.enter();
        header_el.paint_with(
            painter,
            header,
            crate::kit::element::Native { radius: 0.0, fill: header_el.background() },
        );
        let dim = super::hint_ink();
        (header_el.color(), dim, header_el.own_color_or(dim), header_el.background())
    };
    let switch = Rect::from_min_size(
        Pos2::new(header.left() + PAD, header.center().y - ON_SWITCH / 2.0),
        Vec2::splat(ON_SWITCH),
    );
    let label = if device.enabled { format!("Bypass {}", device.name) } else { format!("Enable {}", device.name) };
    let bypass = widgets::button_area(ui, switch, Id::unique(("device-bypass", track.0, &device.at)), &label);
    if bypass.clicked() {
        actions.push(Action::new(
            "device.setEnabled",
            json!({ "track": track.0, "device": at, "enabled": !device.enabled }),
        ));
    }
    super::device_switch(painter, switch, &bypass, device.enabled, (bright, dim));
    let close = Rect::from_center_size(Pos2::new(header.right() - PAD - 6.0, header.center().y), Vec2::splat(12.0));
    let remove = widgets::button_area(
        ui,
        close,
        Id::unique(("device-remove", track.0, &device.at)),
        format!("Remove {}", device.name),
    );
    if remove.clicked() {
        actions.push(Action::new("device.remove", json!({ "track": track.0, "device": at })));
    }
    let cross = if remove.hovered() { bright } else { dim };
    for (from, to) in [(Vec2::new(-3.5, -3.5), Vec2::new(3.5, 3.5)), (Vec2::new(-3.5, 3.5), Vec2::new(3.5, -3.5))] {
        painter.line_segment([close.center() + from, close.center() + to], egui::Stroke::new(1.2, cross));
    }
    // Mix and Gain sit in the header, each dragged sideways; the engine smooths what they send.
    let gain_row = Rect::from_min_max(
        Pos2::new(close.left() - 4.0 - GAIN_BOX, header.top() + 2.0),
        Pos2::new(close.left() - 4.0, header.bottom() - 2.0),
    );
    let mix_row = Rect::from_min_max(
        Pos2::new(gain_row.left() - 2.0 - MIX_BOX, gain_row.top()),
        Pos2::new(gain_row.left() - 2.0, gain_row.bottom()),
    );
    let name_color = if device.enabled { bright } else { off_name };
    let name = Rect::from_min_max(
        Pos2::new(switch.right() + PAD, header.top()),
        Pos2::new((mix_row.left() - PAD).max(switch.right() + PAD), header.bottom()),
    );
    if !crate::app::renaming_device(ui.ctx(), track, &device.at) {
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
    let mix = value_row(
        ui,
        painter,
        mix_row,
        Id::unique(("group-mix", track.0, &device.at)),
        "Mix",
        &format!("{:.0}%", group.mix * 100.0),
        0.005,
    );
    // A nested group's Mix, Gain and macros a macro around it maps follow that macro: marked,
    // their own drags send nothing, and their right-click unmaps them (`macro_map`).
    let follows = |param: &str| device.macros.mapping(param).is_some();
    held_by_macro(painter, &mix.response, track, device, ("mix", "Mix"), actions);
    let mix_value = if follows("mix") {
        None
    } else if mix.reset {
        Some(1.0)
    } else {
        (mix.delta != 0.0 || mix.ended).then(|| (group.mix + mix.delta).clamp(0.0, 1.0))
    };
    if let Some(value) = mix_value {
        actions.push(Action::new(
            "device.setParam",
            json!({ "track": track.0, "device": at, "param": "mix", "value": value, "gesture": commands::gesture(format_args!("param:{}:{at}:mix", track.0)) }),
        ));
    }
    let silent = group.gain_db <= suhina_engine::SILENT_DB;
    let gain = value_row(
        ui,
        painter,
        gain_row,
        Id::unique(("group-gain", track.0, &device.at)),
        "Gain",
        &if silent { "-inf".into() } else { format!("{:.1}", group.gain_db) },
        0.1,
    );
    held_by_macro(painter, &gain.response, track, device, ("gain", "Gain"), actions);
    let gain_value = if follows("gain") {
        None
    } else if gain.reset {
        Some(0.0)
    } else {
        (gain.delta != 0.0 || gain.ended).then(|| (group.gain_db + gain.delta).clamp(suhina_engine::SILENT_DB, 12.0))
    };
    if let Some(value) = gain_value {
        actions.push(Action::new(
            "device.setParam",
            json!({ "track": track.0, "device": at, "param": "gain", "value": value, "gesture": commands::gesture(format_args!("param:{}:{at}:gain", track.0)) }),
        ));
    }
    let left = rect.left() + PAD;
    let width = rect.width() - PAD * 2.0;
    let mut y = header.bottom() + PAD;
    if group.shows_macros() {
        let row = Rect::from_min_size(Pos2::new(left, y), Vec2::new(width, MACRO_ROW - 2.0));
        macro_row(ui, painter, row, track, device, group, actions);
        y += MACRO_ROW;
    }

    let shown = shown_branch(ui, track, &device.at, group.branches.len());
    for (index, branch) in group.branches.iter().enumerate() {
        let row = Rect::from_min_size(Pos2::new(left, y), Vec2::new(width, BRANCH_ROW - 2.0));
        y += BRANCH_ROW;
        let solo = Rect::from_min_size(
            Pos2::new(row.right() - BRANCH_BUTTON, row.top()),
            Vec2::new(BRANCH_BUTTON, row.height()),
        );
        let mute = solo.translate(Vec2::new(-BRANCH_BUTTON - 2.0, 0.0));
        let pan = Rect::from_min_size(Pos2::new(mute.left() - 2.0 - 32.0, row.top()), Vec2::new(32.0, row.height()));
        let volume = Rect::from_min_size(
            Pos2::new(pan.left() - 2.0 - BRANCH_VALUE, row.top()),
            Vec2::new(BRANCH_VALUE, row.height()),
        );
        let name = Rect::from_min_max(row.min, Pos2::new(volume.left() - 2.0, row.bottom()));
        let pick = widgets::button_area(
            ui,
            name,
            Id::unique(("group-branch-name", track.0, &device.at, index)),
            format!("Show branch {}", branch.name),
        );
        if pick.clicked() {
            ui.data_mut(|d| d.insert_temp(Id::unique(("group-branch", track.0, &device.at)), index));
        }
        let lit = index == shown;
        // A branch's row is a `device-row`, as a device in a mixer strip's list: `[selected]` while
        // its devices show, `[muted]` while it is muted. Only a rule for the selected row lights it.
        let row_el = crate::kit::element::DEVICE_ROW
            .attribute("kind", "branch")
            .response(&pick)
            .attr(crate::kit::element::Muted, branch.mute)
            .attr(crate::kit::element::Selected, lit)
            .enter();
        // A row not shown fades from the surface it is on to its `:hover` fill, unless a theme's
        // rule gives it a fill of its own.
        let fill = if lit {
            row_el.background()
        } else {
            row_el.look().themed(crate::kit::element::Paint::Background).unwrap_or_else(|| {
                motion::mix(
                    crate::detail::detail_fill("window"),
                    row_el.look_hovered(true).background(),
                    widgets::hover(ui, &pick),
                )
            })
        };
        painter.rect_filled(name, 0.0, fill);
        let color = if branch.mute { row_el.own_color_or(dim) } else { row_el.color() };
        drop(row_el);
        widgets::text_in(
            painter,
            name.shrink2(Vec2::new(4.0, 0.0)),
            Align2::LEFT_CENTER,
            &branch.name,
            theme::ui_font(theme::TEXT_SMALL),
            color,
        );

        let volume_id = Id::unique(("branch-volume", track.0, &device.at, index));
        let shown_db = ui.data(|d| d.get_temp::<f64>(volume_id)).unwrap_or(branch.volume_db);
        let dragged = value_row(ui, painter, volume, volume_id.with("drag"), "", &db_text(shown_db), 0.1);
        let stored = if branch.volume_db.is_finite() { branch.volume_db } else { -70.0 };
        let set = branch_value(ui, volume_id, stored, &dragged, -70.0, 6.0);
        if let Some(db) = set {
            actions.push(Action::new(
                "branch.setVolume",
                json!({
                    "track": track.0, "device": at, "branch": index,
                    "db": commands::exact_db_param(db, -70.0),
                    "gesture": commands::gesture(format_args!("branch-volume:{}:{at}:{index}", track.0)),
                }),
            ));
        }
        let pan_id = Id::unique(("branch-pan", track.0, &device.at, index));
        let shown_pan = ui.data(|d| d.get_temp::<f64>(pan_id)).unwrap_or(branch.pan);
        let dragged = value_row(ui, painter, pan, pan_id.with("drag"), "", &pan_text(shown_pan), 0.01);
        let set = branch_value(ui, pan_id, branch.pan, &dragged, -1.0, 1.0);
        if let Some(value) = set {
            actions.push(Action::new(
                "branch.setPan",
                json!({
                    "track": track.0, "device": at, "branch": index, "pan": value,
                    "gesture": commands::gesture(format_args!("branch-pan:{}:{at}:{index}", track.0)),
                }),
            ));
        }

        let response = widgets::button_area(
            ui,
            mute,
            Id::unique(("branch-mute", track.0, &device.at, index)),
            if branch.mute { format!("Unmute branch {}", branch.name) } else { format!("Mute branch {}", branch.name) },
        );
        // `button[kind="toggle"]`, `[checked]` while muted: only a rule for the lit state lights it.
        let lit = widgets::lit_toggle(
            ui,
            &response,
            crate::kit::element::BUTTON.builder(),
            &[crate::kit::element::Checked],
            branch.mute,
        );
        let (fill, text) = lit.colors();
        widgets::toggle_surface(painter, mute, &lit.el, &response, fill, lit.toggle.image(lit.lit), 0.0);
        drop(lit);
        widgets::text_in(painter, mute, Align2::CENTER_CENTER, "M", theme::ui_font(theme::TEXT_SMALL), text);
        if response.clicked() {
            actions.push(Action::new(
                "branch.setMute",
                json!({ "track": track.0, "device": at, "branch": index, "mute": !branch.mute }),
            ));
        }
        let response = widgets::button_area(
            ui,
            solo,
            Id::unique(("branch-solo", track.0, &device.at, index)),
            if branch.solo {
                format!("End solo on branch {}", branch.name)
            } else {
                format!("Solo branch {}", branch.name)
            },
        );
        // `button#solo[kind="solo"]`, `[checked]` while soloed, as a track's solo; the lit side is
        // looked up while it fades out too.
        let lit = widgets::lit_toggle_words(
            ui,
            &response,
            crate::kit::element::BUTTON.id("solo"),
            &[crate::kit::element::Checked],
            branch.solo,
            "solo",
        );
        let (fill, text) = lit.colors();
        widgets::toggle_surface(painter, solo, &lit.el, &response, fill, lit.toggle.image(lit.lit), 0.0);
        drop(lit);
        widgets::text_in(painter, solo, Align2::CENTER_CENTER, "S", theme::ui_font(theme::TEXT_SMALL), text);
        if response.clicked() {
            actions.push(Action::new(
                "branch.setSolo",
                json!({ "track": track.0, "device": at, "branch": index, "solo": !branch.solo }),
            ));
        }
    }
    let add = Rect::from_min_size(Pos2::new(left, y), Vec2::new(width, BRANCH_ROW - 2.0));
    let response = widgets::button_area(
        ui,
        add,
        Id::unique(("branch-add", track.0, &device.at)),
        format!("Add a branch to {}", device.name),
    );
    // A push button, as the buttons that add a track: `#control-add-branch`.
    widgets::push_face(ui, painter, add, &response, ("+ Branch", widgets::Push::Plain), Some("add-branch"));
    if response.clicked() {
        actions.push(Action::new("branch.add", json!({ "track": track.0, "device": at })));
    }
    // The selection outline along the panel's edge, round its border box, once the box is
    // closed, so a panel that hides its overflow does not cut it at its padding box.
    if selected {
        device_el.close_box();
        let edge = device_el.accent();
        painter.rect_stroke(panel_box, 1.0, theme::hairline(edge), egui::StrokeKind::Inside);
    }
    clicked
}

/// The line over a device inside a group, so the devices after a group's panel read as its
/// shown branch: one step lower for each group it is in.
pub(super) fn inside_group_mark(painter: &egui::Painter, rect: Rect, at: &DeviceAt) {
    let depth = at.0.len() / 2;
    if depth == 0 {
        return;
    }
    // `separator[kind="group"]`: its `color`.
    let ink = crate::kit::element::SEPARATOR.attribute("kind", "group").look().color();
    for level in 0..depth {
        let y = rect.top() + level as f32 * 3.0 + 1.0;
        painter.line_segment([Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)], egui::Stroke::new(2.0, ink));
    }
}
