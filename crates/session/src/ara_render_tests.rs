// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use suhina_model::{ArrangementLane, ClipContent};
#[test]
fn ara_cache_requires_an_exact_signal_match_but_not_the_destination() {
    let env = Arc::new(PluginEnv::new(Default::default(), PathBuf::from("host")));
    let mut audio = AudioPool::new();
    audio
        .files
        .insert("voice".into(), Arc::new(AudioData { sample_rate: 48000, channels: 2, samples: vec![0.1, 0.2] }));
    let job = || AraRenderJob {
        project: Project::default(),
        audio: audio.clone(),
        env: env.clone(),
        key: 1,
        reader: None,
        volatile_component: false,
        stamp: None,
        hidden: vec![],
        state: Default::default(),
        settings: vec![(3, 0.2)],
        rate: 48000,
        folder: PathBuf::new(),
        track: TrackId(1),
        clip: Clip::new(ContentId(1), 0.0, 1.0),
        host: DeviceId(1),
        next: String::new(),
    };
    let original = job();
    let mut other = job();
    other.next = "Melodyne".into();
    assert!(original.same_input(&other));
    other.stamp = Some((1, 1, 1));
    assert!(!original.same_input(&other));
    other.stamp = None;
    other.state.data.push(1);
    assert!(!original.same_input(&other));
    let mut stable = job();
    stable.state.data = suhina_plugins::protocol::wrap_ara_state(vec![1, 2], Some(("id".into(), vec![8])));
    let mut repeated = job();
    repeated.state.data = suhina_plugins::protocol::wrap_ara_state(vec![1, 3], Some(("id".into(), vec![8])));
    assert!(!stable.same_input(&repeated));
    repeated.volatile_component = true;
    assert!(stable.same_input(&repeated));
    repeated.hidden = vec![(3, 5)];
    assert!(!stable.same_input(&repeated));
    repeated.hidden.clear();
    repeated.state.data = suhina_plugins::protocol::wrap_ara_state(vec![1, 3], Some(("id".into(), vec![9])));
    assert!(!stable.same_input(&repeated));
    let mut other = job();
    other.settings[0].1 = 0.7;
    assert!(!original.same_input(&other));
    let mut other = job();
    other.project.transport.tempo_bpm += 1.0;
    assert!(!original.same_input(&other));
    let mut other = job();
    other.clip.start += 1.0;
    assert!(!original.same_input(&other));
    let mut other = job();
    other
        .audio
        .files
        .insert("voice".into(), Arc::new(AudioData { sample_rate: 48000, channels: 2, samples: vec![0.4, 0.1] }));
    assert!(!original.same_input(&other));
}

#[test]
fn intermediate_replaces_only_the_selected_source_and_preserves_mix_settings() {
    let mut p = Project::default();
    let mut clip = Clip::new(ContentId(1), 4.0, 1.0);
    clip.id = ClipId(1);
    clip.audio.gain = 0.25;
    clip.fade_in = 0.1;
    clip.offset = 2.0;
    let mut other = clip.clone();
    other.id = ClipId(2);
    other.start = 8.0;
    let track = TrackId(1);
    p.arrangement.lanes.push(ArrangementLane {
        track: Some(track),
        clips: vec![clip.clone(), other.clone()],
        ..Default::default()
    });
    p.contents.push(ClipContent {
        linked: true,
        id: clip.content,
        name: "Vocal".into(),
        length: 4.0,
        lanes: Default::default(),
        extensions: Default::default(),
        scale: None,
    });
    let mut session = Session::new(p);
    let path = std::env::temp_dir().join("ara-render-test.wav");
    let make = || AraRender {
        track,
        clip: clip.clone(),
        host: DeviceId(7),
        next: "next".into(),
        path: path.clone(),
        data: AudioData { sample_rate: 48000, channels: 2, samples: vec![0.5; 48000] },
        snapshot: None,
    };
    assert!(make().install(&mut session, &[(track, 1)], Some("next")).is_err());
    make().install(&mut session, &[(track, 0)], Some("next")).unwrap();
    let edited = session.project.clip(clip.id).unwrap();
    assert_ne!(edited.content, clip.content);
    assert_eq!(edited.offset, 0.0);
    assert_eq!(edited.audio.gain, 0.25);
    assert_eq!(edited.fade_in, 0.1);
    assert_eq!(session.project.clip(other.id), Some(&other));
    let layout = crate::ara::Layout::of(&session.project, session.audio(), track, 0);
    assert!(layout.has_region("clip-1"));
    assert_eq!(session.audio().files[&path.display().to_string()].samples[0], 0.5);
}

