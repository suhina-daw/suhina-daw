// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The selection (`docs/spec/selection.md`, #1679): the selected track and the selected device
//! of its chain — what controllers, mappings and agents point at. One per open project, and
//! the session's own state: not an edit, so undo never moves it, and it is not saved with the
//! project.

use suhina_model::{ClipId, ClipPlace, DeviceId, Project, TrackId, device_at, walk_devices};

/// Whether the device at `path` has a sibling before or after it in its own branch: what a
/// controller's Device Left/Right LEDs show.
pub(crate) fn device_neighbors(devices: &[suhina_model::Device], path: &[usize]) -> (bool, bool) {
    let Some((&at, parent)) = path.split_last() else { return (false, false) };
    let siblings = if parent.is_empty() {
        devices
    } else {
        let Some((branch, group_path)) = parent.split_last() else { return (false, false) };
        let Some(group) = device_at(devices, group_path) else { return (false, false) };
        let Some(group) = group.as_group() else { return (false, false) };
        let Some(branch) = group.branches.get(*branch) else { return (false, false) };
        &branch.devices
    };
    (at > 0, at + 1 < siblings.len())
}

/// What is selected: a track (the main channel among them, which the device commands address
/// as `"main"`), when one is, a device of that track's chain — the device held by its stable id,
/// so editing the chain around it keeps the selection on the device itself — and, when one is,
/// a clip on that track, held by its stable id too.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Selection {
    track: Option<TrackId>,
    device: Option<DeviceId>,
    clip: Option<ClipId>,
    /// The selected Launcher slot's scene on the selected track, filled or empty. An
    /// arrangement clip has no slot.
    slot: Option<usize>,
    /// The selected slot was empty when it was selected, so a clip that appears there is taken
    /// as the selection. A clip deleted from the slot leaves this false: undo brings the clip
    /// back but never the selection.
    slot_empty: bool,
}

impl Selection {
    /// The selected track, when one is.
    pub fn track(&self) -> Option<TrackId> {
        self.track
    }

    /// The selected clip and the track it is on, found where it is now: a clip moved in the
    /// Launcher or the Arrangement stays selected while it is on the selected track. `None`
    /// when nothing is selected, the clip is gone, or it moved to another track.
    pub fn clip(&self, project: &Project) -> Option<(TrackId, ClipId)> {
        let id = self.clip?;
        let track = place_track(project, project.clip_place(id)?)?;
        (self.track == Some(track)).then_some((track, id))
    }

    /// The selected Launcher slot on the selected track, with its clip when it has one. `None`
    /// when an arrangement clip is selected or no slot is.
    pub fn slot(&self, project: &Project) -> Option<(TrackId, usize, Option<ClipId>)> {
        let scene = self.slot?;
        let track = self.track?;
        let column = project.launcher.columns.iter().find(|column| column.track == track)?;
        let slot = column.slots.get(scene)?;
        Some((column.track, scene, slot.clip.as_ref().map(|clip| clip.id)))
    }

    /// Nothing is selected.
    pub fn clear(&mut self) {
        self.track = None;
        self.device = None;
        self.clip = None;
        self.slot = None;
        self.slot_empty = false;
    }

    /// Lets go of the clip and its slot, keeping the track and device selected.
    pub fn clear_clip(&mut self) {
        self.clip = None;
        self.slot = None;
        self.slot_empty = false;
    }

    /// Lets go of the slot, keeping the track and device selected; a clip in it goes too.
    pub fn clear_slot(&mut self) {
        if self.slot.is_some() {
            self.slot = None;
            self.clip = None;
            self.slot_empty = false;
        }
    }

    /// Selects the Launcher slot at `scene` on `track`, selecting the track too and its clip when
    /// the slot has one. `false` when the track has no such slot.
    pub fn select_slot(&mut self, project: &Project, track: TrackId, scene: usize) -> bool {
        let Some(column) = project.launcher.columns.iter().find(|column| column.track == track) else {
            return false;
        };
        let Some(slot) = column.slots.get(scene) else { return false };
        if self.track != Some(track) {
            self.select_track(project, track);
        }
        self.slot = Some(scene);
        self.clip = slot.clip.as_ref().map(|clip| clip.id);
        self.slot_empty = slot.clip.is_none();
        true
    }

    /// Selects `id`, selecting the track it is on too. A track that is already selected keeps
    /// its device. `false` when no clip has that id.
    pub fn select_clip(&mut self, project: &Project, id: ClipId) -> bool {
        let Some(place) = project.clip_place(id) else { return false };
        let Some(track) = place_track(project, place) else { return false };
        match place {
            ClipPlace::Slot { slot, .. } => self.select_slot(project, track, slot),
            ClipPlace::Lane { .. } => {
                if self.track != Some(track) {
                    self.select_track(project, track);
                }
                self.slot = None;
                self.clip = Some(id);
                self.slot_empty = false;
                true
            }
        }
    }

    /// The path the selected device now sits at, found by its id — a device moved around the
    /// chain (into or out of a group included) stays the selected one. `None` when the device
    /// is gone.
    pub fn device_path(&self, project: &Project) -> Option<Vec<usize>> {
        let id = self.device?;
        let channel = project.channel_of_track(self.track?)?;
        walk_devices(&channel.devices).into_iter().find(|(_, device)| device.id == id).map(|(path, _)| path)
    }

    /// Keeps only what the project still holds: a removed track or device (or the main channel
    /// going) leaves nothing selected. A presentation folder has no mixer channel but is a
    /// track still, so it stays selected and stepping can reach its children. Undo restores the
    /// project, never the selection — it is not an edit.
    pub fn prune(&mut self, project: &Project) {
        self.prune_inner(project, true);
    }

