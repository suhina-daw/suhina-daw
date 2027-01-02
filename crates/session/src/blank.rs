// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The project a new blank project starts as: two note tracks, two audio tracks, two FX tracks (or
//! as many as Settings › Arrangement › FX in new projects says), the main channel and eight empty
//! scenes, so there is somewhere to put clips and devices before tracks can be added.

use suhina_model::{
    Arrangement, ArrangementLane, Channel, ChannelId, ChannelRole, ContentKinds, Extensions, Launcher, LauncherColumn,
    Project, Scene, Slot, Track, TrackId, Transport,
};

/// Scenes a blank project has.
pub const BLANK_SCENES: usize = 8;

/// A blank project with the FX tracks A and B.
pub fn blank_project() -> Project {
    blank_project_with(2)
}

/// The most FX tracks a new blank project starts with.
pub const MAX_BLANK_FX: usize = 6;

/// A blank project with `fx` FX tracks, A, B and so on (#898), at most `MAX_BLANK_FX`.
pub fn blank_project_with(fx: usize) -> Project {
    let main = ChannelId(100);
    let returns: Vec<(ChannelId, String)> = (90..)
        .map(ChannelId)
        .zip('A'..)
        .map(|(id, letter)| (id, format!("{letter} FX")))
        .take(fx.min(MAX_BLANK_FX))
        .collect();
    let tracks = [("# MIDI", true), ("# MIDI", true), ("# Audio", false), ("# Audio", false)];
    let channel = |id: ChannelId, name: &str, role: ChannelRole, output: Option<ChannelId>| Channel {
        id,
        name: name.into(),
        role,
        volume: 1.0,
        pan: 0.0,
        mute: false,
        solo: false,
        cue: false,
        output,
        sends: Vec::new(),
        devices: Vec::new(),
        extensions: Extensions::default(),
        automation: Vec::new(),
    };
    let mut project = Project { transport: Transport::default(), ..Project::default() };
    let mut lanes = Vec::new();
    let mut columns = Vec::new();
    for (index, (name, notes)) in tracks.into_iter().enumerate() {
        let id = index as u32 + 1;
        project.tracks.push(Track {
            folder: false,
            crossfade_assign: Default::default(),
            frozen: false,
            bus: false,
            among_tracks: false,
            id: TrackId(id),
            name: name.into(),
            color: None,
            content: ContentKinds { notes, audio: !notes },
            channel: Some(ChannelId(id)),
            parent: None,
            midi_input: Default::default(),
            midi_output: Default::default(),
            audio_input: Default::default(),
            extensions: Extensions::default(),
        });
        project.channels.push(channel(ChannelId(id), name, ChannelRole::Regular, Some(main)));
        lanes.push(ArrangementLane { name: name.into(), track: Some(TrackId(id)), ..ArrangementLane::default() });
        columns.push(LauncherColumn {
            track: TrackId(id),
            slots: vec![Slot { clip: None, has_stop: true }; BLANK_SCENES],
        });
    }
    for (offset, (id, name)) in returns.into_iter().enumerate() {
        let track = TrackId(10 + offset as u32);
        project.tracks.push(Track {
            folder: false,
            crossfade_assign: Default::default(),
            frozen: false,
            bus: false,
            among_tracks: false,
            id: track,
            name: name.clone(),
            color: None,
            content: ContentKinds::default(),
            channel: Some(id),
            parent: None,
            midi_input: Default::default(),
            midi_output: Default::default(),
            audio_input: Default::default(),
            extensions: Extensions::default(),
        });
        project.channels.push(channel(id, &name, ChannelRole::Effect, Some(main)));
    }
    project.channels.push(channel(main, "Main", ChannelRole::Master, None));
    project.arrangement = Arrangement { lanes, markers: Default::default(), takes: Vec::new() };
    project.launcher = Launcher {
        scenes: (1..=BLANK_SCENES).map(|n| Scene { name: n.to_string(), ..Scene::default() }).collect(),
        columns,
    };
    // Its lanes and scenes get ids in order; a handful of objects cannot use up the counter.
    let _ = project.assign_ids();
    project.fill_track_colors();
    project
}