#[test]
fn refresh_preserves_downstream_edits_and_survives_reopen_and_undo() {
    use suhina_model::{Device, DeviceKind};
    use suhina_test_support::ProjectBuilder;
    let mut p = ProjectBuilder::new()
        .audio_track(1, "Vocal")
        .audio(1, "Take", 4.0, AudioRegion::new("take.wav"))
        .clip(1, Clip::new(ContentId(1), 0.0, 4.0))
        .build();
    let track = TrackId(1);
    let channel = p.tracks[0].channel.unwrap();
    for name in ["Tune", "Pitch", "Time"] {
        let mut d = Device::new(name, DeviceKind::Vst3 { id: name.to_string() });
        d.clip_host = true;
        p.channel_mut(channel).unwrap().devices.push(d);
    }
    p.assign_ids().unwrap();
    let devices = &p.channel_of_track(track).unwrap().devices;
    let hosts = [devices[0].id, devices[1].id, devices[2].id];
    let id = p.arrangement.lanes[0].clips[0].id;
    p.clip_mut(id).unwrap().ara = Some(hosts[0]);
    let mut s = Session::new(p);
    let data = |v| AudioData { sample_rate: 48000, channels: 2, samples: vec![v; 192000] };
    s.add_audio("take.wav".into(), data(0.1));
    let mut duplicate = s.project.clone();
    let channel = duplicate.channel_mut(channel).unwrap();
    channel.devices.push(channel.devices[0].clone());
    assert!(crate::clip_ara::check_unique_hosts(&s.project, &duplicate).is_err());
    assert!(crate::clip_ara::check_unique_hosts(&duplicate, &duplicate).is_ok());
    assert_eq!(s.ara_tabs(track, id).len(), 3);
    assert_eq!(s.ara_chain(track, id).len(), 1);
    assert_eq!(s.ara_target(track, ClipId::NONE, 0), Some(id));
    assert_eq!(s.ara_target(track, id, 1), None);
    let render = |s: &mut Session, host: DeviceId, n: u32| {
        let clip = s.project.clip(id).unwrap().clone();
        let path = std::env::temp_dir().join(format!("ara-stage-{n}.wav"));
        s.pending_ara_render = Some(AraRender {
            track,
            clip,
            next: String::new(),
            host,
            path,
            data: data(n as f32 / 10.0),
            snapshot: None,
        });
        s.execute("clip.setAra", &serde_json::json!({"clips":[{"clip":id.0}],"on":true})).unwrap();
    };
    render(&mut s, hosts[0], 2);
    s.project.clip_mut(id).unwrap().ara = Some(hosts[1]);
    render(&mut s, hosts[1], 3);
    s.project.clip_mut(id).unwrap().ara = Some(hosts[2]);
    assert_eq!(s.ara_target(track, id, 0), Some(id));
    assert_eq!(s.ara_target(track, id, 2), Some(id));
    assert_eq!(s.ara_tabs(track, id), s.ara_chain(track, id));
    let before = s.project.clone();
    let document =
        |s: &Session, i| crate::ara::Layout::of(&s.project, s.audio(), track, i).document(s.audio()).unwrap().0;
    let mid = document(&s, 1);
    let last = document(&s, 2);
    render(&mut s, hosts[0], 4);
    let now = document(&s, 1);
    assert_eq!(mid.sources[0].id, now.sources[0].id);
    assert_ne!(mid.sources[0].name, now.sources[0].name);
    assert_eq!(mid.regions, now.regions);
    assert_eq!(document(&s, 2).sources[0].name, last.sources[0].name);
    assert_eq!(
        s.ara_chain(track, id),
        vec![(0, "Tune".into(), false), (1, "Pitch".into(), true), (2, "Time".into(), false)]
    );
    let saved = suhina_project_file::to_json(&s.project);
    let reopened = suhina_project_file::from_json(&saved).unwrap();
    assert_eq!(reopened, s.project);
    assert_eq!(reopened.clip_host_of(track, reopened.clip(id).unwrap()), Some(2));
    s.execute("edit.undo", &serde_json::json!({})).unwrap();
    assert_eq!(s.project, before);
    s.execute("device.remove", &serde_json::json!({"track":track.0,"device":0})).unwrap();
    assert_eq!(s.project.clip(id).unwrap().content, before.clip(id).unwrap().content);
    assert_eq!(s.project.clip(id).unwrap().audio.ara_stages.len(), 1);
    assert_eq!(s.ara_tabs(track, id).len(), 2);
    s.execute("edit.undo", &serde_json::json!({})).unwrap();
    assert_eq!(s.project, before);
}