    /// [`Self::prune`] after undo or redo: a clip restored into an empty selected slot is not
    /// taken as the selection, and the slot is marked as no longer waiting for a new clip.
    pub(crate) fn prune_after_history(&mut self, project: &Project) {
        self.prune_inner(project, false);
    }

    fn prune_inner(&mut self, project: &Project, adopt: bool) {
        if let Some(track) = self.track
            && project.track(track).is_none()
            && project.channel_of_track(track).is_none()
        {
            self.clear();
            return;
        }
        if self.device.is_some() && self.device_path(project).is_none() {
            self.device = None;
        }
        if self.clip.is_some() {
            // The clip is the anchor: it keeps its selection wherever it moves on the selected
            // track, and a slot selection follows it to its new scene. A clip that left the
            // track, was removed, or was swapped out is let go; the slot, if any, stays selected
            // and does not take whatever moved into it.
            if let Some(id) = self.clip {
                match (project.clip_place(id), self.clip(project)) {
                    (Some(ClipPlace::Slot { slot, .. }), Some(_)) => {
                        self.slot = Some(slot);
                        self.slot_empty = false;
                    }
                    (Some(ClipPlace::Lane { .. }), Some(_)) => {
                        self.slot = None;
                        self.slot_empty = false;
                    }
                    _ => {
                        self.clip = None;
                        self.slot_empty = false;
                    }
                }
            }
        } else if self.slot_empty
            && let Some(scene) = self.slot
        {
            // An empty slot selected for writing takes the clip that is made in it. This is the
            // only way a clip appears in the selection without being selected by id.
            let current = self
                .track
                .and_then(|track| project.launcher.columns.iter().find(|column| column.track == track))
                .and_then(|column| column.slots.get(scene))
                .and_then(|slot| slot.clip.as_ref())
                .map(|clip| clip.id);
            if current.is_some() {
                if adopt {
                    self.clip = current;
                }
                self.slot_empty = false;
            }
        }
        if let Some(scene) = self.slot {
            let exists = self
                .track
                .and_then(|track| project.launcher.columns.iter().find(|column| column.track == track))
                .and_then(|column| column.slots.get(scene))
                .is_some();
            if !exists {
                self.slot = None;
                self.clip = None;
                self.slot_empty = false;
            }
        }
    }

    /// Selects a track: a different track selects its first device (none when its chain is
    /// empty), and the already-selected track changes nothing.
    pub fn select_track(&mut self, project: &Project, track: TrackId) {
        if self.track == Some(track) {
            return;
        }
        self.track = Some(track);
        self.device = project
            .channel_of_track(track)
            .and_then(|channel| channel.devices.first())
            .map(|device| device.id)
            .filter(|id| id.is_some());
        self.clip = None;
        self.slot = None;
        self.slot_empty = false;
    }

    /// Selects `id` on `track`, selecting the track too.
    pub fn select_device(&mut self, track: TrackId, id: DeviceId) {
        if self.track != Some(track) {
            self.clip = None;
            self.slot = None;
            self.slot_empty = false;
        }
        self.track = Some(track);
        self.device = Some(id);
    }

    /// The next or previous track in the project's order; at either end nothing happens, and
    /// with nothing selected the first (next) or last (previous) track is selected.
    pub fn step_track(&mut self, project: &Project, forward: bool) {
        let ids: Vec<TrackId> = project.tracks.iter().map(|track| track.id).collect();
        let next = match self.track.and_then(|current| ids.iter().position(|id| *id == current)) {
            Some(at) if forward => ids.get(at + 1).copied(),
            Some(at) if at > 0 => ids.get(at - 1).copied(),
            Some(_) => None,
            None if forward => ids.first().copied(),
            None => ids.last().copied(),
        };
        if let Some(next) = next {
            self.select_track(project, next);
        }
    }

    /// The next or previous device of the branch the selected device sits in — its track's
    /// top-level chain for a device not inside a group; nothing at an end, and nothing at all
    /// with no device selected.
    pub fn step_device(&mut self, project: &Project, forward: bool) {
        let Some(path) = self.device_path(project) else { return };
        let Some(channel) = self.track.and_then(|track| project.channel_of_track(track)) else { return };
        // The branch the device sits in: the chain itself, or a group's branch of it — a
        // device path is device, branch, device … (`"2/1/0"`), so the parent's own parent
        // holds the group and its last element the branch.
        let Some((&at, parent)) = path.split_last() else { return };
        let siblings = if parent.is_empty() {
            &channel.devices
        } else {
            let Some((branch, group_path)) = parent.split_last() else { return };
            let Some(group) = device_at(&channel.devices, group_path) else { return };
            let Some(group) = group.as_group() else { return };
            let Some(branch) = group.branches.get(*branch) else { return };
            &branch.devices
        };
        let next = if forward {
            siblings.get(at + 1)
        } else if at > 0 {
            siblings.get(at - 1)
        } else {
            None
        };
        if let Some(device) = next {
            self.device = Some(device.id);
        }
    }
}

/// The track a clip place belongs to: a launcher column's, or an arrangement lane's.
fn place_track(project: &Project, place: ClipPlace) -> Option<TrackId> {
    match place {
        ClipPlace::Lane { lane, .. } => project.arrangement.lanes.get(lane)?.track,
        ClipPlace::Slot { column, .. } => project.launcher.columns.get(column).map(|column| column.track),
    }
}
