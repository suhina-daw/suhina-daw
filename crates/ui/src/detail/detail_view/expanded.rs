// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! A device's expanded panel, opened from its header, and a graph device's node list.

use super::*;

/// The expanded panel's device the detail area is showing this frame, if one is. Both the
/// expanded panel and the compact panel of its device read this snapshot: a click on the header's
/// expand button closes the panel while the detail area draws, and the compact EQ panel must not
/// start drawing its display in the background in the same frame the snapshotted strip draws it
/// in the foreground (one widget id in two layers, #1745).
const SHOWN_THIS_FRAME: &str = "device-expanded-shown-this-frame";

/// The expanded panel being drawn this frame, as recorded by [`note_expanded_shown`].
pub fn expanded_shown(ctx: &egui::Context) -> Option<(TrackId, DeviceAt)> {
    let frame = ctx.cumulative_frame_nr();
    ctx.data(|d| d.get_temp::<(u64, Option<(TrackId, DeviceAt)>)>(Id::unique(SHOWN_THIS_FRAME)))
        .filter(|(at, _)| *at == frame)
        .and_then(|(_, open)| open)
}

/// Records the expanded panel being drawn this frame, as [`expanded_device`] returned it.
pub(crate) fn note_expanded_shown(ctx: &egui::Context, open: Option<(TrackId, DeviceAt)>) {
    let frame = ctx.cumulative_frame_nr();
    ctx.data_mut(|d| d.insert_temp(Id::unique(SHOWN_THIS_FRAME), (frame, open)));
}

/// Where the open expanded panel's device is, kept in the window's memory while the app runs.
pub(super) fn expanded_id() -> Id {
    Id::unique("device-expanded")
}

/// The device whose expanded panel is open, if one is.
pub fn expanded(ctx: &egui::Context) -> Option<(TrackId, DeviceAt)> {
    ctx.data(|d| d.get_temp::<(TrackId, DeviceAt)>(expanded_id()))
}

/// Opens the expanded panel of the device at `at` on `track`, closing any other.
pub(crate) fn open_expanded(ctx: &egui::Context, track: TrackId, at: DeviceAt) {
    if let Some((old_track, old_at)) = expanded(ctx)
        && (old_track != track || old_at != at)
    {
        crate::detail::device_mapping::exit(ctx, old_track, &old_at);
    }
    ctx.data_mut(|d| d.insert_temp(expanded_id(), (track, at)));
}

/// Closes the expanded panel.
pub fn close_expanded(ctx: &egui::Context) {
    ctx.data_mut(|d| d.remove::<(TrackId, DeviceAt)>(expanded_id()));
}

/// The open expanded panel's device in what the detail area shows, with its track. A panel
/// whose device is no longer shown (another track selected, the device removed) closes.
pub fn expanded_device(ctx: &egui::Context, detail: &Detail) -> Option<(TrackId, DeviceBox)> {
    let (track, at) = expanded(ctx)?;
    let chain = match detail {
        Detail::Devices(chain) | Detail::Clip(_, chain) => Some(chain),
        Detail::Nothing | Detail::NoClip => None,
    };
    let found = chain
        .filter(|chain| chain.track == track)
        .and_then(|chain| find_device(&chain.devices, &at))
        .filter(|device| device.graph.as_ref().is_some_and(|g| g.expanded.is_some()));
    if found.is_none() {
        crate::detail::device_mapping::exit(ctx, track, &at);
        close_expanded(ctx);
    }
    found.map(|device| (track, device.clone()))
}

/// The page a device's panel was left on in the project, as the host hands it to the canvas
/// (`device.showPage`); the canvas shows it until a page button picks another this run.
pub(crate) const SAVED_PAGE_ID: &str = "#saved-page";