#[test]
fn offline_editor_gets_continuous_absolute_transport() {
    let mut project = Project::default();
    assert_eq!(stage_frames(&project), STAGE_FRAMES);
    for block in [STAGE_FRAMES, ENGINE_FRAMES] {
        let stamps = events(&project, 48000, 96000, block + 1, block);
        assert_eq!(stamps.len(), 8);
        assert_eq!(stamps[0], Event::transport(true, 96000));
        assert_eq!(stamps[4], Event { frame: block, ..Event::transport(true, 96000 + u64::from(block)) });
    }
    project
        .transport
        .time_signature_changes
        .push(suhina_model::TimeSignatureChange { bar: 2, time_signature: project.transport.time_signature });
    assert_eq!(stage_frames(&project), ENGINE_FRAMES);
}

/// A printed stage starts its WAV at the clip's old play position and loop, so its gain envelope
/// is rebased to content beats from 0 with every loop pass's levels kept.
#[test]
fn a_fresh_stage_rebases_the_gain_envelope_to_the_printed_wav() {
    let mut p = Project::default();
    let mut clip = Clip::new(ContentId(1), 0.0, 2.0);
    clip.id = ClipId(1);
    clip.offset = 2.0;
    clip.audio.gain_envelope = vec![GainPoint::new(2.0, -6.0), GainPoint::new(4.0, -12.0)];
    let track = TrackId(1);
    p.arrangement.lanes.push(ArrangementLane { track: Some(track), clips: vec![clip.clone()], ..Default::default() });
    p.contents.push(ClipContent {
        linked: false,
        id: clip.content,
        name: "Vocal".into(),
        length: 4.0,
        lanes: Default::default(),
        extensions: Default::default(),
        scale: None,
    });
    let mut session = Session::new(p);
    let before = clip.audio.envelope_points();
    let path = std::env::temp_dir().join("ara-envelope-rebase-test.wav");
    AraRender {
        track,
        clip: clip.clone(),
        host: DeviceId(7),
        next: String::new(),
        path,
        data: AudioData { sample_rate: 48000, channels: 2, samples: vec![0.5; 2 * 48000] },
        snapshot: None,
    }
    .install(&mut session, &[(track, 0)], None)
    .unwrap();
    let edited = session.project.clip(clip.id).unwrap();
    assert_eq!((edited.offset, edited.loop_range), (0.0, None));
    let after = edited.audio.envelope_points();
    for t in [0.0, 0.5, 1.0, 1.5, 2.0] {
        let old = envelope_db_at(&before, 2.0 + t);
        let new = envelope_db_at(&after, t);
        assert!((old - new).abs() < 1e-9, "at {t}: {old} vs {new}: {after:?}");
    }
}

