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

/// Width of a drum kit's panel in a row: its pads, and right of them, while the pad mixer is
/// open, the mixer's strips and the kit's returns, each a column. The columns share a compact
/// panel's body, so no part of a kit makes the detail area taller than another device does.
pub(super) const DRUM_WIDTH: f32 = 300.0;
const DRUM_MIXER_WIDTH: f32 = 250.0;
const DRUM_RETURNS_WIDTH: f32 = 180.0;
const DRUM_COLUMN_GAP: f32 = 12.0;
/// The gap between pads, the columns the grid lays out, and the rows it shows before it scrolls
/// to the next bank. The rows share the height the bank buttons leave them.
const DRUM_PAD_GAP: f32 = 4.0;
const DRUM_COLUMNS: usize = 4;
const DRUM_VISIBLE_ROWS: usize = 4;
/// The row of bank buttons above the pads.
const DRUM_BANK_ROW: f32 = 14.0;
/// Width of a pad's play button, at the right end of its lower line.
const DRUM_PLAY: f32 = 14.0;
/// Rows of the kit's pad mixer and of its returns.
const DRUM_MIXER_ROW: f32 = 18.0;
/// The most pad strips the mixer shows at once under the pads of a stacked panel; the rest scroll.
const DRUM_MIXER_VISIBLE_PADS: usize = 8;
const DRUM_RETURN_ROW: f32 = 18.0;
const DRUM_SECTION_GAP: f32 = 4.0;
/// Width of the switch in a kit's header that opens its pad mixer.
const MIXER_SWITCH: f32 = 44.0;

/// The active temporary sample replacement, published by the app for the kit panel's bar.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SampleReplacementView {
    pub track: TrackId,
    pub kit: suhina_engine::model::DeviceId,
    pub pad: usize,
    pub token: u64,
    pub path: Option<String>,
}

fn sample_replacement_id() -> Id {
    Id::unique("drum-kit-sample-replacement")
}

pub(crate) fn sample_replacement_view(ctx: &egui::Context) -> Option<SampleReplacementView> {
    ctx.data(|d| d.get_temp::<SampleReplacementView>(sample_replacement_id()))
}

pub(crate) fn set_sample_replacement_view(ctx: &egui::Context, view: Option<SampleReplacementView>) {
    ctx.data_mut(|d| match view {
        Some(view) => {
            d.insert_temp(sample_replacement_id(), view);
        }
        None => {
            d.remove::<SampleReplacementView>(sample_replacement_id());
        }
    });
}

/// The pointer of a sample drag over the main window, published before the detail area draws:
/// the pad under it is outlined as the one a release would fill.
fn sample_drop_pointer_id() -> Id {
    Id::unique("drum-pad-sample-drop")
}

pub(crate) fn set_sample_drop_pointer(ctx: &egui::Context, pointer: Option<Pos2>) {
    ctx.data_mut(|d| match pointer {
        Some(pointer) => {
            d.insert_temp(sample_drop_pointer_id(), pointer);
        }
        None => {
            d.remove::<Pos2>(sample_drop_pointer_id());
        }
    });
}

fn sample_drop_pointer(ctx: &egui::Context) -> Option<Pos2> {
    ctx.data(|d| d.get_temp::<Pos2>(sample_drop_pointer_id()))
}

/// The visible 4 by 4 bank of a drum kit panel for the pad controller mapping and MIDI follow
/// (#1901, #1902): which kit is drawn this pass and the keys/pads of its sixteen visible pads.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PadBankView {
    pub pass: u64,
    pub track: TrackId,
    pub kit: suhina_engine::model::DeviceId,
    pub keys: [u8; 16],
    pub pads: [usize; 16],
}

fn pad_bank_view_id() -> Id {
    Id::unique("drum-kit-pad-bank")
}

/// The drum kit panel's visible bank in this frame, if a kit panel was drawn.
pub(crate) fn pad_bank_view(ctx: &egui::Context) -> Option<PadBankView> {
    ctx.data(|d| d.get_temp::<PadBankView>(pad_bank_view_id()))
}

/// Selects pad `pad` on the kit at `at`; when the pad is not already visible (`keep_scroll`
/// false), reveals the bank that holds it by scrolling to the first row of its 4-row bank. No
/// note is played.
pub(crate) fn reveal_pad_bank(ctx: &egui::Context, track: TrackId, at: &DeviceAt, pad: usize, keep_scroll: bool) {
    ctx.data_mut(|d| {
        d.insert_temp(Id::unique(("group-branch", track.0, at)), pad);
        if !keep_scroll {
            let row = (pad / DRUM_COLUMNS) / DRUM_VISIBLE_ROWS * DRUM_VISIBLE_ROWS;
            d.insert_temp(Id::unique(("drum-scroll", track.0, at)), row);
        }
    });
}

/// Whether a drum kit's pad mixer is open, and whether it lists empty pads too.
fn mixer_open(ui: &Ui, track: TrackId, at: &DeviceAt) -> bool {
    ui.data(|d| d.get_temp::<bool>(Id::unique(("drum-mixer-open", track.0, at))).unwrap_or(false))
}

fn mixer_show_empty(ui: &Ui, track: TrackId, at: &DeviceAt) -> bool {
    ui.data(|d| d.get_temp::<bool>(Id::unique(("drum-mixer-empty", track.0, at))).unwrap_or(false))
}

/// The pads the mixer lists: those with a sound or an edited setting and the selected one, or
/// all of them while it shows empty pads.
fn mixer_pads(ui: &Ui, track: TrackId, device: &DeviceBox, group: &GroupBox) -> Vec<usize> {
    let shown = shown_branch(ui, track, &device.at, group.branches.len());
    let show_empty = mixer_show_empty(ui, track, &device.at);
    let listed =
        |index: usize, pad: &BranchBox| show_empty || (!pad.unused_pad && !pad.devices.is_empty()) || index == shown;
    group.branches.iter().enumerate().filter(|(index, pad)| listed(*index, pad)).map(|(index, _)| index).collect()
}

/// Height of one pad's strip in the mixer: its row, and its sends while the kit has returns.
fn strip_height(group: &GroupBox) -> f32 {
    if group.returns.is_empty() { DRUM_MIXER_ROW } else { DRUM_MIXER_ROW * 2.0 }
}

/// Height of the kit's returns and the row that adds one.
fn returns_height(group: &GroupBox) -> f32 {
    let add = usize::from(group.returns.len() < suhina_engine::model::MAX_RETURNS);
    (group.returns.len() + add) as f32 * DRUM_RETURN_ROW
}

/// Whether a kit's open mixer goes under its pads, as in the stacked chain, whose panels are as
/// tall as what they hold, rather than beside them.
fn mixer_under_pads() -> bool {
    ONE_COLUMN.with(std::cell::Cell::get)
}

/// How wide a group's panel is in a row, inside its border and padding.
pub(super) fn group_width(ui: &Ui, track: TrackId, device: &DeviceBox, group: &GroupBox) -> f32 {
    if !group.drum_kit {
        GROUP_WIDTH
    } else if mixer_open(ui, track, &device.at) {
        DRUM_WIDTH + DRUM_COLUMN_GAP + DRUM_MIXER_WIDTH + DRUM_COLUMN_GAP + DRUM_RETURNS_WIDTH
    } else {
        DRUM_WIDTH
    }
}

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