/// Gives every canvas among `devices`, inside their groups too, what the host hands it:
/// `#expanded` (1 for the device at `open`), the page the project keeps for it from `pages`, and
/// the device's live values from `readouts`. Returns whether any device had live values.
pub fn give_host_values(
    devices: &mut [DeviceBox],
    open: Option<&DeviceAt>,
    pages: &dyn Fn(suhina_engine::model::DeviceId) -> u16,
    readouts: &mut dyn FnMut(&DeviceAt) -> Option<[f32; suhina_device_api::MAX_READOUTS]>,
) -> bool {
    let mut live = false;
    for device in devices {
        if let Some(group) = device.group.as_mut() {
            for branch in &mut group.branches {
                live |= give_host_values(&mut branch.devices, open, pages, readouts);
            }
        }
        let Some(graph) = device.graph.as_mut() else { continue };
        let is_open = open == Some(&device.at);
        graph
            .parameters
            .push(GraphParameter::host_value(suhina_device_sdk::ui::EXPANDED_ID, if is_open { 1.0 } else { 0.0 }));
        let page = pages(device.id);
        if page > 0 {
            graph.parameters.push(GraphParameter::host_value(SAVED_PAGE_ID, f32::from(page)));
        }
        if let Some(values) = readouts(&device.at) {
            graph.parameters.extend(values.iter().enumerate().filter_map(|(i, &v)| GraphParameter::readout(i, v)));
            live = true;
        }
    }
    live
}

/// The least a strip with a display (the EQ's) is tall, in points, while the main area has the
/// room: its header and a display tall enough to read and drag on (#1745).
pub(crate) const STRIP_LEAST: f32 = ROW + PAD + 200.0 + PAD * 2.0;
/// The least any other strip is tall: its header and a sliver of its canvas.
pub(crate) const STRIP_LOWEST: f32 = 80.0;

/// The smallest and largest a floating expanded panel's canvas is scaled to with its window.
const MIN_SCALE: f32 = 0.4;
const MAX_SCALE: f32 = 3.0;
/// The side of the corner a floating window is resized by.
const GRIP: f32 = 14.0;

/// The least the strip of `canvas` is tall while the main area has the room. A display that lays
/// out from its room (the EQ's) keeps [`STRIP_LEAST`]. A drawing that is dragged on (Multiband's
/// crossovers) is stretched with its canvas, so it keeps the height the canvas was drawn at, up to
/// the same least: taller would only distort it. Any other canvas goes down to [`STRIP_LOWEST`].
pub(crate) fn strip_least(canvas: &suhina_device_sdk::ui::DeviceUi) -> f32 {
    if crate::detail::device_canvas::has_display(canvas) {
        STRIP_LEAST
    } else if crate::detail::device_canvas::has_handles(canvas) {
        (ROW + PAD + canvas.size[1] + PAD * 2.0).clamp(STRIP_LOWEST, STRIP_LEAST)
    } else {
        STRIP_LOWEST
    }
}

/// Draws `device`'s expanded panel on top of the views: a window over `room` (the workspace, the
/// browser and the detail area included), first centered on `area` (the main area), with a title
/// row (its name and a close button) that moves it and a corner at its bottom right that resizes
/// it, its canvas scaled as a whole to the window. The views around it stay in use. A canvas
/// marked `strip` opens instead as a strip at the bottom of `area`, over the device row, scaled
/// to the strip's width and as tall as that makes it.
/// Its controls change the same parameters as the compact panel, through `device.setParam`.
/// Where the window keeps whether a popup was open when this frame began ([`note_frame_start`]).
const POPUP_AT_START: &str = "expanded-popup-open-at-frame-start";

/// Notes, before anything is drawn this frame, whether a menu or other popup is open anywhere in
/// the window. A popup drawn before the expanded panel (a band's menu in another device of the
/// chain) closes on this frame's Escape before the panel looks, so the panel asks this instead.
pub(crate) fn note_frame_start(ctx: &egui::Context) {
    let open = egui::Popup::is_any_open(ctx);
    ctx.data_mut(|d| d.insert_temp(Id::unique(POPUP_AT_START), open));
}