/// A render whose project tempo or clip source changed while the worker ran is refused instead
/// of installing audio that no longer matches the project.
#[test]
fn a_stale_render_snapshot_is_refused() {
    use suhina_model::{Device, DeviceKind, LaneData};
    use suhina_test_support::ProjectBuilder;
    let mut p = ProjectBuilder::new()
        .audio_track(1, "Vocal")
        .audio(1, "Take", 4.0, AudioRegion::new("take.wav"))
        .clip(1, Clip::new(ContentId(1), 0.0, 4.0))
        .build();
    let track = TrackId(1);
    let channel = p.tracks[0].channel.unwrap();
    let mut host = Device::new("Tune", DeviceKind::Vst3 { id: "Tune".into() });
    host.clip_host = true;
    p.channel_mut(channel).unwrap().devices.push(host);
    p.assign_ids().unwrap();
    let host_id = p.channel_of_track(track).unwrap().devices[0].id;
    let id = p.arrangement.lanes[0].clips[0].id;
    p.clip_mut(id).unwrap().ara = Some(host_id);
    let mut s = Session::new(p);
    s.add_audio("take.wav".into(), AudioData { sample_rate: 48000, channels: 2, samples: vec![0.1; 4 * 48000] });
    let make = |s: &Session, name: &str| {
        let snapshot = RenderSnapshot {
            project: s.project.clone(),
            audio: s.audio().clone(),
            key: 1,
            stamp: s.plugins.ara_stamp(1),
        };
        AraRender {
            track,
            clip: s.project.clip(id).unwrap().clone(),
            host: host_id,
            next: String::new(),
            path: std::env::temp_dir().join(name),
            data: AudioData { sample_rate: 48000, channels: 2, samples: vec![0.5; 4 * 48000] },
            snapshot: Some(snapshot),
        }
    };
    let tempo = s.project.transport.tempo_bpm;
    let stale_tempo = make(&s, "ara-stale-tempo.wav");
    s.project.transport.tempo_bpm = tempo + 10.0;
    let error = stale_tempo.install(&mut s, &[(track, 0)], None).unwrap_err();
    assert!(error.message().contains("tempo"), "{error}");
    s.project.transport.tempo_bpm = tempo;
    let stale_source = make(&s, "ara-stale-source.wav");
    let lane = s
        .project
        .contents
        .iter_mut()
        .find(|c| c.id == ContentId(1))
        .unwrap()
        .lanes
        .iter_mut()
        .find(|l| matches!(l.data, LaneData::Audio(_)))
        .unwrap();
    if let LaneData::Audio(region) = &mut lane.data {
        region.file = "other.wav".into();
    }
    let error = stale_source.install(&mut s, &[(track, 0)], None).unwrap_err();
    assert!(error.message().contains("source or timing"), "{error}");
}

