// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The frozen tracks' renders: started for what is missing, kept for the same state, cancelled
//! when no longer wanted. Each test waits for a render by taking its result from its channel.

use std::path::PathBuf;

use serde_json::json;
use suhina_engine::Renderer;
use suhina_model::{Device, DeviceKind, TrackId};

use super::{FreezeState, Shared, Work};
use crate::{Player, Session, demo_project};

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

/// Looks and waits for every job it starts; how many rendered (and did not find their file), and
/// what was said.
fn finish(session: &mut Session, folder: &Folder) -> (usize, Vec<String>) {
    let (mut renders, mut notices) = (0, look(session, folder));
    while let Some(job) = &session.freezes.job {
        let result = job.done.recv().unwrap_or_else(|e| panic!("{e}"));
        renders += usize::from(!matches!(result, Ok(Some((_, false)))));
        notices.extend(session.take_freeze(result));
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
    assert_eq!(work.run(&shared), Ok(None));
    assert_eq!(folder.files(), 0);
    let Ok(Some((rendered, true))) = work.run(&Shared::default()) else { panic!("it renders") };
    assert_eq!(folder.files(), 1);
    assert_eq!(work.run(&Shared::default()), Ok(Some((rendered.clone(), false))), "read back as it was");
    assert_eq!(work.run(&shared), Ok(None), "reading is cancelled too");

    // A file cut short is rendered again.
    let file = crate::freeze_cache::path(&folder.0, "key");
    let bytes = std::fs::read(&file).unwrap_or_else(|e| panic!("{e}"));
    std::fs::write(&file, &bytes[..bytes.len() / 2]).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(work.run(&Shared::default()), Ok(Some((rendered, true))));
    assert_eq!(std::fs::read(&file).unwrap_or_else(|e| panic!("{e}")), bytes);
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

/// A session on the demo project with an engine that stands, and the engine.
fn playing() -> (Session, TrackId, Box<Renderer>) {
    let (mut session, track) = session();
    // The demo's tracks have no instruments.
    session.set_implicit_tones(true);
    let mut renderer = Box::new(
        Renderer::stopped(session.project(), session.audio(), SR, crate::devices()).unwrap_or_else(|e| panic!("{e}")),
    );
    renderer.set_offline(true);
    session.attach_player(Player::new(renderer.controller(), None));
    (session, track, renderer)
}

/// The first two seconds from the project's start, as the engine plays them.
fn heard(session: &mut Session, renderer: &mut Renderer) -> Vec<f32> {
    let mut send = |id: &str| session.execute(id, &json!({})).unwrap_or_else(|e| panic!("{id}: {e}"));
    send("transport.play");
    let mut out = vec![0.0; SR as usize * 4];
    out.chunks_mut(1024).for_each(|block| renderer.process(block));
    send("transport.stop");
    // Long enough for every tail to end.
    let mut rest = vec![0.0; SR as usize * 40];
    rest.chunks_mut(1024).for_each(|block| renderer.process(block));
    out
}

/// The track's sound in the engine's next graph: its file, or its devices.
fn plays_file(session: &Session, track: TrackId) -> bool {
    session.freezes.playing.current(session.project(), track).is_some()
}

#[test]
fn the_engine_plays_the_file_until_what_it_holds_is_edited() {
    let folder = Folder::new("plays");
    let (mut session, track, mut renderer) = playing();
    run(&mut session, "track.freeze", track);
    let live = heard(&mut session, &mut renderer);
    assert!(live.iter().any(|s| s.abs() > 0.01), "it plays");
    assert!(!plays_file(&session, track), "nothing is rendered yet");
    assert_eq!(finish(&mut session, &folder), (1, vec![]));
    assert!(plays_file(&session, track));
    assert!(!session.freezes.changed(), "the engine has it");
    let file = heard(&mut session, &mut renderer);
    let off = live.iter().zip(&file).fold(0.0f32, |most, (a, b)| most.max((a - b).abs()));
    assert!(off < 1e-4, "{off}");

    // The fader is after the file; a note of the track is in it.
    session.execute("track.setVolume", &json!({ "tracks": [track.0], "db": -3.0 })).unwrap_or_else(|e| panic!("{e}"));
    assert!(plays_file(&session, track));
    session.execute("transport.setTempo", &json!({ "bpm": 97.0 })).unwrap_or_else(|e| panic!("{e}"));
    assert!(!plays_file(&session, track), "live at once");
    assert_eq!(session.freeze_state(track), Some(FreezeState::Waiting));
    assert!(!session.freezes.changed(), "the engine was told with the edit");
    session.execute("edit.undo", &json!({})).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(finish(&mut session, &folder).0, 0, "its file is in the cache");
    assert!(plays_file(&session, track));
}

#[test]
fn a_refused_edit_of_a_frozen_track_keeps_its_file_playing() {
    let folder = Folder::new("knob");
    let (mut session, track, mut renderer) = playing();
    let add = json!({ "track": track.0, "id": "utility" });
    session.execute("device.add", &add).unwrap_or_else(|e| panic!("{e}"));
    run(&mut session, "track.freeze", track);
    assert_eq!(finish(&mut session, &folder), (1, vec![]));
    let before = heard(&mut session, &mut renderer);
    let devices = session.project().channel_of_track(track).map_or(0, |c| c.devices.len());
    let silent = json!({ "track": track.0, "device": devices - 1, "param": "gain", "value": -60.0 });
    assert!(session.execute("device.setParam", &silent).is_err());
    assert!(plays_file(&session, track));
    assert_eq!(look(&mut session, &folder), Vec::<String>::new());
    let after = heard(&mut session, &mut renderer);
    let off = before.iter().zip(&after).fold(0.0f32, |most, (a, b)| most.max((a - b).abs()));
    assert!(off < 1e-4, "{off}");
}

#[test]
fn a_changed_setting_for_tones_takes_the_file_out_until_it_is_rendered_with_it() {
    let folder = Folder::new("tones");
    let (mut session, track, _renderer) = playing();
    run(&mut session, "track.freeze", track);
    assert_eq!(finish(&mut session, &folder).0, 1);
    session.set_implicit_tones(!session.implicit_tones());
    look(&mut session, &folder);
    assert!(!plays_file(&session, track));
    assert_eq!(finish(&mut session, &folder).0, 1);
    assert!(plays_file(&session, track));
}

#[test]
fn a_new_engine_plays_the_files_the_old_one_played_and_an_unfrozen_track_keeps_none() {
    let folder = Folder::new("engine");
    let (mut session, track, _old) = playing();
    run(&mut session, "track.freeze", track);
    assert_eq!(finish(&mut session, &folder).0, 1);
    let mut renderer =
        Renderer::stopped(session.project(), session.audio(), SR, crate::devices()).unwrap_or_else(|e| panic!("{e}"));
    session.attach_player(Player::new(renderer.controller(), None));
    assert!(!session.freezes.changed(), "sent with the attach");
    assert!(plays_file(&session, track));
    run(&mut session, "track.unfreeze", track);
    assert!(!plays_file(&session, track));
    look(&mut session, &folder);
    assert!(session.freezes.playing.is_empty(), "its memory is free");
}

/// What an export of `track` alone at `rate` writes.
fn exported(session: &mut Session, folder: &Folder, track: TrackId, rate: u32) -> Vec<f32> {
    let path = folder.0.join("export.wav");
    let params = json!({ "path": path, "source": track.0, "sampleRate": rate, "overwrite": true });
    session.execute("project.export", &params).unwrap_or_else(|e| panic!("{e}"));
    let mut samples = Vec::new();
    suhina_media::write::read_float_wav(&path, &mut |part| {
        samples.extend_from_slice(part);
        true
    })
    .unwrap_or_else(|e| panic!("{e}"));
    samples
}

/// Puts silence in place of every file in the cache, so that a render that plays one is told from
/// one that plays the track live.
fn silence_the_cache(folder: &Folder) {
    for file in std::fs::read_dir(folder.0.join("freeze")).unwrap_or_else(|e| panic!("{e}")).flatten() {
        let mut writer =
            suhina_media::write::FloatWavWriter::create(&file.path(), SR).unwrap_or_else(|e| panic!("{e}"));
        writer.write(&[0.0; 512]).unwrap_or_else(|e| panic!("{e}"));
        writer.finish().unwrap_or_else(|e| panic!("{e}"));
    }
}

fn sounds(samples: &[f32]) -> bool {
    samples.iter().any(|s| s.abs() > 0.01)
}

#[test]
fn an_export_of_a_frozen_track_sounds_as_the_live_one() {
    let folder = Folder::new("export");
    let (mut session, track) = session();
    std::fs::create_dir_all(&folder.0).unwrap();
    session.set_implicit_tones(true);
    let live = exported(&mut session, &folder, track, SR);
    assert!(sounds(&live));
    run(&mut session, "track.freeze", track);
    assert_eq!(finish(&mut session, &folder), (1, vec![]));
    let file = exported(&mut session, &folder, track, SR);
    assert_eq!(live.len(), file.len());
    let off = live.iter().zip(&file).fold(0.0f32, |most, (a, b)| most.max((a - b).abs()));
    assert!(off < 1e-4, "{off}");
}

#[test]
fn an_export_plays_the_file_only_while_it_is_the_tracks() {
    let folder = Folder::new("export-file");
    let (mut session, track) = session();
    session.set_implicit_tones(true);
    run(&mut session, "track.freeze", track);
    assert_eq!(finish(&mut session, &folder), (1, vec![]));
    silence_the_cache(&folder);

    // Opened where nothing plays it: the file comes from the cache.
    let mut opened = Session::new(session.project().clone());
    opened.set_implicit_tones(true);
    assert!(sounds(&exported(&mut opened, &folder, track, SR)), "no settings folder, no files");
    opened.set_freeze_folder(&folder.0);
    assert!(!sounds(&exported(&mut opened, &folder, track, SR)), "the file plays");
    let other = opened.project().tracks.iter().find(|t| t.content.notes && t.id != track).map(|t| t.id).unwrap();
    assert!(sounds(&exported(&mut opened, &folder, other, SR)), "another track plays live");
    assert!(sounds(&exported(&mut opened, &folder, track, 44_100)), "no file at that rate");
    run(&mut opened, "track.unfreeze", track);
    assert!(sounds(&exported(&mut opened, &folder, track, SR)), "unfrozen");
    run(&mut opened, "track.freeze", track);
    opened.execute("transport.setTempo", &json!({ "bpm": 97.0 })).unwrap();
    assert!(sounds(&exported(&mut opened, &folder, track, SR)), "another tempo");
    opened.execute("edit.undo", &json!({})).unwrap();
    assert!(!sounds(&exported(&mut opened, &folder, track, SR)));

    // A file that cannot be read whole.
    for file in std::fs::read_dir(folder.0.join("freeze")).unwrap().flatten() {
        std::fs::write(file.path(), b"RIFF").unwrap();
    }
    assert!(sounds(&exported(&mut opened, &folder, track, SR)), "a damaged file");
}

/// A project opened from disk finds its frozen tracks' files in the cache beside the file library,
/// as the window and the MCP server render them, with no frame run first: `suhina-cli render`
/// plays the files the app wrote (`docs/spec/track-freeze.md` › The cache).
#[test]
fn a_project_opened_from_disk_plays_the_files_beside_its_library() {
    let folder = Folder::new("opened");
    let (mut session, track) = session();
    session.set_implicit_tones(true);
    run(&mut session, "track.freeze", track);
    assert_eq!(finish(&mut session, &folder), (1, vec![]));
    silence_the_cache(&folder);
    let path = folder.0.join("song.suhina");
    session.execute("project.save", &json!({ "path": path })).unwrap_or_else(|e| panic!("{e}"));

    for library in [Some(folder.0.clone()), None] {
        let mut projects = crate::Projects::new();
        projects.set_file_library(suhina_library::Library::new(library.clone()));
        let options = crate::OpenOptions { audio: false };
        let (mut opened, _) = projects.open_path(&path, options).unwrap_or_else(|e| panic!("{e}"));
        opened.set_implicit_tones(true);
        let heard = sounds(&exported(&mut opened, &folder, track, SR));
        assert_eq!(heard, library.is_none(), "library: {library:?}");
    }
}

#[test]
fn the_setting_for_tones_keeps_a_file_from_an_export_only_without_an_instrument() {
    for instrument in [false, true] {
        let folder = Folder::new(if instrument { "tones-instrument" } else { "tones" });
        let (mut session, track) = session();
        if instrument {
            let params = json!({ "track": track.0, "id": "fm-synth" });
            session.execute("device.add", &params).unwrap();
        }
        session.set_implicit_tones(false);
        run(&mut session, "track.freeze", track);
        assert_eq!(finish(&mut session, &folder), (1, vec![]));
        silence_the_cache(&folder);
        // As `suhina-cli render`, which plays the tones whatever the app's setting is.
        let mut opened = Session::new(session.project().clone());
        opened.set_implicit_tones(true);
        opened.set_freeze_folder(&folder.0);
        let heard = sounds(&exported(&mut opened, &folder, track, SR));
        assert_eq!(heard, !instrument, "instrument: {instrument}");
    }
}

/// The open projects' cleanup waits for a limit and until it is known which files are used, and
/// runs once for each reason.
#[test]
fn the_cleanup_keeps_what_the_open_projects_use() {
    let folder = Folder::new("cleanup");
    let mut projects = crate::Projects::new();
    let (session, track) = session();
    let id = projects.add(session, None).unwrap();
    let clean = |projects: &mut crate::Projects| projects.freeze_cleanup(&folder.0).map(|clean| clean());
    assert_eq!(clean(&mut projects), None, "no limit is set");
    projects.set_freeze_limit(Some(0));
    assert_eq!(clean(&mut projects), Some(0), "no files yet");
    assert_eq!(clean(&mut projects), None, "once");

    run(projects.get_mut(id).unwrap(), "track.freeze", track);
    assert_eq!(finish(projects.get_mut(id).unwrap(), &folder), (1, vec![]));
    assert_eq!(clean(&mut projects), Some(0), "a file was written, and it is used");
    assert_eq!((clean(&mut projects), folder.files()), (None, 1));

    // Another project whose frozen track was not looked at yet: its file is not known.
    let (mut other, track) = self::session();
    run(&mut other, "track.freeze", track);
    let other = projects.add(other, None).unwrap();
    projects.set_freeze_limit(Some(1));
    assert_eq!(clean(&mut projects), None);
    run(projects.get_mut(other).unwrap(), "track.unfreeze", track);
    run(projects.get_mut(id).unwrap(), "track.unfreeze", track);
    assert_eq!((clean(&mut projects), folder.files()), (Some(1), 0), "put off, not dropped");
}