/// Whether a popup was open when this frame began, or is open now.
fn popup_open(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(Id::unique(POPUP_AT_START))).unwrap_or(false) || egui::Popup::is_any_open(ctx)
}

/// The close button and Escape close it.
/// Returns whether the panel was pressed in this frame: a press on it picks the device as a press
/// on its panel in the chain does, so the edit keys and the mute key act on it.
pub fn show_expanded(
    ui: &mut Ui,
    area: Rect,
    room: Rect,
    track: TrackId,
    device: &DeviceBox,
    actions: &mut Vec<Action>,
    escape_blocked: bool,
) -> bool {
    crate::detail::macro_map::publish(ui.ctx(), track, &device.at, &device.macros);
    let Some((graph, canvas)) = device.graph.as_ref().and_then(|g| Some((g, g.expanded.as_ref()?))) else {
        return false;
    };
    // The device's own state its body widgets read: no folders' lists here, so a file row
    // would stay empty — no device's expanded canvas places one for now.
    let mapping_active =
        !device.map_candidates.is_empty() && crate::detail::device_mapping::is_active(ui.ctx(), track, &device.at);
    let state = crate::detail::device_widgets::PanelState {
        name: device.name.clone(),
        device: device.id,
        enabled: device.enabled,
        file: device.file.as_deref().unwrap_or(""),
        lists: None,
        mapping: mapping_active.then_some(crate::detail::device_widgets::DeviceMapping {
            candidates: &device.map_candidates,
            mapped: &device.mapped_dials,
            compact: false,
        }),
        modulated: &device.modulated_params,
        lfo_slots: &device.lfo_slots,
        builtin: device.is_builtin.then_some(device.theme_id.as_str()),
        expanded: true,
    };
    let size = Vec2::new(canvas.size[0], canvas.size[1]);
    // A strip across the bottom of the main area: the canvas scaled to its width (half to two and
    // a half times its own size), the strip as tall as the scaled canvas; the views stay above.
    // The strip's height: its canvas's at the strip's width unless the header was dragged; kept
    // per device while the app runs. Never lower than `strip_least` while the area has the room.
    let height_id = Id::unique(("device-expanded-height", track.0, &device.at));
    let fitted = ROW + PAD + size.y * ((area.width() - PAD * 2.0) / size.x).clamp(0.5, 2.5) + PAD * 2.0;
    let lowest = strip_least(canvas);
    let least = lowest.min(area.height());
    let wanted = ui.ctx().data(|d| d.get_temp::<f32>(height_id)).unwrap_or(fitted.max(lowest));
    // Any other canvas floats over the workspace as a window: the canvas at a scale (its own size
    // unless the workspace is smaller, then as large as fits; its corner sets another) with the
    // title row and padding around it. It starts centered on the main area and stays where its
    // title row is dragged to, its place and scale kept per device while the app runs, always
    // inside the workspace.
    let place_id = Id::unique(("device-expanded-place", track.0, &device.at));
    let scale_id = Id::unique(("device-expanded-scale", track.0, &device.at));
    let chrome = Vec2::new(PAD * 2.0, ROW + PAD * 3.0);
    let fits = ((room.size() - chrome) / size.max(Vec2::splat(1.0))).min_elem().max(MIN_SCALE);
    let largest = fits.min(MAX_SCALE);
    let scale = ui.ctx().data(|d| d.get_temp::<f32>(scale_id)).unwrap_or(1.0).clamp(MIN_SCALE, largest);
    let slice = if canvas.strip {
        let height = wanted.clamp(least, area.height().max(least).max(1.0));
        Rect::from_min_max(Pos2::new(area.left(), area.bottom() - height), area.max)
    } else {
        let window = size * scale + chrome;
        let centered = area.center() - window / 2.0 - room.min;
        let offset = ui.ctx().data(|d| d.get_temp::<Vec2>(place_id)).unwrap_or(centered);
        floating_window(room, window, offset)
    };
    let shown =
        crate::kit::floating::area(ui.ctx(), Id::unique("device-expanded-area"), crate::kit::floating::Kind::Own)
            .order(egui::Order::Foreground)
            .fixed_pos(slice.min)
            .show(ui.ctx(), |ui| {
                // In the device's own scope, as its compact panel is: a rule on `#device-<id>` (its
                // `--device-*` tokens) reaches the expanded canvas too.
                let device_id = format!("device-{}", device.theme_id);
                let device_style = crate::kit::element::DEVICE.id(&device_id).enter();
                // The panel takes the pointer, so the views under it get no clicks.
                let (rect, _) = ui.allocate_exact_size(slice.size(), Sense::click());
                let painter = ui.painter_at(rect);
                let fill = device_style.background_or(crate::detail::detail_fill("panel"));
                painter.rect_filled(rect, 0.0, fill);
                if !canvas.strip {
                    // A floating window's edge, so it reads apart from the views under it.
                    let edge = crate::detail::fill_of("border");
                    painter.rect_stroke(rect, 0.0, egui::Stroke::new(1.0, edge), egui::StrokeKind::Inside);
                }
                let header = Rect::from_min_size(rect.min, Vec2::new(rect.width(), ROW + PAD));
                // `device-header`: its background, and its `color` for the name and the ×.
                let header_el = crate::kit::element::DEVICE_HEADER.enter();
                painter.rect_filled(header, 0.0, header_el.background());
                let ink = header_el.color();
                let header_fill = header_el.background();
                drop(header_el);
                let mut header_tooltip: Option<(egui::Response, &'static str)> = None;
                if !canvas.strip {
                    // The window's header moves it; a double click puts it back in the middle.
                    let grip = header.with_max_x(header.right() - 32.0);
                    let drag = ui
                        .interact(grip, Id::unique("device-expanded-move"), Sense::click_and_drag())
                        .on_hover_cursor(egui::CursorIcon::Grab);
                    if drag.double_clicked() {
                        ui.ctx().data_mut(|d| d.remove::<Vec2>(place_id));
                    } else if drag.dragged() {
                        let moved = floating_window(room, slice.size(), slice.min - room.min + drag.drag_delta());
                        ui.ctx().data_mut(|d| d.insert_temp(place_id, moved.min - room.min));
                    }
                    header_tooltip = Some((drag, "Drag to move the panel; double click centers it"));
                    // The corner at the bottom right resizes it: the canvas scales as a whole with
                    // it, keeping its shape; a double click gives it its own size again.
                    let corner = Rect::from_min_size(rect.max - Vec2::splat(GRIP), Vec2::splat(GRIP));
                    let resize = ui
                        .interact(corner, Id::unique("device-expanded-size"), Sense::click_and_drag())
                        .on_hover_cursor(egui::CursorIcon::ResizeNwSe)
                        .on_hover_text("Drag to resize the panel; double click gives it its own size");
                    resize
                        .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Unknown, true, "Resize expanded panel"));
                    if resize.double_clicked() {
                        ui.ctx().data_mut(|d| d.remove::<f32>(scale_id));
                    } else if resize.dragged() {
                        let wanted = slice.size() + resize.drag_delta() - chrome;
                        let scaled = (wanted / size.max(Vec2::splat(1.0))).min_elem();
                        let scaled = if scaled.is_finite() { scaled.clamp(MIN_SCALE, largest) } else { scale };
                        ui.ctx().data_mut(|d| d.insert_temp(scale_id, scaled));
                    }
                    let stroke = egui::Stroke::new(1.0, ink.gamma_multiply(0.7));
                    for step in [4.0, 8.0, 12.0] {
                        painter
                            .line_segment([rect.max - Vec2::new(step, 2.0), rect.max - Vec2::new(2.0, step)], stroke);
                    }
                }
                if canvas.strip {
                    // The header is the strip's handle: dragged up it grows, down it shrinks; a double
                    // click fits it to its canvas again.
                    let grip = header.with_max_x(header.right() - 32.0);
                    let drag = ui
                        .interact(grip, Id::unique("device-expanded-resize"), Sense::click_and_drag())
                        .on_hover_cursor(egui::CursorIcon::ResizeVertical);
                    if drag.double_clicked() {
                        ui.ctx().data_mut(|d| d.remove::<f32>(height_id));
                    } else if drag.dragged() {
                        let height = (slice.height() - drag.drag_delta().y).clamp(least, area.height().max(least));
                        ui.ctx().data_mut(|d| d.insert_temp(height_id, height));
                    }
                    header_tooltip = Some((drag, "Drag up or down to change the height; double click fits it"));
                }
                let mut name_right = header.right() - 32.0;
                if !device.map_candidates.is_empty() {
                    let button = crate::detail::device_mapping::map_button(
                        ui,
                        &painter,
                        name_right,
                        header.center().y,
                        track,
                        device,
                    );
                    name_right = button.left() - PAD;
                    if crate::detail::device_mapping::is_active(ui.ctx(), track, &device.at) {
                        name_right = crate::detail::device_mapping::header_editor(
                            ui, &painter, header, name_right, "expanded", track, device, actions,
                        );
                    }
                }
                let name = header.shrink2(Vec2::new(PAD * 2.0, 0.0)).with_max_x(name_right.max(header.left() + PAD));
                let renaming = crate::app::renaming_device(ui.ctx(), track, &device.at);
                if !renaming {
                    let font = theme::ui_font(theme::TEXT);
                    widgets::text_in(&painter, name, Align2::LEFT_CENTER, &device.name, font, ink);
                }
                crate::app::note_device_name(
                    &painter,
                    track,
                    &device.at,
                    &device.name,
                    (name, header_fill, ink, theme::TEXT),
                    true,
                );
                if let Some((response, rest)) = header_tooltip {
                    let _ = response.on_hover_text(panel_tooltip(ui, name, device, renaming, rest, true));
                }
                let close =
                    Rect::from_min_size(Pos2::new(header.right() - 28.0, header.top() + 3.0), Vec2::new(24.0, 20.0));
                let response =
                    widgets::button_area(ui, close, Id::unique("device-expanded-close"), "Close expanded panel")
                        .on_hover_text("Close the expanded panel (Esc)");
                // `button[kind="close"]`, drawn as every button is; its `color` is the ×'s.
                let cross = {
                    let el = crate::kit::element::BUTTON.attribute("kind", "close").response(&response).enter();
                    widgets::hover_face(ui, &painter, close, &el, &response, false, 0.0)
                };
                for (from, to) in
                    [(Vec2::new(-4.0, -4.0), Vec2::new(4.0, 4.0)), (Vec2::new(-4.0, 4.0), Vec2::new(4.0, -4.0))]
                {
                    painter.line_segment([close.center() + from, close.center() + to], egui::Stroke::new(1.3, cross));
                }
                // Escape closes a menu open in the strip or anywhere else (a band's menu in another
                // EQ of the chain, closed by this Escape before the strip is drawn), or cancels
                // what is typed into one of its values, before it closes the strip. A focused
                // button or canvas control does not keep Escape from closing the panel; a modal
                // dialog over the panel keeps it instead.
                let escape = !escape_blocked
                    && crate::detail::detail_view::configured(ui.ctx()).is_none()
                    && !widgets::text_edit_owns_keyboard(ui.ctx())
                    && !popup_open(ui.ctx())
                    && !widgets::value_active(ui.ctx())
                    && ui.input(|i| i.key_pressed(egui::Key::Escape));
                if response.clicked() || escape {
                    crate::detail::device_mapping::exit(ui.ctx(), track, &device.at);
                    close_expanded(ui.ctx());
                }
                let body = Rect::from_min_max(
                    Pos2::new(rect.left() + PAD, header.bottom() + PAD),
                    rect.max - Vec2::splat(PAD),
                );
                crate::detail::device_canvas::collect_editor_keyboard(ui.ctx(), true);
                if !canvas.strip {
                    // The canvas at the window's scale, centered in it, smaller or larger alike.
                    let canvas_rect = Rect::from_center_size(body.center(), size * scale);
                    crate::detail::device_canvas::show_scaled(
                        ui,
                        canvas_rect,
                        canvas,
                        &state,
                        &graph.parameters,
                        track,
                        &device.at,
                        actions,
                        true,
                    );
                    crate::detail::device_canvas::collect_editor_keyboard(ui.ctx(), false);
                    widgets::note_text_edit_focus(ui.ctx());
                    return;
                }
                // The canvas stretched to the strip on each axis.
                crate::detail::device_canvas::show(
                    ui,
                    body,
                    canvas,
                    &state,
                    &graph.parameters,
                    track,
                    &device.at,
                    actions,
                );
                crate::detail::device_canvas::collect_editor_keyboard(ui.ctx(), false);
                widgets::note_text_edit_focus(ui.ctx());
            });
    // A press on the panel, where nothing drawn over it (a menu) took it.
    let layer = shown.response.layer_id;
    ui.input(|i| i.pointer.primary_pressed().then(|| i.pointer.press_origin()).flatten())
        .is_some_and(|at| ui.ctx().layer_id_at(at) == Some(layer))
}