/// Deleting or removing a host scrubs its printed stages; a downstream stage keeps its source
/// identity because the surviving printed content is marked as a render.
#[test]
fn removing_a_host_scrubs_its_stages_and_keeps_downstream_source_identity() {
    use suhina_model::{Device, DeviceKind};
    use suhina_test_support::ProjectBuilder;
    let setup = || {
        let mut p = ProjectBuilder::new()
            .audio_track(1, "Vocal")
            .audio(1, "Take", 4.0, AudioRegion::new("take.wav"))
            .clip(1, Clip::new(ContentId(1), 0.0, 4.0))
            .build();
        let channel = p.tracks[0].channel.unwrap();
        for name in ["Tune", "Pitch"] {
            let mut d = Device::new(name, DeviceKind::Vst3 { id: name.into() });
            d.clip_host = true;
            p.channel_mut(channel).unwrap().devices.push(d);
        }
        p.assign_ids().unwrap();
        let devices = &p.channel_of_track(TrackId(1)).unwrap().devices;
        let hosts = [devices[0].id, devices[1].id];
        let id = p.arrangement.lanes[0].clips[0].id;
        let mut s = Session::new(p);
        s.add_audio("take.wav".into(), AudioData { sample_rate: 48000, channels: 2, samples: vec![0.1; 4 * 48000] });
        (s, hosts, id)
    };
    let render = |s: &mut Session, id: ClipId, host: DeviceId, n: u32| {
        let track = TrackId(1);
        let clip = s.project.clip(id).unwrap().clone();
        s.pending_ara_render = Some(AraRender {
            track,
            clip,
            next: String::new(),
            host,
            path: std::env::temp_dir().join(format!("ara-scrub-{n}.wav")),
            data: AudioData { sample_rate: 48000, channels: 2, samples: vec![0.2; 4 * 48000] },
            snapshot: None,
        });
        s.execute("clip.setAra", &serde_json::json!({"clips":[{"clip":id.0}],"on":true})).unwrap();
    };
    let (mut s, hosts, id) = setup();
    let track = TrackId(1);
    // Stage Tune, then stage Pitch.
    s.project.clip_mut(id).unwrap().ara = Some(hosts[0]);
    render(&mut s, id, hosts[0], 1);
    s.project.clip_mut(id).unwrap().ara = Some(hosts[1]);
    render(&mut s, id, hosts[1], 2);
    assert_eq!(s.project.clip(id).unwrap().audio.ara_stages.len(), 2);
    let before = crate::ara::Layout::of(&s.project, s.audio(), track, 1).document(s.audio()).unwrap().0;
    let source_id = before.sources[0].id.clone();
    s.execute("device.removeMany", &serde_json::json!({"track": 1, "devices": [0]})).unwrap();
    let clip = s.project.clip(id).unwrap();
    assert_eq!(clip.audio.ara_stages.len(), 1);
    assert_eq!(clip.audio.ara_stages[0].host, hosts[1]);
    let after = crate::ara::Layout::of(&s.project, s.audio(), track, 0).document(s.audio()).unwrap().0;
    assert_eq!(after.sources[0].id, source_id, "downstream stage keeps its render identity");

    // Switching a host off and removing it scrubs its stage too; Pitch is no longer stale.
    let (mut s, hosts, id) = setup();
    s.project.clip_mut(id).unwrap().ara = Some(hosts[0]);
    render(&mut s, id, hosts[0], 3);
    s.execute("device.setAra", &serde_json::json!({"track": 1, "device": 0, "on": false})).unwrap();
    let removed = s.project.channel_of_track(track).unwrap().devices.iter().position(|d| d.id == hosts[0]).unwrap();
    s.execute("device.remove", &serde_json::json!({"track": 1, "device": removed})).unwrap();
    assert!(s.project.clip(id).unwrap().audio.ara_stages.is_empty());
}

/// Consolidation renders clips without devices, so a clip with a live ARA editor is refused
/// rather than silently dropping its edits.
#[test]
fn a_live_ara_host_clip_is_not_consolidated_without_its_editor() {
    use suhina_model::{Device, DeviceKind};
    use suhina_test_support::ProjectBuilder;
    let mut p = ProjectBuilder::new()
        .audio_track(1, "Vocal")
        .audio(1, "Take", 4.0, AudioRegion::new("take.wav"))
        .clip(1, Clip::new(ContentId(1), 0.0, 4.0))
        .build();
    let channel = p.tracks[0].channel.unwrap();
    let mut host = Device::new("Tune", DeviceKind::Vst3 { id: "Tune".into() });
    host.clip_host = true;
    p.channel_mut(channel).unwrap().devices.push(host);
    p.assign_ids().unwrap();
    let host_id = p.channel_of_track(TrackId(1)).unwrap().devices[0].id;
    let clip_id = p.arrangement.lanes[0].clips[0].id;
    p.clip_mut(clip_id).unwrap().ara = Some(host_id);
    let mut s = Session::new(p);
    let before = s.project.clone();
    let error = s.execute("clip.consolidate", &serde_json::json!({"track": 1, "start": 0.0, "end": 4.0})).unwrap_err();
    assert!(error.message().contains("live ARA editor"), "{error}");
    assert_eq!(s.project, before, "the project is left unchanged");
}

