// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! What cannot be changed on a frozen track (`docs/spec/track-freeze.md` › The lock): its clips,
//! takes and devices. The check compares the project before and after an edit, so it holds for
//! every command, also the ones that reach a track through another one (a linked clip, a range).

use std::collections::HashMap;

use suhina_model::{Clip, ClipContent, ContentId, Device, Project, SceneId, Track, TrackId};

use crate::CommandError;

/// Edits of the whole project that may change the clips of every track: the tempo, the swing, the
/// files it plays. A frozen track plays live after one and is rendered again.
const WHOLE_PROJECT: [&str; 3] = ["project.", "tempo.", "transport."];

/// Refuses the edit `command` made if it changed the clips, takes or devices of a track that was
/// frozen and still is. Deleting or unfreezing the track is not refused.
pub(crate) fn check(command: &str, before: &Project, after: &Project) -> Result<(), CommandError> {
    if WHOLE_PROJECT.iter().any(|area| command.starts_with(area)) {
        return Ok(());
    }
    let mut locked = before.tracks.iter().filter(|t| t.frozen && after.track(t.id).is_some_and(|t| t.frozen));
    let Some(first) = locked.next() else { return Ok(()) };
    let (was, is) = (Contents::of(before), Contents::of(after));
    // A mapping records a mapped plug-in parameter's missing base value in its device; that
    // metadata side effect is part of the allowed mapping edit, which makes the file stale.
    let record_mapping_base = command == "lfo.map";
    for track in std::iter::once(first).chain(locked) {
        if !record_mapping_base && devices(before, track.id) != devices(after, track.id) {
            return Err(error(track, "devices"));
        }
        if was.clips(track.id) != is.clips(track.id) {
            return Err(error(track, "clips"));
        }
    }
    Ok(())
}

/// Refuses to touch `what` ("devices") of `track` when it is frozen.
pub(crate) fn refuse(project: &Project, track: TrackId, what: &str) -> Result<(), CommandError> {
    match project.track(track) {
        Some(track) if track.frozen => Err(error(track, what)),
        _ => Ok(()),
    }
}

/// Refuses what needs `track` unfrozen: "launch its clips", since its file holds the arrangement
/// only, or "record on it".
pub(crate) fn refuse_to(project: &Project, track: TrackId, action: &str) -> Result<(), CommandError> {
    match project.track(track) {
        Some(track) if track.frozen => Err(CommandError::frozen(track, action)),
        _ => Ok(()),
    }
}

fn error(track: &Track, what: &str) -> CommandError {
    CommandError::frozen(track, &format!("change its {what}"))
}

fn devices(project: &Project, track: TrackId) -> &[Device] {
    project.channel_of_track(track).map_or(&[], |c| &c.devices)
}

/// Where a clip is, as far as moving it there touches it. A scene counts by its id, so inserting,
/// moving or deleting another scene touches no clip.
#[derive(Debug, PartialEq)]
enum Place {
    Lane(suhina_model::LaneId),
    Scene(SceneId),
    Take(usize),
}

/// A project's clips with what they play.
struct Contents<'a> {
    project: &'a Project,
    by_id: HashMap<ContentId, &'a ClipContent>,
}

impl<'a> Contents<'a> {
    fn of(project: &'a Project) -> Self {
        Self { project, by_id: project.contents.iter().map(|c| (c.id, c)).collect() }
    }

    /// The clips that play on `track`, its launcher clips and its takes, without their colors and
    /// names (which follow their track's) and without the content's id (a copy on write for
    /// another clip may change it).
    fn clips(&self, track: TrackId) -> Vec<(Place, Clip, Option<ClipContent>)> {
        let p = self.project;
        let plays_here = |clip: &Clip| {
            self.by_id.get(&clip.content).is_some_and(|c| c.lanes.iter().any(|l| l.target == Some(track)))
        };
        let lanes = p.arrangement.lanes.iter().flat_map(|lane| {
            let own = lane.track == Some(track);
            lane.clips.iter().filter(move |c| own || plays_here(c)).map(|c| (Place::Lane(lane.id), c))
        });
        let slots = p.launcher.columns.iter().filter(|c| c.track == track).flat_map(|column| {
            let scene = |i: usize| p.launcher.scenes.get(i).map_or(SceneId::NONE, |s| s.id);
            let clips = column.slots.iter().enumerate().filter_map(|(i, slot)| Some((i, slot.clip.as_ref()?)));
            clips.map(move |(i, clip)| (Place::Scene(scene(i)), clip))
        });
        let takes = p.arrangement.takes.iter().filter(|t| t.track == track).enumerate();
        let takes = takes.flat_map(|(i, take)| take.clips.iter().map(move |c| (Place::Take(i), c)));
        let mut clips: Vec<_> = lanes
            .chain(slots)
            .chain(takes)
            .map(|(place, clip)| {
                let content = self.by_id.get(&clip.content).map(|c| ClipContent {
                    id: ContentId(0),
                    name: String::new(),
                    linked: false,
                    ..(*c).clone()
                });
                (place, Clip { color: None, content: ContentId(0), ..clip.clone() }, content)
            })
            .collect();
        // Lanes and scenes may change places. The takes' clips, which have no ids, stay in order.
        clips.sort_by_key(|(_, clip, _)| clip.id.0);
        clips
    }
}