/// A floating window `size` big at `offset` from `area`'s top left, moved back inside `area`.
pub(super) fn floating_window(area: Rect, size: Vec2, offset: Vec2) -> Rect {
    let size = size.min(area.size()).max(Vec2::ZERO);
    let room = (area.size() - size).max(Vec2::ZERO);
    let offset = Vec2::new(offset.x.clamp(0.0, room.x), offset.y.clamp(0.0, room.y));
    let offset = if offset.is_finite() { offset } else { room / 2.0 };
    Rect::from_min_size(area.min + offset, size)
}

/// A graph's node list, then its canvas and parameter list side by side in `body`: a `.sd`
/// device's, a built-in's (its layout or the generated list) and a plug-in's generated list. The
/// list fills columns a compact panel wide, `list_height` tall, right of the canvas (ADR 0021 ›
/// Amendment: device panels, 5); a `body` smaller than that scrolls. Every change is one
/// `device.setParam`.
#[allow(clippy::too_many_arguments)] // the state's draw bounds, device target and commands
pub(super) fn graph_controls(
    ui: &mut Ui,
    body: Rect,
    graph: &GraphBox,
    state: &crate::detail::device_widgets::PanelState<'_>,
    list_height: f32,
    track: TrackId,
    device: &DeviceBox,
    themed_width: bool,
    actions: &mut Vec<Action>,
) {
    let at = &device.at;
    // The list's scroll belongs to the device, not its place: with a device added, removed or
    // moved before it, each list keeps its own (#826). Before the project gives ids, its place.
    let scroll = if device.id.is_some() {
        egui::IdSalt::new(("sd-controls", track.0, device.id))
    } else {
        egui::IdSalt::new(("sd-controls", track.0, at))
    };
    ui.scope_builder(egui::UiBuilder::new().max_rect(body), |ui| {
        // The list scrolls under nothing: it is cut at its own top, below the header and buttons.
        ui.set_clip_rect(ui.clip_rect().intersect(body));
        egui::ScrollArea::both().auto_shrink([false, false]).id_salt(scroll).show(ui, |ui| {
            let hidden = graph.canvas.as_ref().map_or(&[][..], |c| c.hidden_parameters.as_slice());
            // A list keeps a compact panel's width unless the theme sizes the panel
            // (`device { width }`): then it follows the panel, its scroll bar aside.
            let themed = themed_width;
            let width = if graph.canvas.is_none() && themed { (body.width() - 8.0).max(120.0) } else { COMPACT_WIDTH };
            let mut cells = list_cells(graph, width, list_height);
            let custom_size = graph
                .canvas
                .as_ref()
                .map_or(Vec2::ZERO, |c| crate::detail::device_canvas::fitted_size(c, body.height()));
            let nodes_height = graph.nodes.len() as f32 * NODE_ROW;
            let extent = cells.iter().fold(Vec2::new(body.width().max(custom_size.x), custom_size.y), |size, rect| {
                Vec2::new(size.x.max(rect.right()), size.y.max(rect.bottom()))
            });
            let separators = if list_spreads(graph) { spread_columns(&mut cells, width) } else { Vec::new() };
            let gaps = separators.len() as f32 * super::LIST_GAP;
            let (_, body) = ui.allocate_space(Vec2::new(extent.x + gaps, extent.y + nodes_height));
            let painter = &ui.painter_at(body.intersect(ui.clip_rect()));
            node_rows(painter, body, graph);
            if let Some(canvas) = &graph.canvas {
                let rect = Rect::from_min_size(body.min + Vec2::new(0.0, nodes_height), custom_size);
                crate::detail::device_canvas::show(ui, rect, canvas, state, &graph.parameters, track, at, actions);
            }
            let origin = Vec2::new(body.left(), body.top() + nodes_height);
            let line = crate::kit::element::SEPARATOR.attribute("kind", "column").look().color();
            for x in &separators {
                painter.vline(origin.x + x, body.y_range(), theme::hairline(line));
            }
            for (parameter, cell) in
                graph.parameters.iter().filter(|p| !hidden.contains(&p.id) && !p.is_readout()).zip(&cells)
            {
                let rect = cell.translate(origin);
                let mappable = crate::detail::lfo_modulation::generated_control_mappable(parameter.control);
                let armed =
                    crate::detail::lfo_modulation::target_mode(ui.ctx(), track, at, state.builtin, parameter, mappable);
                let modulated = state.modulated.iter().find(|m| m.param == parameter.id);
                parameter_cell(ui, painter, rect, parameter, track, at, actions, modulated, armed.as_ref());
            }
        });
    });
}