/// Turning a host off and on again does not make it live beside its own printed stage.
#[test]
fn a_host_with_a_printed_stage_is_not_made_live_again_by_set_ara() {
    use suhina_model::{Device, DeviceKind};
    use suhina_plugins::scan::{Catalog, PluginInfo};
    use suhina_test_support::ProjectBuilder;
    let mut p = ProjectBuilder::new()
        .audio_track(1, "Vocal")
        .audio(1, "Take", 4.0, AudioRegion::new("take.wav"))
        .clip(1, Clip::new(ContentId(1), 0.0, 4.0))
        .build();
    let channel = p.tracks[0].channel.unwrap();
    let id = "00112233445566778899AABBCCDDEEFF";
    let mut host = Device::new("Tune", DeviceKind::Vst3 { id: id.into() });
    host.clip_host = true;
    p.channel_mut(channel).unwrap().devices.push(host);
    p.assign_ids().unwrap();
    let host_id = p.channel_of_track(TrackId(1)).unwrap().devices[0].id;
    let clip_id = p.arrangement.lanes[0].clips[0].id;
    p.clip_mut(clip_id).unwrap().ara = Some(host_id);
    let mut s = Session::new(p);
    let info = PluginInfo {
        path: "Tune.vst3".into(),
        id: id.into(),
        name: "Tune".into(),
        vendor: "Vendor".into(),
        version: "1.0".into(),
        features: vec!["Fx".into()],
        replaces: Vec::new(),
        ara: true,
    };
    let mut catalog = Catalog::new();
    catalog.insert(info.path.clone(), vec![info]);
    s.rack_mut().set_env(Arc::new(PluginEnv::new(catalog, PathBuf::from("no-such-host"))));
    s.add_audio("take.wav".into(), AudioData { sample_rate: 48000, channels: 2, samples: vec![0.1; 4 * 48000] });
    s.pending_ara_render = Some(AraRender {
        track: TrackId(1),
        clip: s.project.clip(clip_id).unwrap().clone(),
        next: String::new(),
        host: host_id,
        path: std::env::temp_dir().join("ara-duplicate-host-test.wav"),
        data: AudioData { sample_rate: 48000, channels: 2, samples: vec![0.2; 4 * 48000] },
        snapshot: None,
    });
    s.execute("clip.setAra", &serde_json::json!({"clips":[{"clip":clip_id.0}],"on":true})).unwrap();
    assert_eq!(s.project.clip(clip_id).unwrap().audio.ara_stages.len(), 1);
    assert_eq!(s.project.clip(clip_id).unwrap().ara, None);
    s.execute("device.setAra", &serde_json::json!({"track": 1, "device": 0, "on": false})).unwrap();
    s.execute("device.setAra", &serde_json::json!({"track": 1, "device": 0, "on": true})).unwrap();
    let clip = s.project.clip(clip_id).unwrap();
    assert_eq!(clip.ara, None, "the printed stage keeps the host, not a duplicate live owner");
    assert!(clip.audio.ara_stages.iter().any(|stage| stage.host == host_id));
    assert_eq!(s.ara_chain(TrackId(1), clip_id).len(), 1, "one entry per host");
}