/// An imported project with no scenes (an FL Studio project has none) gets the blank project's
/// empty scenes, and every track but a return a column of empty slots in them, so the Launcher
/// view has somewhere to put clips, as in a new project. A project with scenes is left as it is.
pub(crate) fn give_empty_scenes(project: &mut Project) {
    if !project.launcher.scenes.is_empty() {
        return;
    }
    project.launcher.scenes = (1..=BLANK_SCENES).map(|n| Scene { name: n.to_string(), ..Scene::default() }).collect();
    columns_for_every_track(project);
    // The new scenes get ids after the project's own.
    let _ = project.assign_ids();
}

/// Gives every track but a return a launcher column, and every column a slot for each scene
/// (empty ones, with stop buttons): an imported project's tracks may have none.
pub(crate) fn columns_for_every_track(project: &mut Project) {
    let scenes = project.launcher.scenes.len();
    let empty = || Slot { clip: None, has_stop: true };
    for column in &mut project.launcher.columns {
        column.slots.resize_with(scenes, empty);
    }
    let missing: Vec<TrackId> = project
        .tracks
        .iter()
        .filter(|t| {
            !t.is_folder() && !t.channel.and_then(|c| project.channel(c)).is_some_and(|c| c.role == ChannelRole::Effect)
        })
        .map(|t| t.id)
        .filter(|t| !project.launcher.columns.iter().any(|c| c.track == *t))
        .collect();
    for track in missing {
        project.launcher.columns.push(LauncherColumn { track, slots: (0..scenes).map(|_| empty()).collect() });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A project imported without scenes gets the blank project's eight, a column of empty
    /// slots for every track but a return; one with scenes keeps them.
    #[test]
    fn an_import_without_scenes_gets_empty_scenes() {
        let mut project = blank_project();
        project.launcher = Launcher::default();
        give_empty_scenes(&mut project);
        assert_eq!(project.launcher.scenes.len(), BLANK_SCENES);
        let regular: Vec<TrackId> = project.tracks.iter().map(|t| t.id).filter(|t| t.0 < 10).collect();
        let columns: Vec<TrackId> = project.launcher.columns.iter().map(|c| c.track).collect();
        assert_eq!(columns, regular, "every track but the returns");
        assert!(
            project
                .launcher
                .columns
                .iter()
                .all(|c| c.slots.len() == BLANK_SCENES && c.slots.iter().all(|s| s.clip.is_none()))
        );
        assert!(project.launcher.scenes.iter().all(|s| s.id.0 != 0), "the new scenes have ids");
        assert_eq!(project.validate(), Ok(()));

        let mut kept = blank_project();
        kept.launcher.scenes.truncate(2);
        for column in &mut kept.launcher.columns {
            column.slots.truncate(2);
        }
        give_empty_scenes(&mut kept);
        assert_eq!(kept.launcher.scenes.len(), 2, "a project with scenes keeps them");
    }

    #[test]
    fn a_blank_project_holds_together() {
        let project = blank_project();
        assert_eq!(project.validate(), Ok(()));
        assert_eq!(project.tracks.len(), 6);
        assert_eq!(project.launcher.scenes.len(), BLANK_SCENES);
        assert!(project.contents.is_empty());
    }

    #[test]
    fn a_blank_project_has_as_many_fx_tracks_as_asked() {
        for (asked, last) in [(2, "B FX"), (4, "D FX"), (6, "F FX"), (99, "F FX")] {
            let project = blank_project_with(asked);
            let fx: Vec<&str> =
                project.channels.iter().filter(|c| c.role == ChannelRole::Effect).map(|c| c.name.as_str()).collect();
            assert_eq!((fx.len(), fx.first(), fx.last()), (asked.min(MAX_BLANK_FX), Some(&"A FX"), Some(&last)));
            assert_eq!(project.validate(), Ok(()));
            assert!(project.channels.iter().all(|c| c.sends.is_empty()), "no track sends to one yet");
        }
    }

    #[test]
    fn a_blank_project_without_returns_has_none() {
        let project = blank_project_with(0);
        assert_eq!(project.validate(), Ok(()));
        assert_eq!(project.tracks.len(), 4);
        assert!(project.channels.iter().all(|c| c.role != ChannelRole::Effect));
        assert!(project.channels.iter().all(|c| c.sends.is_empty()));
    }
}
