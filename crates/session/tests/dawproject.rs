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
    assert!(by_extension.is_file());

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
    // plug-in does. A host that decides a track's kind from the role only imports notes on
    // instrument tracks, so the role must be right.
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
    let found = suhina_media::locate(&region.file, region.absolute_file.as_deref(), &dir, &trusted)
        .unwrap_or_else(|| panic!("{region:?} is not read with the session's vouched files"));
    assert_eq!(
        Some(found.to_string_lossy().into_owned()),
        region.absolute_file,
        "the extracted entry, not the same-named file beside the package"
    );
    let _clean = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_unknown_suffix_keeps_the_suhina_default() {
    let dir = folder("suffix");
    let mut session = Session::new(blank_project());
    let saved = session
        .execute("project.save", &json!({ "path": dir.join("Song.v2").display().to_string() }))
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(saved["format"].as_str(), Some("suhina"));
    assert!(dir.join("Song.v2.suhina").is_file(), "{:?}", saved);
    assert!(session.execute("project.save", &json!({ "format": "wat" })).is_err());
    let _clean = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_dawproject_export_does_not_embed_audio_the_session_does_not_trust() {
    use suhina_model::{
        AudioRegion, Channel, ChannelId, ChannelRole, Clip, ClipContent, ContentId, ContentKinds, ContentLane,
        LaneData, Project, Track, TrackId,
    };

    let dir = folder("untrusted");
    let outside = dir.join("outside").join("secret.bin");
    std::fs::create_dir_all(outside.parent().unwrap()).unwrap();
    std::fs::write(&outside, b"SECRET AUDIO BYTES").unwrap();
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
                file: outside.display().to_string(),
                absolute_file: Some(outside.display().to_string()),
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
    let mut session = Session::new(project);
    let saved = session
        .execute("project.save", &json!({ "path": dir.join("Out").display().to_string(), "format": "dawproject" }))
        .unwrap_or_else(|e| panic!("{e}"));
    let warnings = saved["warnings"].as_array().unwrap();
    assert!(warnings.iter().any(|warning| warning.as_str().is_some_and(|w| w.contains("not trusted"))), "{warnings:?}");
    let file = dir.join("Out.dawproject");
    let mut archive = zip::ZipArchive::new(std::fs::File::open(&file).unwrap()).unwrap();
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).unwrap();
        let name = entry.name().unwrap_or_default().to_string();
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut entry, &mut bytes).unwrap();
        assert!(!name.starts_with("audio/"), "an untrusted file was embedded: {name}");
        assert!(!bytes.windows(6).any(|window| window == b"SECRET"), "{name} holds the secret");
    }
    let _clean = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_import_with_audio_off_trusts_its_extracted_media() {
    use suhina_library::Library;
    use suhina_model::{
        AudioRegion, Channel, ChannelId, ChannelRole, Clip, ClipContent, ContentId, ContentKinds, ContentLane,
        LaneData, Project, Track, TrackId,
    };

    let dir = folder("audio-off");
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
    let file = dir.join("Imported.dawproject");
    suhina_dawproject::write_file(&file, &project, Some(&dir)).unwrap_or_else(|e| panic!("{e}"));

    // A CLI or MCP frontend opens without decoding audio; the extracted files are still its own.
    let mut projects = suhina_session::Projects::new();
    let (session, warnings) = projects.open_path(&file, suhina_session::OpenOptions { audio: false }).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    assert!(!session.imported_media().is_empty());
    for media in session.imported_media() {
        assert!(session.trusted().files.contains(media), "{} is not trusted: {:?}", media.display(), session.trusted());
    }
    let mut library = Library::new(Some(dir.join("settings")));
    suhina_session::keep_saved_trust(&mut library, &session);
    for media in session.imported_media() {
        assert!(library.trusted_audio().contains(media), "{} was not kept", media.display());
    }
    let _clean = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_dawproject_copy_embeds_the_audio_playback_decoded() {
    use suhina_model::{
        AudioRegion, Channel, ChannelId, ChannelRole, Clip, ClipContent, ContentId, ContentKinds, ContentLane,
        LaneData, Project, Track, TrackId,
    };

    let dir = folder("decode-origin");
    let origin = dir.join("origin.wav");
    let decoy = dir.join("decoy.wav");
    std::fs::write(&origin, b"ORIGIN").unwrap();
    std::fs::write(&decoy, b"DECOY").unwrap();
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
                absolute_file: Some(decoy.display().to_string()),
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
    let mut session = Session::new(project);
    session.set_audio_found(
        suhina_engine::AudioPool::new(),
        std::collections::HashMap::from([("loop.wav".to_string(), origin)]),
    );
    session
        .execute("project.save", &json!({ "path": dir.join("Out").display().to_string(), "format": "dawproject" }))
        .unwrap_or_else(|e| panic!("{e}"));
    let file = dir.join("Out.dawproject");
    let mut archive = zip::ZipArchive::new(std::fs::File::open(&file).unwrap()).unwrap();
    let mut found = None;
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).unwrap();
        if entry.name().unwrap_or_default().starts_with("audio/") {
            let mut bytes = Vec::new();
            std::io::Read::read_to_end(&mut entry, &mut bytes).unwrap();
            found = Some(bytes);
        }
    }
    assert_eq!(found.as_deref(), Some(b"ORIGIN".as_slice()), "the decoded origin is embedded, not the decoy");
    let _clean = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_native_save_copies_imported_media_beside_it() {
    use suhina_model::{
        AudioRegion, Channel, ChannelId, ChannelRole, Clip, ClipContent, ContentId, ContentKinds, ContentLane,
        LaneData, Project, Track, TrackId,
    };

    use suhina_test_support::{WavFormat, write_wav};

    let root = folder("collected-media");
    let package = root.join("package");
    std::fs::create_dir_all(&package).unwrap();
    let wav = root.join("loop.wav");
    write_wav(&wav, 8000, 1, WavFormat::Int16, &[8000.0 / 32767.0; 4000]);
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
    let source = package.join("Song.dawproject");
    suhina_dawproject::write_file(&source, &project, Some(&root)).unwrap_or_else(|e| panic!("{e}"));

    let (mut session, warnings) = Session::open(&source).unwrap_or_else(|e| panic!("{e}"));
    assert!(warnings.is_empty(), "{warnings:?}");
    let imported = session.imported_media().to_vec();
    assert!(!imported.is_empty());
    let saved = root.join("saved").join("Song.suhina");
    session.save(&saved, false).unwrap_or_else(|e| panic!("{e}"));

    // Neither the cache nor the original package's source remains; the saved project stands.
    for media in &imported {
        let _ = std::fs::remove_file(media);
    }
    let _ = std::fs::remove_file(&wav);
    let _ = std::fs::remove_dir_all(&package);
    let (reopened, warnings) = Session::open(&saved).unwrap_or_else(|e| panic!("{e}"));
    assert!(warnings.is_empty(), "{warnings:?}");
    let folder = saved.parent().unwrap();
    assert!(
        suhina_media::missing_audio(reopened.project(), folder).is_empty(),
        "the collected audio is found: {:?}",
        suhina_media::missing_audio(reopened.project(), folder)
    );
    assert!(folder.join("Samples").join("Collected").is_dir());
    let _clean = std::fs::remove_dir_all(&root);
}

