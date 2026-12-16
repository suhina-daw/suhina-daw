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
        s.pending_ara_render =
            Some(AraRender { track, clip, next: String::new(), host, path, data: data(n as f32 / 10.0) });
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