/// A moved clip with `araEdits: new` drops its stages and live owner; `keep` remaps stage hosts
/// to the destination track's hosts.
#[test]
fn moving_a_clip_remaps_or_strips_its_stages_by_the_ara_edits_choice() {
    use suhina_model::{Device, DeviceKind};
    use suhina_test_support::ProjectBuilder;
    let mut p = ProjectBuilder::new()
        .audio_track(1, "Vocal")
        .audio_track(2, "Double")
        .audio(1, "Take", 4.0, AudioRegion::new("take.wav"))
        .clip(1, Clip::new(ContentId(1), 0.0, 4.0))
        .build();
    let channel = p.tracks[0].channel.unwrap();
    let mut host = Device::new("Tune", DeviceKind::Vst3 { id: "Tune".into() });
    host.clip_host = true;
    p.channel_mut(channel).unwrap().devices.push(host);
    p.assign_ids().unwrap();
    let host_id = p.channel_of_track(TrackId(1)).unwrap().devices[0].id;
    let id = p.arrangement.lanes[0].clips[0].id;
    let mut s = Session::new(p);
    s.add_audio("take.wav".into(), AudioData { sample_rate: 48000, channels: 2, samples: vec![0.1; 4 * 48000] });
    s.pending_ara_render = Some(AraRender {
        track: TrackId(1),
        clip: s.project.clip(id).unwrap().clone(),
        next: String::new(),
        host: host_id,
        path: std::env::temp_dir().join("ara-move-stage-test.wav"),
        data: AudioData { sample_rate: 48000, channels: 2, samples: vec![0.2; 4 * 48000] },
        snapshot: None,
    });
    s.execute("clip.setAra", &serde_json::json!({"clips":[{"clip":id.0}],"on":true})).unwrap();
    let original_content = s.project.clip(id).unwrap().audio.ara_stages[0].input;
    let before = s.project.clone();
    s.execute("clip.moveMany", &serde_json::json!({"clips":[{"clip":id.0}],"beats":0.0,"toTrack":2,"araEdits":"keep"}))
        .unwrap();
    let moved = s.project.clip(id).unwrap();
    assert_eq!(moved.audio.ara_stages.len(), 1);
    let dest_hosts = s.project().channel_of_track(TrackId(2)).unwrap().devices.clone();
    let dest = dest_hosts.iter().find(|d| d.clip_host).expect("destination host added");
    assert_eq!(moved.audio.ara_stages[0].host, dest.id);
    assert_ne!(dest.id, host_id);
    assert_eq!(moved.audio.ara_stages[0].input, original_content);
    // Undo and move with `new`: stages and live owner are stripped and the source is restored.
    s.execute("edit.undo", &serde_json::json!({})).unwrap();
    let restored = s.project.clip(id).unwrap();
    assert_eq!(restored.audio.ara_stages.len(), 1);
    assert_eq!(restored.audio.ara_stages[0].host, host_id);
    assert_eq!(restored.content, before.clip(id).unwrap().content);
    assert!(s.project().channel_of_track(TrackId(2)).unwrap().devices.is_empty());
    s.execute("clip.moveMany", &serde_json::json!({"clips":[{"clip":id.0}],"beats":0.0,"toTrack":2,"araEdits":"new"}))
        .unwrap();
    let moved = s.project.clip(id).unwrap();
    assert!(moved.audio.ara_stages.is_empty());
    assert_eq!(moved.ara, None);
    assert_eq!(moved.content, original_content);
    assert!(s.project().channel_of_track(TrackId(2)).unwrap().devices.is_empty());
}

/// Splitting a looped clip with printed stages cuts the passes to each part and advances the
/// second part's offsets by the time skipped at the cut.
#[test]
fn splitting_a_looped_staged_clip_cuts_each_pass_for_the_parts() {
    let project = Project::default();
    let mut clip = Clip::new(ContentId(1), 0.0, 6.0);
    clip.id = ClipId(1);
    clip.loop_range = Some(suhina_model::LoopRange { start: 0.0, end: 2.0 });
    clip.audio.ara_stages.push(suhina_model::AraStage {
        host: DeviceId(1),
        input: ContentId(1),
        passes: crate::ara::source_passes(&clip, project.transport.tempo_bpm),
        stale: false,
    });
    let (first, second) = crate::editing::split_with(&clip, 3.0, 1.0, &project);
    assert_eq!(first.audio.ara_stages[0].passes.len(), 2);
    assert_eq!(second.audio.ara_stages[0].passes.len(), 2);
    // At 120 bpm, one beat is 0.5 s.
    let expected_first = [[0.0, 2.0, 0.0], [2.0, 1.0, 0.0]];
    let expected_second = [[0.0, 1.0, 0.5], [1.0, 2.0, 0.0]];
    for (got, want) in first.audio.ara_stages[0].passes.iter().zip(expected_first) {
        assert!(
            (got[0] - want[0]).abs() < 1e-9 && (got[1] - want[1]).abs() < 1e-9 && (got[2] - want[2]).abs() < 1e-9,
            "{got:?} vs {want:?}"
        );
    }
    for (got, want) in second.audio.ara_stages[0].passes.iter().zip(expected_second) {
        assert!(
            (got[0] - want[0]).abs() < 1e-9 && (got[1] - want[1]).abs() < 1e-9 && (got[2] - want[2]).abs() < 1e-9,
            "{got:?} vs {want:?}"
        );
    }
}