#[test]
fn a_package_without_scenes_gets_the_blank_launcher() {
    let dir = folder("no-scenes");
    let file = dir.join("Arrangement.dawproject");
    let xml = br#"<Project version="1.0"><Application name="A" version="1"/><Structure><Track contentType="notes" id="t1" name="T"><Channel id="c1"><Devices/><Volume unit="linear" value="1"/></Channel></Track></Structure></Project>"#;
    let mut writer = zip::ZipWriter::new(std::fs::File::create(&file).unwrap());
    writer.start_file("project.xml", zip::write::SimpleFileOptions::default()).unwrap();
    std::io::Write::write_all(&mut writer, xml).unwrap();
    writer.finish().unwrap();
    let (session, warnings) = Session::open(&file).unwrap_or_else(|e| panic!("{e}"));
    assert!(warnings.is_empty(), "{warnings:?}");
    assert!(!session.project().launcher.scenes.is_empty(), "the blank launcher's scenes");
    assert!(!session.project().launcher.columns.is_empty(), "a column for the track");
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
    // With no path, the project's own name changes extension rather than gaining a second one.
    let saved = session.execute("project.save", &json!({ "format": "dawproject" })).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(saved["path"].as_str(), Some(dir.join("Own.dawproject").display().to_string().as_str()));
    // The session still belongs to its .suhina file and has no unsaved changes.
    assert_eq!(session.source(), Some(own.as_path()));
    assert!(!session.has_unsaved_changes());
    let _clean = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_external_reference_is_found_beside_the_package_and_not_outside_it() {
    use suhina_model::{
        AudioRegion, Channel, ChannelId, ChannelRole, Clip, ClipContent, ContentId, ContentKinds, ContentLane,
        LaneData, Project, Track, TrackId,
    };

    let dir = folder("external");
    let outside = dir.join("outside.wav");
    std::fs::write(&outside, b"not read").unwrap();
    let package_dir = dir.join("package");
    std::fs::create_dir_all(&package_dir).unwrap();
    let region = |file: &str| {
        LaneData::Audio(AudioRegion {
            file: file.into(),
            absolute_file: None,
            sample_rate: Some(48_000),
            channels: Some(2),
            duration_seconds: Some(1.0),
            stream: None,
        })
    };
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
    let mut clips = Vec::new();
    let elsewhere = dir.join("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    let absolute = elsewhere.join("trusted.wav");
    let absolute_name = absolute.display().to_string();
    for (id, file) in [(1, "beside.wav"), (2, "../outside.wav"), (3, absolute_name.as_str())] {
        project.contents.push(ClipContent {
            id: ContentId(id),
            name: file.into(),
            length: 2.0,
            lanes: vec![ContentLane { target: None, data: region(file) }].into(),
            extensions: Default::default(),
            scale: None,
            linked: false,
        });
        clips.push(Clip::new(ContentId(id), 0.0, 2.0));
    }
    project.arrangement.lanes.push(suhina_model::ArrangementLane {
        id: Default::default(),
        name: String::new(),
        track: Some(TrackId(1)),
        clips,
    });
    // Neither file is there when the package is written, so both stay external references.
    let file = package_dir.join("Out.dawproject");
    suhina_dawproject::write_file(&file, &project, Some(&package_dir)).unwrap_or_else(|e| panic!("{e}"));
    std::fs::write(package_dir.join("beside.wav"), b"not read").unwrap();
    std::fs::write(&absolute, b"not read").unwrap();

    let (mut opened, _) = Session::open(&file).unwrap_or_else(|e| panic!("{e}"));
    let missing = |session: &Session| -> Vec<String> { session.missing_files().into_iter().map(|m| m.file).collect() };
    assert_eq!(
        missing(&opened),
        vec!["../outside.wav".to_string(), absolute_name.clone()],
        "only the files outside the package, none of them trusted, are missing"
    );
    // The person trusts the absolute file: it is found, and the one with parent steps still is not.
    opened.set_trusted(suhina_media::Trusted { files: [absolute].into(), ..Default::default() });
    assert_eq!(missing(&opened), vec!["../outside.wav".to_string()]);
    let _clean = std::fs::remove_dir_all(&dir);
}
