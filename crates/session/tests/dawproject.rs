// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Opening a DAWproject file and saving a copy as one.

#![allow(clippy::unwrap_used, clippy::panic)] // test helpers outside test functions

use serde_json::json;
use suhina_session::{Session, blank_project};

fn folder(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("suhina-dawproject-session-{name}-{}", std::process::id()));
    let _fresh = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn a_dawproject_file_opens_and_a_copy_saves_as_one() {
    let dir = folder("open-save");
    let mut session = Session::new(blank_project());
    session.execute("clip.create", &json!({ "track": "1 MIDI", "scene": 0 })).unwrap_or_else(|e| panic!("{e}"));
    let file = dir.join("Song.dawproject");
    suhina_dawproject::write_file(&file, session.project(), Some(&dir)).unwrap_or_else(|e| panic!("{e}"));

    let (opened, warnings) = Session::open(&file).unwrap_or_else(|e| panic!("{e}"));
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(opened.project().tracks.len(), session.project().tracks.len());
    assert_eq!(opened.project().transport.tempo_bpm, session.project().transport.tempo_bpm);
    assert_eq!(opened.audio_folder(), Some(dir.as_path()));

    // An explicit format writes a copy and leaves the open project with its own file (none yet).
    let saved = session
        .execute("project.save", &json!({ "path": dir.join("Copy").display().to_string(), "format": "dawproject" }))
        .unwrap_or_else(|e| panic!("{e}"));
    let copy = dir.join("Copy.dawproject");
    assert_eq!(saved["path"].as_str(), Some(copy.display().to_string().as_str()));
    assert_eq!(saved["format"].as_str(), Some("dawproject"));
    assert_eq!(saved["copy"], json!(true));
    assert!(saved["warnings"].is_array());
    assert!(copy.is_file(), "the copy was not written");
    assert_eq!(session.source(), None, "a DAWproject copy is not the project's own file");
    assert!(session.has_unsaved_changes());

    // A path ending in .dawproject picks the format without the parameter.
    let by_extension = dir.join("ByExtension.dawproject");
    let saved = session
        .execute("project.save", &json!({ "path": by_extension.display().to_string() }))
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(saved["format"].as_str(), Some("dawproject"));
    assert_eq!(saved["scenes"], json!(true));
    assert!(by_extension.is_file());

    // A host without a session view gets the arrangement only.
    let no_scenes = dir.join("NoScenes.dawproject");
    let saved = session
        .execute(
            "project.save",
            &json!({ "path": no_scenes.display().to_string(), "format": "dawproject", "scenes": false }),
        )
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(saved["scenes"], json!(false));
    let import = suhina_dawproject::read_file(&no_scenes).unwrap_or_else(|e| panic!("{e}"));
    assert!(import.project.launcher.scenes.is_empty(), "the session view was left out");

    // The copy opens with the same tracks and clip.
    let (copy_session, warnings) = Session::open(&copy).unwrap_or_else(|e| panic!("{e}"));
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(copy_session.project().tracks.len(), session.project().tracks.len());
    assert_eq!(copy_session.project().all_clips().count(), session.project().all_clips().count());

    assert!(session.execute("project.save", &json!({ "format": "wat" })).is_err());
    let _clean = std::fs::remove_dir_all(&dir);
}

#[test]
fn saving_asks_the_installed_plugins_for_the_instrument_role() {
    use suhina_model::{ChannelId, Device, DeviceKind};
    use suhina_plugins::scan::{Catalog, PluginInfo};

    let dir = folder("role");
    let mut project = blank_project();
    project
        .channels
        .iter_mut()
        .find(|c| c.id == ChannelId(1))
        .unwrap()
        .devices
        .push(Device::new("Synth", DeviceKind::Vst3 { id: "00112233445566778899AABBCCDDEEFF".into() }));
    // The device came from an older import and does not say it is an instrument; the installed
    // plug-in does. Cubase only imports notes on instrument tracks, so the role must be right.
    assert!(!project.channels[0].devices[0].instrument);
    let mut session = Session::new(project);
    let mut catalog = Catalog::new();
    let plugin = PluginInfo {
        path: "Synth.vst3".into(),
        id: "00112233445566778899AABBCCDDEEFF".into(),
        name: "Synth".into(),
        vendor: "Vendor".into(),
        version: "1.0".into(),
        features: vec!["Instrument".into(), "Synth".into()],
        replaces: Vec::new(),
        ara: false,
    };
    catalog.insert(plugin.path.clone(), vec![plugin]);
    session.rack_mut().set_env(std::sync::Arc::new(suhina_session::PluginEnv::new(catalog, "no-such-host".into())));

    let file = dir.join("Role.dawproject");
    session
        .execute("project.save", &json!({ "path": file.display().to_string(), "format": "dawproject" }))
        .unwrap_or_else(|e| panic!("{e}"));
    let import = suhina_dawproject::read_file(&file).unwrap_or_else(|e| panic!("{e}"));
    let device = import.project.channels.iter().flat_map(|c| &c.devices).next().unwrap();
    assert!(device.instrument, "the installed instrument's role was written");
    let _clean = std::fs::remove_dir_all(&dir);
}

