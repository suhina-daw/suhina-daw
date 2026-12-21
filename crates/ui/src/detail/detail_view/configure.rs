// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The Configure dialog's target: the plug-in device whose panel the user picks parameters to
//! show. The dialog is drawn by the app (`plugin_configure_dialog`); this keeps which device it
//! is for, as the expanded panel's is kept (`expanded`).

use super::*;
use suhina_engine::model::DeviceId;

/// Where the open Configure dialog's device is, kept in the window's memory while the app runs.
fn configure_id() -> Id {
    Id::unique("plugin-configure")
}

/// The id of the dialog's parameter filter, so it starts empty for each device.
pub(crate) fn configure_filter_id(track: TrackId, at: &DeviceAt) -> Id {
    Id::unique(("plugin-configure-filter", track.0, at))
}

/// The id of the sidebar's shelf (`all`, `shown`, `hidden`, or `group:<name>`).
pub(crate) fn configure_shelf_id(track: TrackId, at: &DeviceAt) -> Id {
    Id::unique(("plugin-configure-shelf", track.0, at))
}

/// The id of the parameter the detail panel shows.
pub(crate) fn configure_selected_id(track: TrackId, at: &DeviceAt) -> Id {
    Id::unique(("plugin-configure-selected", track.0, at))
}

/// Where the dialog was dragged from its centered place, so it stays where it is put.
pub(crate) fn configure_offset_id(track: TrackId, at: &DeviceAt) -> Id {
    Id::unique(("plugin-configure-offset", track.0, at))
}

/// The device whose Configure dialog is open, if one is: its track, its place on that track, and
/// the id that tells it apart from another device that later takes the same place.
pub fn configured(ctx: &egui::Context) -> Option<(TrackId, DeviceAt, DeviceId)> {
    ctx.data(|d| d.get_temp::<(TrackId, DeviceAt, DeviceId)>(configure_id()))
}

/// Opens the Configure dialog of the plug-in device at `at` on `track`, or closes it when that
/// device's dialog is already open; another device's dialog is replaced.
pub(crate) fn open_configure(ctx: &egui::Context, track: TrackId, at: DeviceAt, id: DeviceId) {
    if configured(ctx).is_some_and(|open| open.0 == track && open.1 == at && open.2 == id) {
        close_configure(ctx);
        return;
    }
    close_configure(ctx);
    ctx.data_mut(|d| {
        d.insert_temp(configure_id(), (track, at.clone(), id));
        d.remove::<String>(configure_filter_id(track, &at));
        d.remove::<String>(configure_shelf_id(track, &at));
        d.remove::<String>(configure_selected_id(track, &at));
        d.remove::<egui::Vec2>(configure_offset_id(track, &at));
    });
}

/// Closes the Configure dialog.
pub fn close_configure(ctx: &egui::Context) {
    if let Some((track, at, _)) = configured(ctx) {
        ctx.data_mut(|d| {
            d.remove::<String>(configure_filter_id(track, &at));
            d.remove::<String>(configure_shelf_id(track, &at));
            d.remove::<String>(configure_selected_id(track, &at));
            d.remove::<egui::Vec2>(configure_offset_id(track, &at));
        });
    }
    ctx.data_mut(|d| d.remove::<(TrackId, DeviceAt, DeviceId)>(configure_id()));
}

/// The open Configure dialog's device in what the detail area shows, with its track. A dialog
/// whose device is no longer shown (another track selected, the device removed, another device
/// moved into its place, the plug-in stopped listing parameters) closes.
pub fn configure_device(ctx: &egui::Context, detail: &Detail) -> Option<(TrackId, DeviceBox)> {
    let (track, at, id) = configured(ctx)?;
    let chain = match detail {
        Detail::Devices(chain) | Detail::Clip(_, chain) => Some(chain),
        Detail::Nothing | Detail::NoClip => None,
    };
    let found = chain
        .filter(|chain| chain.track == track)
        .and_then(|chain| {
            // A track with clip hosts shows the ARA tab's hosts or the Devices tab's devices,
            // never both; a configured device must still be on screen for its dialog to stay open.
            if !chain.hosts.is_empty() && ara_tab_shown(ctx, track) {
                find_device(&chain.hosts, &at)
            } else {
                find_device(&chain.devices, &at)
            }
        })
        .filter(|device| device.id == id)
        .filter(|device| device.plugin.as_ref().is_some_and(PluginBox::can_configure));
    if found.is_none() {
        close_configure(ctx);
    }
    found.map(|device| (track, device.clone()))
}
