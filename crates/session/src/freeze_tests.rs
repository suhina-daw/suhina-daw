// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The frozen tracks' renders: started for what is missing, kept for the same state, cancelled
//! when no longer wanted. Each test waits for a render by taking its result from its channel.

use std::path::PathBuf;

use serde_json::json;
use suhina_model::{Device, DeviceKind, TrackId};

use super::{FreezeState, Shared, Work};
use crate::{Session, demo_project};

const SR: u32 = 48_000;

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        Self(std::env::temp_dir().join(format!("suhina-freeze-{name}-{}-{nanos}", std::process::id())))
    }

    fn files(&self) -> usize {
        std::fs::read_dir(self.0.join("freeze")).map_or(0, Iterator::count)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A session on the demo project and its first track that plays notes.
fn session() -> (Session, TrackId) {
    let session = Session::new(demo_project());
    let track = session.project().tracks.iter().find(|t| t.content.notes && t.channel.is_some()).map(|t| t.id);
    (session, track.unwrap_or_else(|| panic!("a track with notes")))
}

fn run(session: &mut Session, id: &str, track: TrackId) {
    session.execute(id, &json!({ "track": track.0 })).unwrap_or_else(|e| panic!("{id}: {e}"));
}

/// Looks twice, as two frames do: the keys are taken once nothing moves.
fn look(session: &mut Session, folder: &Folder) -> Vec<String> {
    let mut notices = session.sync_freezes(&folder.0, SR);
    notices.extend(session.sync_freezes(&folder.0, SR));
    notices
}

/// Looks and waits for every render it starts; how many there were, and what was said.
fn finish(session: &mut Session, folder: &Folder) -> (usize, Vec<String>) {
    let (mut renders, mut notices) = (0, look(session, folder));
    while let Some(job) = &session.freezes.job {
        let result = job.done.recv().unwrap_or_else(|e| panic!("{e}"));
        notices.extend(session.take_freeze(result));
        renders += 1;
        notices.extend(look(session, folder));
    }
    (renders, notices)
}

#[test]
fn a_frozen_track_is_rendered_once_and_found_again() {
    let folder = Folder::new("once");
    let (mut session, track) = session();
    assert_eq!(session.freeze_state(track), None);
    assert_eq!(finish(&mut session, &folder), (0, vec![]), "nothing is frozen");

    run(&mut session, "track.freeze", track);
    assert_eq!(session.freeze_state(track), Some(FreezeState::Waiting));
    look(&mut session, &folder);
    assert!(matches!(session.freeze_state(track), Some(FreezeState::Rendering(p)) if (0.0..=1.0).contains(&p)));
    assert_eq!(finish(&mut session, &folder), (1, vec![]));
    assert_eq!(session.freeze_state(track), Some(FreezeState::Ready));
    assert_eq!(folder.files(), 1, "the file and no staged one");

    // Unfrozen and frozen again, undone and opened anew: the same state has its file.
    run(&mut session, "track.unfreeze", track);
    assert_eq!(finish(&mut session, &folder).0, 0);
    assert_eq!(session.freeze_state(track), None);
    session.execute("edit.undo", &json!({})).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(finish(&mut session, &folder).0, 0);
    assert_eq!(session.freeze_state(track), Some(FreezeState::Ready));
    // Read back from its text: the notes have other ids of their own then.
    let saved = suhina_project_file::to_json(session.project());
    let mut opened = Session::new(suhina_project_file::from_json(&saved).unwrap_or_else(|e| panic!("{e}")));
    assert_eq!(finish(&mut opened, &folder).0, 0, "saved and opened again");
    assert_eq!(opened.freeze_state(track), Some(FreezeState::Ready));
}

#[test]
fn a_tempo_edit_and_a_cleared_cache_render_again_and_the_strip_does_not() {
    let folder = Folder::new("again");
    let (mut session, track) = session();
    run(&mut session, "track.freeze", track);
    assert_eq!(finish(&mut session, &folder).0, 1);
    session.execute("track.setVolume", &json!({ "tracks": [track.0], "db": -12.0 })).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(finish(&mut session, &folder).0, 0, "the fader comes after the file");
    session.execute("transport.setTempo", &json!({ "bpm": 97.0 })).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(finish(&mut session, &folder).0, 1);

    let mut opened = Session::new(session.project().clone());
    std::fs::remove_dir_all(folder.0.join("freeze")).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(finish(&mut opened, &folder).0, 1, "the cache was cleared");
}

#[test]
fn unfreezing_drops_the_render_and_a_cancelled_one_leaves_no_file() {
    let folder = Folder::new("cancel");
    let (mut session, track) = session();
    run(&mut session, "track.freeze", track);
    look(&mut session, &folder);
    let shared = session.freezes.job.as_ref().map(|job| job.shared.clone()).unwrap_or_else(|| panic!("a render"));
    run(&mut session, "track.unfreeze", track);
    look(&mut session, &folder);
    assert!(session.freezes.job.is_none());
    assert!(shared.cancelled.load(std::sync::atomic::Ordering::Relaxed));

    let folder = Folder::new("cancelled");
    let work = work(&session, track, &folder);
    let shared = Shared::default();
    shared.cancelled.store(true, std::sync::atomic::Ordering::Relaxed);
    assert_eq!(work.run(&shared), Ok(()));
    assert_eq!(folder.files(), 0);
    assert_eq!(work.run(&Shared::default()), Ok(()));
    assert_eq!(folder.files(), 1);
}

fn work(session: &Session, track: TrackId, folder: &Folder) -> Work {
    Work {
        project: suhina_engine::freeze_project(session.project(), track),
        track,
        audio: session.audio().clone(),
        assets: session.device_assets().clone(),
        plugins: None,
        tones: true,
        sample_rate: SR,
        settings: folder.0.clone(),
        key: "key".into(),
    }
}

#[test]
fn a_track_whose_plug_in_cannot_run_is_said_once_and_not_rendered() {
    let folder = Folder::new("missing");
    let (_, track) = session();
    let mut project = demo_project();
    let channel = project.track(track).and_then(|t| t.channel).unwrap_or_else(|| panic!("a channel"));
    let plugin = Device::new("Gone", DeviceKind::Vst3 { id: "0".repeat(32) });
    project.channel_mut(channel).unwrap_or_else(|| panic!("the channel")).devices.push(plugin);
    let mut session = Session::new(project);
    run(&mut session, "track.freeze", track);
    let (_, notices) = finish(&mut session, &folder);
    assert_eq!(notices.len(), 1, "{notices:?}");
    assert!(notices[0].contains("could not be frozen and plays live"), "{notices:?}");
    assert!(matches!(session.freeze_state(track), Some(FreezeState::Failed(_))));
    assert_eq!(finish(&mut session, &folder), (0, vec![]), "not tried again for the same state");
    assert_eq!(folder.files(), 0);
}