#[test]
fn embedded_audio_is_vouched_for_by_the_session_and_readable_without_local_trust() {
    use suhina_model::{
        AudioRegion, Channel, ChannelId, ChannelRole, Clip, ClipContent, ContentId, ContentKinds, ContentLane,
        LaneData, Project, Track, TrackId,
    };

    let dir = folder("embedded-audio");
    let wav = dir.join("loop.wav");
    std::fs::write(&wav, b"RIFF....WAVE").unwrap();
    let mut project = Project::default();
    let mut master = Channel::new(ChannelId(1), "Main");
    master.role = ChannelRole::Master;
    project.channels.push(master);
    project.channels.push(Channel::new(ChannelId(2), "Audio"));
    project.tracks.push(Track {
        content: ContentKinds { notes: false, audio: true },
        channel: Some(ChannelId(2)),
        ..Track::new(TrackId(1), "Audio")
    });
    project.contents.push(ClipContent {
        id: ContentId(1),
        name: "Loop".into(),
        length: 2.0,
        lanes: vec![ContentLane {
            target: None,
            data: LaneData::Audio(AudioRegion {
                file: "loop.wav".into(),
                absolute_file: Some(wav.display().to_string()),
                sample_rate: Some(48_000),
                channels: Some(2),
                duration_seconds: Some(1.0),
                stream: None,
            }),
        }]
        .into(),
        extensions: Default::default(),
        scale: None,
        linked: false,
    });
    project.arrangement.lanes.push(suhina_model::ArrangementLane {
        id: Default::default(),
        name: String::new(),
        track: Some(TrackId(1)),
        clips: vec![Clip::new(ContentId(1), 0.0, 2.0)],
    });

    let file = dir.join("Embedded.dawproject");
    suhina_dawproject::write_file(&file, &project, Some(&dir)).unwrap_or_else(|e| panic!("{e}"));
    let (session, warnings) = Session::open(&file).unwrap_or_else(|e| panic!("{e}"));
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(session.imported_media().len(), 1, "the embedded file was extracted and vouched for");

    let region = session
        .project()
        .contents
        .iter()
        .flat_map(|c| &c.lanes)
        .find_map(|l| match &l.data {
            LaneData::Audio(r) => Some(r.clone()),
            _ => None,
        })
        .unwrap();
    // A CLI or MCP session does not trust arbitrary local files, only its vouched ones.
    let trusted = suhina_media::Trusted {
        files: session.imported_media().iter().cloned().collect(),
        ..suhina_media::Trusted::default()
    };
    assert!(
        suhina_media::locate(&region.file, region.absolute_file.as_deref(), &dir, &trusted).is_some(),
        "{region:?} is not read with the session's vouched files"
    );
    let _clean = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_suhina_project_saves_a_dawproject_copy_beside_itself() {
    let dir = folder("suhina-copy");
    let mut session = Session::new(blank_project());
    let own = dir.join("Own.suhina");
    session.execute("project.save", &json!({ "path": own.display().to_string() })).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(session.source(), Some(own.as_path()));

    let saved = session
        .execute("project.save", &json!({ "path": dir.join("Export").display().to_string(), "format": "dawproject" }))
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(saved["path"].as_str(), Some(dir.join("Export.dawproject").display().to_string().as_str()));
    // The session still belongs to its .suhina file and has no unsaved changes.
    assert_eq!(session.source(), Some(own.as_path()));
    assert!(!session.has_unsaved_changes());
    let _clean = std::fs::remove_dir_all(&dir);
}