/// Duplicating a track copies its clips' stage input contents and remaps both the live owner
/// and every printed stage host to the copied track's devices.
#[test]
fn duplicating_a_track_remaps_stage_hosts_and_copies_stage_inputs() {
    use suhina_model::{Device, DeviceKind};
    use suhina_test_support::ProjectBuilder;
    let mut p = ProjectBuilder::new()
        .audio_track(1, "Vocal")
        .audio(1, "Take", 4.0, AudioRegion::new("take.wav"))
        .clip(1, Clip::new(ContentId(1), 0.0, 4.0))
        .build();
    let channel = p.tracks[0].channel.unwrap();
    for name in ["Tune", "Pitch"] {
        let mut d = Device::new(name, DeviceKind::Vst3 { id: name.into() });
        d.clip_host = true;
        p.channel_mut(channel).unwrap().devices.push(d);
    }
    p.assign_ids().unwrap();
    let devices = &p.channel_of_track(TrackId(1)).unwrap().devices;
    let hosts = [devices[0].id, devices[1].id];
    let id = p.arrangement.lanes[0].clips[0].id;
    let mut s = Session::new(p);
    s.add_audio("take.wav".into(), AudioData { sample_rate: 48000, channels: 2, samples: vec![0.1; 4 * 48000] });
    s.pending_ara_render = Some(AraRender {
        track: TrackId(1),
        clip: s.project.clip(id).unwrap().clone(),
        next: String::new(),
        host: hosts[0],
        path: std::env::temp_dir().join("ara-duplicate-track-test.wav"),
        data: AudioData { sample_rate: 48000, channels: 2, samples: vec![0.2; 4 * 48000] },
        snapshot: None,
    });
    s.execute("clip.setAra", &serde_json::json!({"clips":[{"clip":id.0}],"on":true})).unwrap();
    s.project.clip_mut(id).unwrap().ara = Some(hosts[1]);
    s.execute("track.duplicate", &serde_json::json!({"tracks": ["Vocal"]})).unwrap();
    let copy_track = s.project().tracks.iter().find(|t| t.name == "Vocal (2)").unwrap().id;
    let copy_clip =
        s.project().arrangement.lanes.iter().find(|l| l.track == Some(copy_track)).unwrap().clips[0].clone();
    assert_eq!(copy_clip.audio.ara_stages.len(), 1);
    let copy_devices = s.project().channel_of_track(copy_track).unwrap().devices.clone();
    let stage = &copy_clip.audio.ara_stages[0];
    assert_ne!(stage.host, hosts[0]);
    let copied_host = copy_devices.iter().find(|d| d.id == stage.host).expect("stage host mapped to a copy device");
    assert!(copied_host.clip_host && copied_host.name == "Tune");
    let live = copy_clip.ara.expect("live owner mapped");
    let live_device = copy_devices.iter().find(|d| d.id == live).expect("live owner mapped to a copy device");
    assert!(live_device.clip_host && live_device.name == "Pitch");
    let original = s.project().clip(id).unwrap();
    assert_ne!(stage.input, original.audio.ara_stages[0].input);
    assert!(s.project().content(stage.input).is_some(), "stage input content copied");
    // The copy's other content is its own too.
    assert!(
        s.project()
            .arrangement
            .lanes
            .iter()
            .find(|l| l.track == Some(copy_track))
            .unwrap()
            .clips
            .iter()
            .all(|c| c.id != id)
    );
}