/// A graph's visible nodes from the top of `body`, one row each, with an arrow between them
/// when they form a single chain.
pub(super) fn node_rows(painter: &egui::Painter, body: Rect, graph: &GraphBox) {
    let mut row_top = body.top();
    // A node is a `device-section`: its background and `color`; the arrows `label[kind="hint"]`.
    let look = crate::kit::element::DEVICE_SECTION.look();
    let (fill, ink, arrow) = (look.background(), look.color(), super::hint_ink());
    for (index, node) in graph.nodes.iter().enumerate() {
        let row = Rect::from_min_size(Pos2::new(body.left(), row_top), Vec2::new(body.width(), NODE_ROW));
        if row.bottom() > body.bottom() + 0.5 {
            break;
        }
        let node_rect = Rect::from_min_size(row.min, Vec2::new((row.width() - PAD) * 0.78, NODE_ROW - PAD));
        painter.rect_filled(node_rect, 1.0, fill);
        widgets::text_in(
            painter,
            node_rect.shrink(PAD / 2.0),
            Align2::CENTER_CENTER,
            node,
            theme::ui_font(theme::TEXT_TINY),
            ink,
        );
        if graph.linear && index + 1 < graph.nodes.len() {
            widgets::text_in(
                painter,
                Rect::from_min_size(Pos2::new(node_rect.right(), row.top()), Vec2::new(PAD, NODE_ROW)),
                Align2::CENTER_CENTER,
                "›",
                theme::ui_font(theme::TEXT),
                arrow,
            );
        }
        row_top += NODE_ROW;
    }
}