/// The device at `at` among `devices` or inside their groups' branches.
pub(super) fn find_device<'a>(devices: &'a [DeviceBox], at: &DeviceAt) -> Option<&'a DeviceBox> {
    devices.iter().find_map(|device| {
        if &device.at == at {
            return Some(device);
        }
        device.group.as_ref()?.branches.iter().find_map(|branch| find_device(&branch.devices, at))
    })
}

/// How tall a group's panel is: its header (with Mix and Gain), a row per branch and the row
/// that adds one, inside the border and padding (`insets`, from [`group_element`]) around them.
/// A drum kit is as tall as a compact panel whatever it shows, but for a mixer under its pads in
/// the stacked chain.
pub(super) fn group_height(ui: &Ui, track: TrackId, device: &DeviceBox, group: &GroupBox, insets: [f32; 4]) -> f32 {
    if group.drum_kit {
        let mixer = if mixer_under_pads() && mixer_open(ui, track, &device.at) {
            let strips = mixer_pads(ui, track, device, group).len().min(DRUM_MIXER_VISIBLE_PADS);
            DRUM_SECTION_GAP
                + returns_height(group)
                + DRUM_SECTION_GAP
                + DRUM_MIXER_ROW
                + strips as f32 * strip_height(group)
        } else {
            0.0
        };
        insets[0] + device_row_height() + mixer + insets[2]
    } else {
        let macros = if group.shows_macros() { MACRO_ROW } else { 0.0 };
        insets[0] + ROW + PAD + macros + (group.branches.len() + 1) as f32 * BRANCH_ROW + PAD + insets[2]
    }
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
    let panel = ui.interact(rect, Id::unique(("device-panel", track.0, &device.at)), Sense::click_and_drag());
    let panel_hint = "Right-click for the group's menu; drag onto another track to move it there, Ctrl to copy it";
    if panel.drag_started_by(egui::PointerButton::Primary) && device.at.top() {
        crate::interaction::drop::start_device_carry(ui.ctx(), track, device.index);
    }
    panel.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Device {}", device.name)));
    let clicked = panel.clicked();
    // The device inside a group gets the same menu as one on the track itself, the preset
    // name's field included (`device.savePreset`): a click inside it, such as the name field's,
    // leaves it open.
    egui::Popup::context_menu(&panel).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        menus::device_menu(
            ui,
            track,
            &device.at,
            // A drum kit has its 128 pads; branch.add would only refuse. Ungroup is already
            // disabled for more than one branch.
            (!group.drum_kit).then_some(group.branches.len()),
            device.is_builtin || group.drum_kit,
            false,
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
    // An instrument group has no dry signal, so a drum kit has no Mix to show: the switch that
    // opens its pad mixer is there.
    let mix_row = if group.drum_kit {
        Rect::from_min_max(
            Pos2::new(gain_row.left() - 2.0 - MIXER_SWITCH, gain_row.top()),
            Pos2::new(gain_row.left() - 2.0, gain_row.bottom()),
        )
    } else {
        Rect::from_min_max(
            Pos2::new(gain_row.left() - 2.0 - MIX_BOX, gain_row.top()),
            Pos2::new(gain_row.left() - 2.0, gain_row.bottom()),
        )
    };
    let name_color = if device.enabled { bright } else { off_name };
    let name = Rect::from_min_max(
        Pos2::new(switch.right() + PAD, header.top()),
        Pos2::new((mix_row.left() - PAD).max(switch.right() + PAD), header.bottom()),
    );
    let (name, typing) = match super::preset_header::show(ui, painter, name, track, device, (bright, dim), actions) {
        Some(name) => (name, false),
        None => (name, true),
    };
    let renaming = typing || crate::app::renaming_device(ui.ctx(), track, &device.at);
    if !renaming {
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
    let _ = panel.on_hover_text(panel_tooltip(ui, name, device, renaming, panel_hint, false));
    // A nested group's Mix, Gain and macros a macro around it maps follow that macro: marked,
    // their own drags send nothing, and their right-click unmaps them (`macro_map`).
    let follows = |param: &str| device.macros.mapping(param).is_some();
    if group.drum_kit {
        mixer_switch(ui, painter, mix_row, track, device);
    } else {
        let mix = value_row(
            ui,
            painter,
            mix_row,
            Id::unique(("group-mix", track.0, &device.at)),
            "Mix",
            &format!("{:.0}%", group.mix * 100.0),
            0.005,
        );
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
    // A kit's pads are its panel's first column; in the stacked chain, its only one.
    let width =
        if group.drum_kit && !mixer_under_pads() { DRUM_WIDTH.min(rect.width()) } else { rect.width() } - PAD * 2.0;
    let mut y = header.bottom() + PAD;
    let body_bottom = y + COMPACT_HEIGHT;
    // A sample replacement's bar takes the macros' place while it is open, so the pads under it
    // keep the height their two lines need.
    let replacing =
        sample_replacement_view(ui.ctx()).is_some_and(|r| group.drum_kit && r.track == track && r.kit == device.id);
    if group.shows_macros() && !replacing {
        let row = Rect::from_min_size(Pos2::new(left, y), Vec2::new(width, MACRO_ROW - 2.0));
        macro_row(ui, painter, row, track, device, group, actions);
        y += MACRO_ROW;
    }

    let shown = shown_branch(ui, track, &device.at, group.branches.len());
    if group.drum_kit {
        replacement_bar(ui, painter, track, device, left, width, &mut y, actions);
        drum_pads(
            ui,
            painter,
            Rect::from_min_max(Pos2::new(left, y), Pos2::new(left + width, body_bottom)),
            track,
            device,
            group,
            shown,
            actions,
        );
        if mixer_open(ui, track, &device.at) && mixer_under_pads() {
            let mut y = body_bottom + DRUM_SECTION_GAP;
            kit_returns(ui, painter, track, device, group, left, width, &mut y, actions);
            y += DRUM_SECTION_GAP;
            pad_mixer(ui, painter, track, device, group, left, width, y, DRUM_MIXER_VISIBLE_PADS, actions);
        } else if mixer_open(ui, track, &device.at) {
            let mut top = header.bottom() + PAD;
            let mixer = left + width + PAD + DRUM_COLUMN_GAP;
            let returns = mixer + DRUM_MIXER_WIDTH + DRUM_COLUMN_GAP;
            // A line between the columns: `separator[kind="column"]`.
            let line = crate::kit::element::SEPARATOR.attribute("kind", "column").look().color();
            for x in [mixer, returns] {
                let x = x - DRUM_COLUMN_GAP / 2.0;
                painter.line_segment([Pos2::new(x, top), Pos2::new(x, body_bottom)], theme::hairline(line));
            }
            let strips = ((COMPACT_HEIGHT - DRUM_MIXER_ROW) / strip_height(group)) as usize;
            pad_mixer(ui, painter, track, device, group, mixer, DRUM_MIXER_WIDTH, top, strips, actions);
            let returns_width = (rect.right() - PAD - returns).max(1.0);
            kit_returns(ui, painter, track, device, group, returns, returns_width, &mut top, actions);
        }
    } else {
        for (index, branch) in group.branches.iter().enumerate() {
            let row = Rect::from_min_size(Pos2::new(left, y), Vec2::new(width, BRANCH_ROW - 2.0));
            y += BRANCH_ROW;
            let solo = Rect::from_min_size(
                Pos2::new(row.right() - BRANCH_BUTTON, row.top()),
                Vec2::new(BRANCH_BUTTON, row.height()),
            );
            let mute = solo.translate(Vec2::new(-BRANCH_BUTTON - 2.0, 0.0));
            let pan =
                Rect::from_min_size(Pos2::new(mute.left() - 2.0 - 32.0, row.top()), Vec2::new(32.0, row.height()));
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
                if branch.mute {
                    format!("Unmute branch {}", branch.name)
                } else {
                    format!("Mute branch {}", branch.name)
                },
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

/// The switch in a kit's header that opens and closes its pad mixer and returns.
fn mixer_switch(ui: &Ui, painter: &egui::Painter, rect: Rect, track: TrackId, device: &DeviceBox) {
    let open = mixer_open(ui, track, &device.at);
    let response = widgets::button_area(
        ui,
        rect,
        Id::unique(("drum-mixer-toggle", track.0, &device.at)),
        if open { "Hide pad mixer" } else { "Pad mixer" },
    );
    let lit = widgets::lit_toggle(
        ui,
        &response,
        crate::kit::element::BUTTON.builder(),
        &[crate::kit::element::Checked],
        open,
    );
    let (fill, color) = lit.colors();
    widgets::toggle_surface(painter, rect, &lit.el, &response, fill, lit.toggle.image(lit.lit), 0.0);
    drop(lit);
    widgets::text_in(painter, rect, Align2::CENTER_CENTER, "Mixer", theme::ui_font(theme::TEXT_SMALL), color);
    if response.on_hover_text("The pads' levels, pans and sends, and the kit's returns").clicked() {
        ui.data_mut(|d| d.insert_temp(Id::unique(("drum-mixer-open", track.0, &device.at)), !open));
        ui.ctx().request_repaint();
    }
}

/// Temporary sample replacement controls over the pads, while this kit has one (#1900).
#[allow(clippy::too_many_arguments)]
fn replacement_bar(
    ui: &Ui,
    painter: &egui::Painter,
    track: TrackId,
    device: &DeviceBox,
    left: f32,
    width: f32,
    y: &mut f32,
    actions: &mut Vec<Action>,
) {
    let at = device.at.value();
    if let Some(replacing) = sample_replacement_view(ui.ctx()).filter(|r| r.track == track && r.kit == device.id) {
        let row = Rect::from_min_size(Pos2::new(left, *y), Vec2::new(width, DRUM_MIXER_ROW - 2.0));
        *y += DRUM_MIXER_ROW;
        let cancel = Rect::from_min_size(Pos2::new(row.right() - 52.0, row.top()), Vec2::new(52.0, row.height()));
        let accept =
            Rect::from_min_size(Pos2::new(cancel.left() - 2.0 - 56.0, row.top()), Vec2::new(56.0, row.height()));
        let label = Rect::from_min_max(row.min, Pos2::new(accept.left() - 2.0, row.bottom()));
        let words = if replacing.path.is_some() {
            format!("Replacing Pad {}", replacing.pad + 1)
        } else {
            format!("Replacing sample on Pad {}", replacing.pad + 1)
        };
        widgets::text_in(
            painter,
            label,
            Align2::LEFT_CENTER,
            &words,
            theme::ui_font(theme::TEXT_SMALL),
            super::title_ink(),
        );
        let accept_response = widgets::button_area(
            ui,
            accept,
            Id::unique(("replace-accept", track.0, &device.at)),
            format!("Accept sample replacement on Pad {}", replacing.pad + 1),
        );
        widgets::push_face(ui, painter, accept, &accept_response, ("Accept", widgets::Push::Primary), None);
        if accept_response.clicked() {
            actions.push(Action::new(
                "pad.acceptSampleReplace",
                json!({
                    "track": track.0, "device": at, "pad": replacing.pad, "token": replacing.token,
                }),
            ));
        }
        let cancel_response = widgets::button_area(
            ui,
            cancel,
            Id::unique(("replace-cancel", track.0, &device.at)),
            format!("Cancel sample replacement on Pad {}", replacing.pad + 1),
        );
        widgets::push_face(ui, painter, cancel, &cancel_response, ("Cancel", widgets::Push::Plain), None);
        if cancel_response.clicked() {
            actions.push(Action::new(
                "pad.cancelSampleReplace",
                json!({
                    "track": track.0, "device": at, "pad": replacing.pad, "token": replacing.token,
                }),
            ));
        }
    }
}

/// The kit's shared returns and the button that adds one, a row each from `y` down. Each control
/// here and in the pad mixer runs the same branch, pad send and return commands as the rest of
/// the app, so the grid, mixer and automation read one project state.
#[allow(clippy::too_many_arguments)]
fn kit_returns(
    ui: &Ui,
    painter: &egui::Painter,
    track: TrackId,
    device: &DeviceBox,
    group: &GroupBox,
    left: f32,
    width: f32,
    y: &mut f32,
    actions: &mut Vec<Action>,
) {
    let at = device.at.value();
    // Shared returns: each row names the return and its effects, with its level, mute and remove.
    for (index, ret) in group.returns.iter().enumerate() {
        let row = Rect::from_min_size(Pos2::new(left, *y), Vec2::new(width, DRUM_RETURN_ROW - 2.0));
        *y += DRUM_RETURN_ROW;
        let remove = Rect::from_min_size(Pos2::new(row.right() - 16.0, row.top()), Vec2::new(16.0, row.height()));
        let mute = Rect::from_min_size(Pos2::new(remove.left() - 2.0 - 18.0, row.top()), Vec2::new(18.0, row.height()));
        let volume = Rect::from_min_size(Pos2::new(mute.left() - 2.0 - 48.0, row.top()), Vec2::new(48.0, row.height()));
        let label = Rect::from_min_max(row.min, Pos2::new(volume.left() - 2.0, row.bottom()));
        let effects = if ret.devices.is_empty() { "no effect".to_string() } else { ret.devices.join(" + ") };
        let text = format!("Return {}: {} ({})", index + 1, ret.name, effects);
        widgets::text_in(
            painter,
            label,
            Align2::LEFT_CENTER,
            &text,
            theme::ui_font(theme::TEXT_SMALL),
            super::hint_ink(),
        );
        let mute_response = widgets::button_area(
            ui,
            mute,
            Id::unique(("return-mute", track.0, &device.at, index)),
            if ret.mute { format!("Unmute return {}", ret.name) } else { format!("Mute return {}", ret.name) },
        );
        let lit = widgets::lit_toggle(
            ui,
            &mute_response,
            crate::kit::element::BUTTON.builder(),
            &[crate::kit::element::Checked],
            ret.mute,
        );
        let (fill, color) = lit.colors();
        widgets::toggle_surface(painter, mute, &lit.el, &mute_response, fill, lit.toggle.image(lit.lit), 0.0);
        drop(lit);
        widgets::text_in(painter, mute, Align2::CENTER_CENTER, "M", theme::ui_font(theme::TEXT_SMALL), color);
        if mute_response.clicked() {
            actions.push(Action::new(
                "pad.setReturnMute",
                json!({ "track": track.0, "device": at, "return": index, "mute": !ret.mute }),
            ));
        }
        let remove_response = widgets::button_area(
            ui,
            remove,
            Id::unique(("return-remove", track.0, &device.at, index)),
            format!("Remove return {}", ret.name),
        );
        widgets::text_in(
            painter,
            remove,
            Align2::CENTER_CENTER,
            "×",
            theme::ui_font(theme::TEXT),
            if remove_response.hovered() { super::title_ink() } else { super::hint_ink() },
        );
        if remove_response.clicked() {
            actions.push(Action::new("pad.removeReturn", json!({ "track": track.0, "device": at, "return": index })));
        }
        let volume_id = Id::unique(("return-volume", track.0, &device.at, index));
        let shown_db = ui.data(|d| d.get_temp::<f64>(volume_id)).unwrap_or(ret.volume_db);
        let dragged = value_row(ui, painter, volume, volume_id.with("drag"), "", &db_text(shown_db), 0.1);
        let stored = if ret.volume_db.is_finite() { ret.volume_db } else { -70.0 };
        if let Some(db) = branch_value(ui, volume_id, stored, &dragged, -70.0, 6.0) {
            actions.push(Action::new(
                "pad.setReturnVolume",
                json!({
                    "track": track.0, "device": at, "return": index,
                    "db": commands::exact_db_param(db, -70.0),
                    "gesture": commands::gesture(format_args!("return-volume:{}:{at}:{index}", track.0)),
                }),
            ));
        }
    }
    if group.returns.len() < suhina_engine::model::MAX_RETURNS {
        let add = Rect::from_min_size(Pos2::new(left, *y), Vec2::new(width, DRUM_RETURN_ROW - 2.0));
        *y += DRUM_RETURN_ROW;
        let response = widgets::button_area(
            ui,
            add,
            Id::unique(("return-add", track.0, &device.at)),
            "Add a return to the drum kit",
        );
        widgets::push_face(ui, painter, add, &response, ("+ Return", widgets::Push::Plain), Some("add-return"));
        if response.clicked() {
            actions.push(Action::new("pad.addReturn", json!({ "track": track.0, "device": at })));
        }
    }
}

/// The kit's pad mixer from `y` down: the switch that lists empty pads too, then at most `strips`
/// pads' strips at once, the rest scrolled to.
#[allow(clippy::too_many_arguments)]
fn pad_mixer(
    ui: &mut Ui,
    painter: &egui::Painter,
    track: TrackId,
    device: &DeviceBox,
    group: &GroupBox,
    left: f32,
    width: f32,
    mut y: f32,
    strips: usize,
    actions: &mut Vec<Action>,
) {
    let at = device.at.value();
    let shown = shown_branch(ui, track, &device.at, group.branches.len());
    // The mixer's own filters: hide empty slots (default) and show all 128 addresses.
    let show_empty = mixer_show_empty(ui, track, &device.at);
    let filter = Rect::from_min_size(Pos2::new(left, y), Vec2::new(width, DRUM_MIXER_ROW - 2.0));
    let response = widgets::button_area(
        ui,
        filter,
        Id::unique(("drum-mixer-empty-toggle", track.0, &device.at)),
        if show_empty { "Hide empty pads in the mixer" } else { "Show empty pads in the mixer" },
    );
    widgets::text_in(
        painter,
        filter.shrink2(Vec2::new(4.0, 0.0)),
        Align2::LEFT_CENTER,
        if show_empty { "Hide empty pads" } else { "Show empty pads" },
        theme::ui_font(theme::TEXT_SMALL),
        if response.hovered() { super::title_ink() } else { super::hint_ink() },
    );
    if response.clicked() {
        ui.data_mut(|d| d.insert_temp(Id::unique(("drum-mixer-empty", track.0, &device.at)), !show_empty));
    }
    y += DRUM_MIXER_ROW;
    let listed = mixer_pads(ui, track, device, group);
    let strip_height = strip_height(group);
    let visible = listed.len().min(strips.max(1));
    let viewport = Rect::from_min_size(Pos2::new(left, y), Vec2::new(width, visible as f32 * strip_height));
    // The strips leave the right edge to the scroll bar, as the pads do.
    let width = (width - 6.0).max(1.0);
    let scroll_id = Id::unique(("drum-mixer-scroll", track.0, &device.at));
    let max_start = listed.len().saturating_sub(visible);
    let mut start = ui.data(|d| d.get_temp::<usize>(scroll_id)).unwrap_or(0).min(max_start);
    // A pad selected on the grid, by MIDI follow or by a pad controller brings an open mixer to
    // its strip, with the least scroll that shows it. The grid clears this id when it selects a
    // pad, so clicking the already selected pad follows too. Manual mixer input keeps the
    // viewport where the user put it, and Show empty pads is never turned on for an empty pad.
    let followed_id = Id::unique(("drum-mixer-selected", track.0, &device.at));
    let followed = ui.data(|d| d.get_temp::<usize>(followed_id));
    if followed != Some(shown) {
        let pointer_over_mixer = ui.ctx().pointer_latest_pos().is_some_and(|pointer| viewport.contains(pointer));
        let manual_input = pointer_over_mixer
            && ui.input(|i| i.pointer.any_down() || i.pointer.any_released() || i.smooth_scroll_delta.y != 0.0);
        if !manual_input
            && visible > 0
            && let Some(position) = listed.iter().position(|&index| index == shown)
        {
            if position < start {
                start = position;
            } else if position >= start + visible {
                start = position + 1 - visible;
            }
        }
        ui.data_mut(|d| d.insert_temp(followed_id, shown));
    }
    start = start.min(max_start);
    if visible > 0
        && let Some(pointer) = ui.ctx().pointer_latest_pos()
        && viewport.contains(pointer)
    {
        let delta = ui.input(|i| i.smooth_scroll_delta.y);
        if delta != 0.0 {
            let fraction_id = scroll_id.with("wheel");
            let accumulated = ui.data(|d| d.get_temp::<f32>(fraction_id)).unwrap_or(0.0) + delta;
            let change = (accumulated / strip_height.max(1.0)).trunc() as isize;
            start = (start as isize - change).clamp(0, max_start as isize) as usize;
            ui.data_mut(|d| d.insert_temp(fraction_id, accumulated - change as f32 * strip_height));
            ui.input_mut(|i| i.smooth_scroll_delta = Vec2::ZERO);
            ui.ctx().request_repaint();
        }
    }
    ui.data_mut(|d| d.insert_temp(scroll_id, start));
    for &index in listed.iter().skip(start).take(visible) {
        let Some(branch) = group.branches.get(index) else { continue };
        let row = Rect::from_min_size(Pos2::new(left, y), Vec2::new(width, DRUM_MIXER_ROW - 2.0));
        y += DRUM_MIXER_ROW;
        let solo = Rect::from_min_size(Pos2::new(row.right() - 16.0, row.top()), Vec2::new(16.0, row.height()));
        let mute = Rect::from_min_size(Pos2::new(solo.left() - 2.0 - 16.0, row.top()), Vec2::new(16.0, row.height()));
        let pan = Rect::from_min_size(Pos2::new(mute.left() - 2.0 - 30.0, row.top()), Vec2::new(30.0, row.height()));
        let volume = Rect::from_min_size(Pos2::new(pan.left() - 2.0 - 42.0, row.top()), Vec2::new(42.0, row.height()));
        let name = Rect::from_min_max(row.min, Pos2::new(volume.left() - 2.0, row.bottom()));
        let pick = widgets::button_area(
            ui,
            name,
            Id::unique(("mixer-pad", track.0, &device.at, index)),
            format!("Mix pad {} {}", index + 1, branch.name),
        );
        let mut select_pad = pick.clicked();
        let row_el = crate::kit::element::DEVICE_ROW
            .attribute("kind", "mixer-pad")
            .response(&pick)
            .attr(crate::kit::element::Muted, branch.mute)
            .attr(crate::kit::element::Selected, index == shown)
            .enter();
        let fill = if index == shown {
            row_el.background()
        } else {
            motion::mix(
                crate::detail::detail_fill("window"),
                row_el.look_hovered(true).background(),
                widgets::hover(ui, &pick),
            )
        };
        painter.rect_filled(name, 0.0, fill);
        let color = if branch.mute { row_el.own_color_or(super::hint_ink()) } else { row_el.color() };
        drop(row_el);
        widgets::text_in(
            painter,
            name.shrink2(Vec2::new(3.0, 0.0)),
            Align2::LEFT_CENTER,
            &format!("{} {}", index + 1, branch.name),
            theme::ui_font(theme::TEXT_SMALL),
            color,
        );
        let volume_id = Id::unique(("mixer-volume", track.0, &device.at, index));
        let shown_db = ui.data(|d| d.get_temp::<f64>(volume_id)).unwrap_or(branch.volume_db);
        let dragged = value_row(ui, painter, volume, volume_id.with("drag"), "", &db_text(shown_db), 0.1);
        let stored = if branch.volume_db.is_finite() { branch.volume_db } else { -70.0 };
        if let Some(db) = branch_value(ui, volume_id, stored, &dragged, -70.0, 6.0) {
            select_pad = true;
            actions.push(Action::new(
                "branch.setVolume",
                json!({
                    "track": track.0, "device": at, "branch": index,
                    "db": commands::exact_db_param(db, -70.0),
                    "gesture": commands::gesture(format_args!("mixer-volume:{}:{at}:{index}", track.0)),
                }),
            ));
        }
        let pan_id = Id::unique(("mixer-pan", track.0, &device.at, index));
        let shown_pan = ui.data(|d| d.get_temp::<f64>(pan_id)).unwrap_or(branch.pan);
        let dragged = value_row(ui, painter, pan, pan_id.with("drag"), "", &pan_text(shown_pan), 0.01);
        if let Some(value) = branch_value(ui, pan_id, branch.pan, &dragged, -1.0, 1.0) {
            select_pad = true;
            actions.push(Action::new(
                "branch.setPan",
                json!({
                    "track": track.0, "device": at, "branch": index, "pan": value,
                    "gesture": commands::gesture(format_args!("mixer-pan:{}:{at}:{index}", track.0)),
                }),
            ));
        }
        let mute_response = widgets::button_area(
            ui,
            mute,
            Id::unique(("mixer-mute", track.0, &device.at, index)),
            if branch.mute { format!("Unmute pad {}", index + 1) } else { format!("Mute pad {}", index + 1) },
        );
        let lit = widgets::lit_toggle(
            ui,
            &mute_response,
            crate::kit::element::BUTTON.builder(),
            &[crate::kit::element::Checked],
            branch.mute,
        );
        let (fill, text_color) = lit.colors();
        widgets::toggle_surface(painter, mute, &lit.el, &mute_response, fill, lit.toggle.image(lit.lit), 0.0);
        drop(lit);
        widgets::text_in(painter, mute, Align2::CENTER_CENTER, "M", theme::ui_font(theme::TEXT_SMALL), text_color);
        if mute_response.clicked() {
            select_pad = true;
            actions.push(Action::new(
                "branch.setMute",
                json!({ "track": track.0, "device": at, "branch": index, "mute": !branch.mute }),
            ));
        }
        let solo_response = widgets::button_area(
            ui,
            solo,
            Id::unique(("mixer-solo", track.0, &device.at, index)),
            if branch.solo { format!("End solo on pad {}", index + 1) } else { format!("Solo pad {}", index + 1) },
        );
        let lit = widgets::lit_toggle_words(
            ui,
            &solo_response,
            crate::kit::element::BUTTON.id("solo"),
            &[crate::kit::element::Checked],
            branch.solo,
            "solo",
        );
        let (fill, text_color) = lit.colors();
        widgets::toggle_surface(painter, solo, &lit.el, &solo_response, fill, lit.toggle.image(lit.lit), 0.0);
        drop(lit);
        widgets::text_in(painter, solo, Align2::CENTER_CENTER, "S", theme::ui_font(theme::TEXT_SMALL), text_color);
        if solo_response.clicked() {
            select_pad = true;
            actions.push(Action::new(
                "branch.setSolo",
                json!({ "track": track.0, "device": at, "branch": index, "solo": !branch.solo }),
            ));
        }
        if !group.returns.is_empty() {
            let sends = Rect::from_min_size(Pos2::new(left + 4.0, y), Vec2::new(width - 8.0, DRUM_MIXER_ROW - 2.0));
            y += DRUM_MIXER_ROW;
            let count = group.returns.len().max(1) as f32;
            let cell = (sends.width() - (count - 1.0) * 2.0) / count;
            for r in 0..group.returns.len() {
                let cell_rect = Rect::from_min_size(
                    Pos2::new(sends.left() + r as f32 * (cell + 2.0), sends.top()),
                    Vec2::new(cell, sends.height()),
                );
                let stored = branch.sends.get(r).copied().unwrap_or(0.0);
                let id = Id::unique(("pad-send", track.0, &device.at, index, r));
                let shown_amount = ui.data(|d| d.get_temp::<f64>(id)).unwrap_or(stored);
                let dragged = value_row(
                    ui,
                    painter,
                    cell_rect,
                    id.with("drag"),
                    &format!("S{}", r + 1),
                    &format!("{:.0}%", shown_amount * 100.0),
                    0.01,
                );
                if let Some(amount) = branch_value(ui, id, stored, &dragged, 0.0, 1.0) {
                    select_pad = true;
                    actions.push(Action::new(
                        "pad.setSend",
                        json!({
                            "track": track.0, "device": at, "pad": index, "return": r, "amount": amount,
                            "gesture": commands::gesture(format_args!("pad-send:{}:{at}:{index}:{r}", track.0)),
                        }),
                    ));
                }
            }
        }
        if select_pad {
            ui.data_mut(|d| {
                d.insert_temp(Id::unique(("group-branch", track.0, &device.at)), index);
                let start = (index / DRUM_COLUMNS / DRUM_VISIBLE_ROWS) * DRUM_VISIBLE_ROWS;
                d.insert_temp(Id::unique(("drum-scroll", track.0, &device.at)), start);
            });
            ui.ctx().request_repaint();
        }
    }
    if visible > 0 {
        let mut offset = start as f32 * strip_height;
        let content = listed.len() as f32 * strip_height;
        crate::kit::scroll::vertical_bar(ui, viewport, scroll_id.with("bar"), content, &mut offset);
        let next = (offset / strip_height.max(1.0)).round().clamp(0.0, max_start as f32) as usize;
        if next != start {
            ui.data_mut(|d| d.insert_temp(scroll_id, next));
        }
    }
}

/// A pad drag in progress: the kit, the pad it started on, and the track it lives on.
#[derive(Clone)]
struct PadDrag {
    track: TrackId,
    device: serde_json::Value,
    pad: usize,
}

fn pad_drag_id() -> Id {
    Id::unique("drum-pad-drag")
}

/// A drum kit's four-by-four pad grid: each pad picks the branch whose chain is shown, a sample
/// dropped on it goes to its Sampler, and dragging a pad moves, copies or swaps its chain. A
/// wrong click or drop changes nothing.
#[allow(clippy::too_many_arguments)]
fn drum_pads(
    ui: &mut Ui,
    painter: &egui::Painter,
    area: Rect,
    track: TrackId,
    device: &DeviceBox,
    group: &GroupBox,
    shown: usize,
    actions: &mut Vec<Action>,
) {
    let at = device.at.value();
    let rows = group.branches.len().div_ceil(DRUM_COLUMNS).max(1);
    let columns = group.branches.len().clamp(1, DRUM_COLUMNS);
    let bank_area = Rect::from_min_size(area.min, Vec2::new(area.width(), DRUM_BANK_ROW));
    let grid_area = Rect::from_min_max(Pos2::new(area.left(), area.top() + DRUM_BANK_ROW + DRUM_PAD_GAP), area.max);
    // Leave the right edge for the scroll bar, which is drawn over the list as the browser's is.
    let grid = Rect::from_min_size(grid_area.min, Vec2::new((grid_area.width() - 6.0).max(1.0), grid_area.height()));
    let cell_width = ((grid.width() - DRUM_PAD_GAP * (columns.saturating_sub(1)) as f32) / columns as f32).max(1.0);
    let visible_rows = rows.min(DRUM_VISIBLE_ROWS);
    // The visible rows share the grid's height, so a row of macros or an audition over the pads
    // makes them shorter and never the panel taller.
    let step = (grid.height() + DRUM_PAD_GAP) / DRUM_VISIBLE_ROWS as f32;
    let pad_height = (step - DRUM_PAD_GAP).max(1.0);
    let most = rows.saturating_sub(visible_rows);
    let scroll_id = Id::unique(("drum-scroll", track.0, &device.at));
    let mut first = ui.data(|d| d.get_temp::<usize>(scroll_id)).unwrap_or(0).min(most);
    // Eight bank tabs: the wheel is for fine movement, the tabs jump a whole bank.
    let banks = rows.div_ceil(DRUM_VISIBLE_ROWS).max(1);
    let current_bank = (first / DRUM_VISIBLE_ROWS).min(banks.saturating_sub(1));
    let tab_gap = DRUM_PAD_GAP;
    let tab_width = ((bank_area.width() - tab_gap * banks.saturating_sub(1) as f32) / banks as f32).max(1.0);
    let dim = super::hint_ink();
    let pointer = ui.ctx().pointer_latest_pos();
    // A drag belongs to the kit panel it started on: another visible kit grid must not switch
    // banks or consume its release. A sample dragged over a top-level kit can switch banks by
    // hovering the bank buttons too.
    let mut drag =
        ui.ctx().data(|d| d.get_temp::<PadDrag>(pad_drag_id())).filter(|drag| drag.track == track && drag.device == at);
    let sample_pointer = if device.at.top() { sample_drop_pointer(ui.ctx()) } else { None };
    for bank in 0..banks {
        let tab = Rect::from_min_size(
            Pos2::new(bank_area.left() + bank as f32 * (tab_width + tab_gap), bank_area.top()),
            Vec2::new(tab_width, DRUM_BANK_ROW),
        );
        let label = format!("Show bank {}", bank + 1);
        let response = widgets::button_area(ui, tab, Id::unique(("drum-bank", track.0, &device.at, bank)), &label);
        if response.clicked()
            || (drag.is_some() && response.contains_pointer())
            || sample_pointer.is_some_and(|pointer| tab.contains(pointer))
        {
            let next = (bank * DRUM_VISIBLE_ROWS).min(most);
            if next != first {
                first = next;
                ui.data_mut(|d| d.insert_temp(scroll_id, first));
                ui.ctx().request_repaint();
            }
        }
        let el = crate::kit::element::BUTTON
            .attribute("kind", "bank")
            .response(&response)
            .attr(crate::kit::element::Selected, bank == current_bank)
            .enter();
        let fill = if bank == current_bank { el.background() } else { crate::detail::detail_fill("window") };
        let inner = el.paint_with(painter, tab, crate::kit::element::Native { radius: 2.0, fill }).content;
        let color = if bank == current_bank { el.accent() } else { dim };
        drop(el);
        widgets::text_in(
            painter,
            inner,
            Align2::CENTER_CENTER,
            &format!("{}", bank + 1),
            theme::ui_font(theme::TEXT_SMALL),
            color,
        );
    }
    // The wheel over the kit moves the grid by whole rows, and does not reach the chain's scroll
    // area behind it.
    if let Some(pointer) = ui.ctx().pointer_latest_pos()
        && area.contains(pointer)
    {
        let delta = ui.input(|i| i.smooth_scroll_delta.y);
        if delta != 0.0 {
            // Smooth scrolling sends a few points at a time; keep the part that is not a whole
            // row for the next frame instead of losing it to the rounding.
            let id = Id::unique(("drum-scroll", track.0, &device.at));
            let accumulated = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(0.0) + delta;
            let change = (accumulated / step).trunc() as isize;
            first = (first as isize - change).clamp(0, most as isize) as usize;
            ui.data_mut(|d| d.insert_temp(id, accumulated - change as f32 * step));
            ui.input_mut(|i| i.smooth_scroll_delta = Vec2::ZERO);
            ui.ctx().request_repaint();
        }
    }
    // Publish the visible bank for the pad controller mapping and MIDI follow.
    let start_pad = first * DRUM_COLUMNS;
    let mut keys = [0u8; 16];
    let mut pads = [0usize; 16];
    for slot in 0..16 {
        let index = (start_pad + slot).min(group.branches.len().saturating_sub(1));
        pads[slot] = index;
        keys[slot] = group.branches.get(index).map_or(index.min(127) as u8, |b| b.key_low);
    }
    let pass = ui.ctx().cumulative_pass_nr();
    ui.ctx().data_mut(|d| d.insert_temp(pad_bank_view_id(), PadBankView { pass, track, kit: device.id, keys, pads }));
    let pad_under = |point: Pos2| -> Option<usize> {
        for row in first..(first + visible_rows) {
            for column in 0..columns {
                let cell = Rect::from_min_size(
                    Pos2::new(
                        grid.left() + column as f32 * (cell_width + DRUM_PAD_GAP),
                        grid.top() + (row - first) as f32 * step,
                    ),
                    Vec2::new(cell_width, pad_height),
                );
                if cell.contains(point) && cell.intersect(ui.clip_rect()).contains(point) {
                    return Some(row * DRUM_COLUMNS + column);
                }
            }
        }
        None
    };
    let target_pad = drag.as_ref().and(pointer).and_then(pad_under);
    // A kit inside another group takes samples on its shown Sampler panel, not its pad grid:
    // only a top-level kit registers pad drop targets.
    let sample_pad = sample_pointer.and_then(pad_under);
    let copy = ui.input(|i| i.modifiers.command);
    let layer = ui.input(|i| i.modifiers.alt);
    for row in first..(first + visible_rows) {
        for column in 0..columns {
            let index = row * DRUM_COLUMNS + column;
            let Some(branch) = group.branches.get(index) else { continue };
            let cell = Rect::from_min_size(
                Pos2::new(
                    grid.left() + column as f32 * (cell_width + DRUM_PAD_GAP),
                    grid.top() + (row - first) as f32 * step,
                ),
                Vec2::new(cell_width, pad_height),
            );
            let sound = match branch.devices.iter().find(|device| !device.midi_effect) {
                None if branch.devices.is_empty() => String::new(),
                None => branch.devices.first().map(|device| device.name.clone()).unwrap_or_default(),
                Some(first) if first.theme_id == "sampler" && !first.has_sample => String::new(),
                Some(first) => match &first.group {
                    Some(group) if first.name == "Layers" && !group.drum_kit => match group.branches.len() {
                        1 => "1 layer".to_string(),
                        count => format!("{count} layers"),
                    },
                    _ => first.name.rsplit(" · ").next().unwrap_or_default().to_string(),
                },
            };
            let note = if branch.key_low == branch.key_high {
                crate::interaction::key_name::key_name(branch.key_low)
            } else {
                format!(
                    "{}–{}",
                    crate::interaction::key_name::key_name(branch.key_low),
                    crate::interaction::key_name::key_name(branch.key_high)
                )
            };
            let shown_note = match branch.out_note {
                Some(out) => format!("{note}→{}", crate::interaction::key_name::key_name(out)),
                None => note.clone(),
            };
            let label = if sound.is_empty() {
                format!("Pad {} {}", index + 1, shown_note)
            } else {
                format!("Pad {} {} ({sound})", index + 1, shown_note)
            };
            let response =
                ui.interact(cell, Id::unique(("drum-pad", track.0, &device.at, index)), egui::Sense::click_and_drag());
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), &label));
            let hover = if sound.is_empty() {
                format!("{} · {}", branch.name, shown_note)
            } else {
                format!("{} · {} · {}", branch.name, shown_note, sound)
            };
            let response = response.on_hover_text(hover);
            // The pad's play button sounds it and leaves the selection alone; a pad with nothing
            // to sound shows it dim, and a click there picks the pad as anywhere else on it.
            let sounds = branch
                .devices
                .iter()
                .find(|device| !device.midi_effect)
                .is_some_and(|device| device.theme_id != "sampler" || device.has_sample);
            let play_rect = Rect::from_min_max(
                Pos2::new(cell.right() - DRUM_PLAY - 2.0, cell.center().y),
                Pos2::new(cell.right() - 2.0, cell.bottom() - 1.0),
            );
            let play = sounds.then(|| {
                widgets::button_area(
                    ui,
                    play_rect,
                    Id::unique(("drum-pad-play", track.0, &device.at, index)),
                    format!("Play pad {}", index + 1),
                )
            });
            // Hear the pad, as a slice sounds when its waveform is clicked. Its own velocity
            // range must accept the audition note.
            let audition = || {
                let velocity = 100u8.clamp(branch.velocity_low, branch.velocity_high);
                Action::new(
                    "preview.noteOn",
                    json!({ "track": track.0, "key": branch.key_low, "velocity": velocity, "length": 0.5 }),
                )
            };
            if play.as_ref().is_some_and(egui::Response::clicked) {
                actions.push(audition());
            }
            if response.drag_started_by(egui::PointerButton::Primary) {
                ui.ctx().data_mut(|d| {
                    d.insert_temp(pad_drag_id(), PadDrag { track, device: at.clone(), pad: index });
                });
            }
            if response.clicked() {
                ui.data_mut(|d| {
                    d.insert_temp(Id::unique(("group-branch", track.0, &device.at)), index);
                    // Let an open pad mixer scroll to this pad's strip, even when it was selected.
                    d.remove::<usize>(Id::unique(("drum-mixer-selected", track.0, &device.at)));
                });
                actions.push(audition());
            }
            // The pad's menu opens over its play button too.
            let menu = play.as_ref().map_or_else(|| response.clone(), |play| response.union(play.clone()));
            menu.context_menu(|ui| {
                if crate::kit::menu::toggle(ui, "Mute", branch.mute).clicked() {
                    actions.push(Action::new(
                        "branch.setMute",
                        json!({ "track": track.0, "device": at, "branch": index, "mute": !branch.mute }),
                    ));
                    ui.close();
                }
                if crate::kit::menu::toggle(ui, "Solo", branch.solo).clicked() {
                    actions.push(Action::new(
                        "branch.setSolo",
                        json!({ "track": track.0, "device": at, "branch": index, "solo": !branch.solo }),
                    ));
                    ui.close();
                }
                crate::kit::menu::separator(ui);
                crate::kit::menu::submenu(ui, "Choke group", branch.choke != 0, |ui| {
                    for choke in 0..=suhina_engine::model::MAX_CHOKE_GROUP {
                        let label = if choke == 0 { "No pad group".to_string() } else { format!("Group {choke}") };
                        if crate::kit::menu::item(ui, &label, branch.choke == choke).clicked() {
                            actions.push(Action::new(
                                "pad.setChoke",
                                json!({ "track": track.0, "device": at, "pad": index, "choke": choke }),
                            ));
                            ui.close();
                        }
                    }
                });
                crate::kit::menu::separator(ui);
                crate::kit::menu::submenu(ui, "Trigger note", branch.key_low != index as u8 || branch.key_high != index as u8, |ui| {
                    let mut value = f32::from(branch.key_low);
                    let response = crate::kit::menu::slider(ui, "Note", &mut value, 0.0..=127.0, 1.0, |v| {
                        crate::interaction::key_name::key_name(v.round() as u8)
                    });
                    if response.changed() {
                        actions.push(Action::new(
                            "pad.setNote",
                            json!({
                                "track": track.0, "device": at, "pad": index,
                                "key": value.round() as u8,
                                "gesture": commands::gesture(format_args!("pad-note:{}:{at}:{index}", track.0)),
                            }),
                        ));
                    }
                });
                crate::kit::menu::submenu(
                    ui,
                    "Velocity range",
                    branch.velocity_low != 1 || branch.velocity_high != 127,
                    |ui| {
                        let mut low = f32::from(branch.velocity_low);
                        let low_response = crate::kit::menu::slider(
                            ui,
                            "Low",
                            &mut low,
                            1.0..=f32::from(branch.velocity_high),
                            1.0,
                            |v| format!("{}", v.round()),
                        );
                        if low_response.changed() {
                            actions.push(Action::new(
                                "pad.setVelocityRange",
                                json!({
                                    "track": track.0, "device": at, "pad": index,
                                    "low": low.round() as u8, "high": branch.velocity_high,
                                    "gesture": commands::gesture(format_args!("pad-velocity-low:{}:{at}:{index}", track.0)),
                                }),
                            ));
                        }
                        let mut high = f32::from(branch.velocity_high);
                        let high_response = crate::kit::menu::slider(
                            ui,
                            "High",
                            &mut high,
                            f32::from(branch.velocity_low)..=127.0,
                            1.0,
                            |v| format!("{}", v.round()),
                        );
                        if high_response.changed() {
                            actions.push(Action::new(
                                "pad.setVelocityRange",
                                json!({
                                    "track": track.0, "device": at, "pad": index,
                                    "low": branch.velocity_low, "high": high.round() as u8,
                                    "gesture": commands::gesture(format_args!("pad-velocity-high:{}:{at}:{index}", track.0)),
                                }),
                            ));
                        }
                    },
                );
                crate::kit::menu::separator(ui);
                crate::kit::menu::submenu(ui, "Outgoing note", branch.out_note.is_some(), |ui| {
                    if crate::kit::menu::item(ui, "Same as trigger", branch.out_note.is_none()).clicked() {
                        actions.push(Action::new(
                            "pad.setOutNote",
                            json!({ "track": track.0, "device": at, "pad": index }),
                        ));
                        ui.close();
                    }
                    crate::kit::menu::separator(ui);
                    let mut value = f32::from(branch.out_note.unwrap_or(branch.key_low));
                    let response = crate::kit::menu::slider(ui, "Note", &mut value, 0.0..=127.0, 1.0, |v| {
                        crate::interaction::key_name::key_name(v.round() as u8)
                    });
                    if response.changed() {
                        actions.push(Action::new(
                            "pad.setOutNote",
                            json!({
                                "track": track.0, "device": at, "pad": index,
                                "note": value.round() as u8,
                                "gesture": commands::gesture(format_args!("out-note:{}:{at}:{index}", track.0)),
                            }),
                        ));
                    }
                });
                crate::kit::menu::separator(ui);
                if crate::kit::menu::item(ui, "Replace sample…", false).clicked() {
                    actions.push(Action::new(
                        "pad.beginSampleReplace",
                        json!({ "track": track.0, "device": at, "pad": index }),
                    ));
                    ui.close();
                }
                if crate::kit::menu::entry(ui, "Clear pad", None, !branch.devices.is_empty()).clicked() {
                    actions.push(Action::new("pad.clear", json!({ "track": track.0, "device": at, "pad": index })));
                    ui.close();
                }
            });
            // A dropped sample fills this pad's Sampler (`app::plan_drop`); a kit inside a group
            // uses the Sampler panel its pad shows.
            if device.at.top() {
                let rect = cell.intersect(ui.clip_rect());
                if rect.is_positive() {
                    ui.ctx().data_mut(|d| {
                        d.get_temp_mut_or_default::<Vec<crate::detail::device_canvas::PadTarget>>(
                            crate::detail::device_canvas::pad_targets_id(),
                        )
                        .push(crate::detail::device_canvas::PadTarget {
                            rect,
                            track,
                            device: device.index,
                            pad: index,
                        })
                    });
                }
            }
            // A pad is a button face, not a list row: the note reads at the right end of its
            // top line, the pad's number at the left, and its sound below with its play button.
            // `[selected]` while its chain shows, `[muted]` while muted. The sheet's border sets
            // it off from the pads around it, and one that can sound is filled as a button is, an
            // empty one as the panel's wells are.
            let el = crate::kit::element::BUTTON
                .attribute("kind", "pad")
                .response(&response)
                .attr(crate::kit::element::Muted, branch.mute)
                .attr(crate::kit::element::Selected, index == shown)
                .enter();
            let fill = if index == shown {
                el.background()
            } else {
                let rest =
                    if sounds { el.look_hovered(false).background() } else { crate::detail::detail_fill("window") };
                motion::mix(rest, el.look_hovered(true).background(), widgets::hover(ui, &response))
            };
            let inner = el.paint_with(painter, cell, crate::kit::element::Native { radius: 3.0, fill }).content;
            let color = if branch.mute { el.own_color_or(dim) } else { el.color() };
            let accent = el.accent();
            drop(el);
            if index == shown {
                painter.rect_stroke(cell, 3.0, theme::hairline(accent), egui::StrokeKind::Inside);
            }
            // The pad a dragged sample would fill stands out from the selected and sounding pad:
            // a wash of `drop-target[kind="area"]` and its 2 px outline. A pad whose instrument is
            // not a Sampler refuses the sample and stays unmarked.
            let sample_accepts = match branch.devices.iter().find(|device| !device.midi_effect) {
                None => true,
                Some(first) => first.theme_id == "sampler",
            };
            if sample_pad == Some(index) && sample_accepts {
                let target = crate::kit::element::DROP_TARGET.attribute("kind", "area").look();
                let ink = target.color();
                painter.rect_filled(cell, 3.0, target.background_or(ink.gamma_multiply(0.16)));
                painter.rect_stroke(cell, 3.0, egui::Stroke::new(2.0, ink), egui::StrokeKind::Inside);
            }
            if let Some(drag) = &drag
                && target_pad == Some(index)
                && index != drag.pad
            {
                let allowed = if layer {
                    group.branches.get(drag.pad).is_some_and(|source| !source.devices.is_empty())
                        && !branch.devices.is_empty()
                } else {
                    !copy || branch.unused_pad || branch.empty_untouched_pad
                };
                painter.rect_stroke(
                    cell,
                    3.0,
                    theme::hairline(if allowed { accent } else { dim }),
                    egui::StrokeKind::Inside,
                );
            }
            let text = inner.shrink2(Vec2::new(3.0, 1.0));
            let top = Rect::from_min_max(text.min, Pos2::new(text.right(), text.center().y));
            let bottom = Rect::from_min_max(Pos2::new(text.left(), text.center().y), text.max);
            widgets::text_in(
                painter,
                top,
                Align2::LEFT_CENTER,
                &format!("{}", index + 1),
                theme::ui_font(theme::TEXT_SMALL),
                dim,
            );
            widgets::text_in(
                painter,
                top,
                Align2::RIGHT_CENTER,
                &note,
                theme::ui_font(theme::TEXT),
                if branch.mute { dim } else { accent },
            );
            let sound_place = Rect::from_min_max(bottom.min, Pos2::new(play_rect.left() - 1.0, bottom.bottom()));
            widgets::text_in(
                painter,
                sound_place,
                Align2::LEFT_CENTER,
                &sound,
                theme::ui_font(theme::TEXT_SMALL),
                color,
            );
            // `button[kind="pad-play"]`: its `color`, and its background under the pointer.
            let ink = play.as_ref().map_or(dim.gamma_multiply(0.5), |play| {
                let el = crate::kit::element::BUTTON.attribute("kind", "pad-play").response(play).enter();
                let hovered = widgets::hover(ui, play);
                let fill = el.hover_fade(hovered, crate::kit::element::Look::background);
                el.paint_with(painter, play_rect, crate::kit::element::Native { radius: 2.0, fill });
                el.hover_fade(hovered, crate::kit::element::Look::color)
            });
            widgets::play_glyph(painter, play_rect.center(), false, ink, 7.0);
        }
    }
    // The drop may have scrolled the source pad out of the grid (a bank tab hovered or the
    // wheel turned), so release comes from the pointer, not the source pad's response.
    let released = if !ui.input(|i| i.pointer.primary_down()) { drag.take() } else { None };
    if let Some(drag) = released {
        ui.ctx().data_mut(|d| d.remove::<PadDrag>(pad_drag_id()));
        if let Some(target) = pointer.and_then(pad_under)
            && target != drag.pad
            && let Some(branch) = group.branches.get(target)
        {
            let untouched = branch.unused_pad || branch.empty_untouched_pad;
            let mut params = json!({ "track": track.0, "device": drag.device, "pad": drag.pad, "to": target });
            let can_layer = group.branches.get(drag.pad).is_some_and(|source| !source.devices.is_empty())
                && !branch.devices.is_empty();
            let id = if layer {
                can_layer.then_some("pad.layer")
            } else if copy {
                untouched.then_some("pad.copy")
            } else if untouched {
                Some("pad.move")
            } else {
                Some("pad.swap")
            };
            if let Some(id) = id {
                if id != "pad.swap" && id != "pad.layer" {
                    params["destinationKey"] = json!(true);
                }
                actions.push(Action::new(id, params));
                ui.data_mut(|d| d.insert_temp(Id::unique(("group-branch", track.0, &device.at)), target));
            }
        }
    }
    // The pads are drawn where they are, so the bar is the one a list of rows gets.
    let mut offset = first as f32 * step;
    let content = rows as f32 * step - DRUM_PAD_GAP;
    crate::kit::scroll::vertical_bar(ui, grid_area, scroll_id.with("bar"), content, &mut offset);
    let first = (offset / step).round().clamp(0.0, most as f32) as usize;
    ui.data_mut(|d| d.insert_temp(scroll_id, first));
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
