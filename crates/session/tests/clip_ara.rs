// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! A clip's ARA plug-in (#990): `clip.setAra` on a track that has a clip host.
#![allow(clippy::unwrap_used)] // test helpers outside #[test] functions

use serde_json::json;
use suhina_model::*;
use suhina_session::Session;
use suhina_test_support::ProjectBuilder;

use crate::support::run;

/// "Vox": two audio clips and a MIDI clip, its channel's first device a clip host.
fn session() -> Session {
    let mut project = ProjectBuilder::new()
        .audio_track(1, "Vox")
        .audio(1, "Take", 8.0, AudioRegion::new("take.wav"))
        .notes(2, "Riff", 4.0, vec![Note::new(0.0, 1.0, 60, 1.0)])
        .clip(1, Clip::new(ContentId(1), 0.0, 4.0))
        .clip(1, Clip::new(ContentId(1), 4.0, 4.0))
        .clip(1, Clip::new(ContentId(2), 8.0, 4.0))
        .build();
    let channel = project.tracks[0].channel.unwrap();
    let mut host = Device::new("Melodyne", DeviceKind::Vst3 { id: "melodyne".into() });
    host.clip_host = true;
    project.channels.iter_mut().find(|c| c.id == channel).unwrap().devices.insert(0, host);
    Session::new(project)
}

fn flags(session: &Session) -> Vec<bool> {
    session.project().arrangement.lanes[0].clips.iter().map(|c| c.ara.is_some()).collect()
}

#[test]
fn a_clip_plays_through_the_clip_host_and_back_and_a_midi_clip_is_refused() {
    let mut s = session();
    run(&mut s, "clip.setAra", json!({ "clips": [{ "track": 1, "index": 1 }], "on": true })).unwrap();
    assert_eq!(flags(&s), [false, true, false]);
    run(&mut s, "clip.setAra", json!({ "clips": [{ "track": 1, "index": 1 }], "on": false })).unwrap();
    assert_eq!(flags(&s), [false, false, false]);
    run(&mut s, "edit.undo", json!({})).unwrap();
    assert_eq!(flags(&s), [false, true, false], "one undo step");
    let midi = run(&mut s, "clip.setAra", json!({ "clips": [{ "track": 1, "index": 2 }], "on": true }));
    assert!(midi.is_err());
    assert_eq!(flags(&s), [false, true, false], "nothing changed");
    // A copy keeps it.
    let copied = s.project().arrangement.lanes[0].clips[1].clone();
    assert!(copied.ara.is_some());
}

/// A device put before the clip host goes after it: the host stays first, where it plays (#990).
#[test]
fn the_clip_host_stays_first_in_the_chain() {
    let mut s = session();
    run(&mut s, "device.add", json!({ "track": 1, "id": "utility", "position": 0 })).unwrap();
    let channel = s.project().tracks[0].channel.unwrap();
    let devices = &s.project().channels.iter().find(|c| c.id == channel).unwrap().devices;
    assert!(devices[0].clip_host, "{:?}", devices.iter().map(|d| d.name.as_str()).collect::<Vec<_>>());
    assert_eq!(devices[1].name, "Utility");
}

/// A track whose ARA plug-in is an insert in its chain (ADR 0033, amendment) gets a clip host of
/// its own when a clip is edited with it: the insert stays where it is, not bound to the clips.
#[test]
fn editing_a_clip_adds_a_clip_host_beside_an_insert_of_the_same_plug_in() {
    use suhina_plugins::scan::{Catalog, PluginInfo};
    let project = ProjectBuilder::new()
        .audio_track(1, "Vox")
        .audio(1, "Take", 8.0, AudioRegion::new("take.wav"))
        .clip(1, Clip::new(ContentId(1), 0.0, 4.0))
        .build();
    let mut s = Session::new(project);
    let tune = PluginInfo {
        path: "Tune.vst3".into(),
        id: "00112233445566778899AABBCCDDEEFF".into(),
        name: "Tune".into(),
        vendor: "Vendor".into(),
        version: "1.0".into(),
        features: vec!["Fx|Pitch Shift".into()],
        replaces: Vec::new(),
        ara: true,
    };
    let mut catalog = Catalog::new();
    catalog.insert(tune.path.clone(), vec![tune]);
    s.rack_mut().set_env(std::sync::Arc::new(suhina_session::PluginEnv::new(catalog, "no-such-host".into())));
    run(&mut s, "device.add", json!({ "track": 1, "id": "utility" })).unwrap();
    run(&mut s, "device.addPlugin", json!({ "track": 1, "plugin": "Tune" })).unwrap();
    assert_eq!(flags(&s), [false], "an insert binds no clip");
    run(&mut s, "clip.setAra", json!({ "clips": [{ "track": 1, "index": 0 }], "on": true, "plugin": "Tune" })).unwrap();
    assert_eq!(flags(&s), [true]);
    let channel = s.project().tracks[0].channel.unwrap();
    let devices = &s.project().channels.iter().find(|c| c.id == channel).unwrap().devices;
    let chain: Vec<(&str, bool)> = devices.iter().map(|d| (d.name.as_str(), d.clip_host)).collect();
    assert_eq!(chain, [("Tune", true), ("Utility", false), ("Tune", false)]);
}

/// **Edit with** on a clip when the scan did not mark the installed Melodyne as ARA: its VST3
/// is added as the clip host all the same (the host binds it when it loads, or says why it
/// cannot), and keeps the mark through a device edit made before any host has answered; a
/// plug-in of another format is refused, and the refusal changes nothing.
#[test]
fn a_vst3_the_scan_did_not_mark_becomes_the_clip_host() {
    use suhina_plugins::scan::{Catalog, PluginInfo};
    let project = ProjectBuilder::new()
        .audio_track(1, "Vox")
        .audio(1, "Take", 8.0, AudioRegion::new("take.wav"))
        .clip(1, Clip::new(ContentId(1), 0.0, 4.0))
        .build();
    let plugin = |path: &str, id: &str, name: &str| PluginInfo {
        path: path.into(),
        id: id.into(),
        name: name.into(),
        vendor: "Vendor".into(),
        version: "1.0".into(),
        features: vec!["Fx".into()],
        replaces: Vec::new(),
        ara: false,
    };
    let mut catalog = Catalog::new();
    for info in [
        plugin("Melodyne.vst3", "00112233445566778899AABBCCDDEEFF", "Melodyne"),
        plugin("Verb.clap", "com.vendor.verb", "Verb"),
    ] {
        catalog.insert(info.path.clone(), vec![info]);
    }
    let mut s = Session::new(project);
    s.rack_mut().set_env(std::sync::Arc::new(suhina_session::PluginEnv::new(catalog, "no-such-host".into())));
    let (_, melodyne) = s.ara_plugin().unwrap();
    let refused =
        run(&mut s, "clip.setAra", json!({ "clips": [{ "track": 1, "index": 0 }], "on": true, "plugin": "Verb" }));
    assert!(refused.unwrap_err().contains("does not edit clips"));
    assert_eq!(flags(&s), [false], "nothing changed");
    run(&mut s, "clip.setAra", json!({ "clips": [{ "track": 1, "index": 0 }], "on": true, "plugin": melodyne }))
        .unwrap();
    assert_eq!(flags(&s), [true]);
    let channel = s.project().tracks[0].channel.unwrap();
    let devices = &s.project().channels.iter().find(|c| c.id == channel).unwrap().devices;
    assert!(devices[0].clip_host && devices[0].name == "Melodyne");
    // No host has answered (there is none here): a device edit keeps it the clip host.
    run(&mut s, "device.add", json!({ "track": 1, "id": "utility" })).unwrap();
    let devices = &s.project().channels.iter().find(|c| c.id == channel).unwrap().devices;
    assert!(devices[0].clip_host && devices[0].name == "Melodyne", "the mark stays");
    assert_eq!(flags(&s), [true], "the clip still plays through it");
}

/// A catalog of `(file, id, name, ara)` plug-ins, for a session with no host to run them.
fn env_of(plugins: &[(&str, &str, &str, bool)]) -> std::sync::Arc<suhina_session::PluginEnv> {
    use suhina_plugins::scan::{Catalog, PluginInfo};
    let mut catalog = Catalog::new();
    for &(path, id, name, ara) in plugins {
        let info = PluginInfo {
            path: path.into(),
            id: id.into(),
            name: name.into(),
            vendor: "Vendor".into(),
            version: "1.0".into(),
            features: vec!["Fx".into()],
            replaces: Vec::new(),
            ara,
        };
        catalog.insert(info.path.clone(), vec![info]);
    }
    std::sync::Arc::new(suhina_session::PluginEnv::new(catalog, "no-such-host".into()))
}

const TUNE: (&str, &str, &str, bool) = ("Tune.vst3", "00112233445566778899AABBCCDDEEFF", "Tune", true);
const PITCH: (&str, &str, &str, bool) = ("Pitch.vst3", "FFEEDDCCBBAA99887766554433221100", "Pitch", true);
const VERB: (&str, &str, &str, bool) = ("Verb.clap", "com.vendor.verb", "Verb", false);

/// "Vox" with two audio clips of one take and no devices.
fn vox() -> Session {
    Session::new(
        ProjectBuilder::new()
            .audio_track(1, "Vox")
            .audio(1, "Take", 8.0, AudioRegion::new("take.wav"))
            .clip(1, Clip::new(ContentId(1), 0.0, 4.0))
            .clip(1, Clip::new(ContentId(1), 4.0, 4.0))
            .build(),
    )
}

fn chain(s: &Session) -> Vec<(String, bool)> {
    let channel = s.project().tracks[0].channel.unwrap();
    let devices = &s.project().channels.iter().find(|c| c.id == channel).unwrap().devices;
    devices.iter().map(|d| (d.name.clone(), d.clip_host)).collect()
}

/// The names of the plug-ins the clips play through, by `Project::clip_host_of`.
fn hosts(s: &Session) -> Vec<Option<String>> {
    let p = s.project();
    let channel = p.tracks[0].channel.unwrap();
    let devices = &p.channels.iter().find(|c| c.id == channel).unwrap().devices;
    p.arrangement.lanes[0]
        .clips
        .iter()
        .map(|c| p.clip_host_of(TrackId(1), c).map(|at| devices[at].name.clone()))
        .collect()
}

fn named(list: &[Option<&str>]) -> Vec<Option<String>> {
    list.iter().map(|n| n.map(str::to_string)).collect()
}

/// Two clips of one track play through two ARA plug-ins, each its own clip host, both leading the
/// chain (ADR 0033 › Amendment: several ARA plug-ins on a track). A clip moved to the other one
/// uses its host; Stop editing takes it off. Each step is one undo step.
#[test]
fn two_clips_of_one_track_play_through_two_ara_plug_ins() {
    let mut s = vox();
    s.rack_mut().set_env(env_of(&[TUNE, PITCH]));
    run(&mut s, "device.add", json!({ "track": 1, "id": "utility" })).unwrap();
    run(&mut s, "clip.setAra", json!({ "clips": [{ "track": 1, "index": 0 }], "on": true, "plugin": "Tune" })).unwrap();
    run(&mut s, "clip.setAra", json!({ "clips": [{ "track": 1, "index": 1 }], "on": true, "plugin": "Pitch" }))
        .unwrap();
    let both = |names: &[(&str, bool)]| names.iter().map(|(n, h)| (n.to_string(), *h)).collect::<Vec<_>>();
    assert_eq!(chain(&s), both(&[("Tune", true), ("Pitch", true), ("Utility", false)]));
    assert_eq!(hosts(&s), named(&[Some("Tune"), Some("Pitch")]));
    // The second clip to Tune: its host there is used, no third one is added.
    run(&mut s, "clip.setAra", json!({ "clips": [{ "track": 1, "index": 1 }], "on": true, "plugin": "Tune" })).unwrap();
    assert_eq!(chain(&s).len(), 3);
    assert_eq!(hosts(&s), named(&[Some("Tune"), Some("Tune")]));
    run(&mut s, "edit.undo", json!({})).unwrap();
    assert_eq!(hosts(&s), named(&[Some("Tune"), Some("Pitch")]), "one undo step");
    run(&mut s, "clip.setAra", json!({ "clips": [{ "track": 1, "index": 0 }], "on": false })).unwrap();
    assert_eq!(hosts(&s), named(&[None, Some("Pitch")]));
    // Removing a clip host lets its clips play as they are.
    run(&mut s, "device.remove", json!({ "track": 1, "device": 1 })).unwrap();
    assert_eq!(hosts(&s), named(&[None, None]));
}

/// An old track-wide ARA device (bound by its archive, without `clip_host`) keeps every clip it
/// edited when an explicit host is chosen: the same plug-in promotes it, and a different plug-in
/// follows it while the other clips stay in its document.
#[test]
fn a_legacy_archive_host_keeps_its_clips_when_an_explicit_host_is_chosen() {
    let legacy_session = |plugins: &[(&str, &str, &str, bool)]| {
        let mut project = ProjectBuilder::new()
            .audio_track(1, "Vox")
            .audio(1, "Take", 8.0, AudioRegion::new("take.wav"))
            .clip(1, Clip::new(ContentId(1), 0.0, 4.0))
            .clip(1, Clip::new(ContentId(1), 4.0, 4.0))
            .build();
        let channel = project.tracks[0].channel.unwrap();
        let mut legacy = Device::new("Tune", DeviceKind::Vst3 { id: TUNE.1.into() });
        legacy.state = Some(suhina_plugins::protocol::wrap_ara_state(Vec::new(), Some(("doc".into(), vec![1]))).into());
        project.channels.iter_mut().find(|c| c.id == channel).unwrap().devices.push(legacy);
        let mut session = Session::new(project);
        session.rack_mut().set_env(env_of(plugins));
        session
    };

    // The same plug-in: promotion names both clips to it, and only one host exists.
    let mut s = legacy_session(&[TUNE, PITCH]);
    let legacy_id = s.project().channels.iter().flat_map(|c| &c.devices).next().unwrap().id;
    run(&mut s, "clip.setAra", json!({ "clips": [{ "track": 1, "index": 0 }], "on": true, "plugin": "Tune" })).unwrap();
    assert_eq!(chain(&s), [("Tune".to_string(), true)]);
    assert_eq!(hosts(&s), named(&[Some("Tune"), Some("Tune")]));
    let clips = &s.project().arrangement.lanes[0].clips;
    assert!(clips.iter().all(|c| c.ara == Some(legacy_id)));

    // A different plug-in: the old device is promoted first, the other clip stays with it, and
    // the picked clip names the new host after it.
    let mut s = legacy_session(&[TUNE, PITCH]);
    let legacy_id = s.project().channels.iter().flat_map(|c| &c.devices).next().unwrap().id;
    run(&mut s, "clip.setAra", json!({ "clips": [{ "track": 1, "index": 0 }], "on": true, "plugin": "Pitch" }))
        .unwrap();
    assert_eq!(chain(&s), [("Tune".to_string(), true), ("Pitch".to_string(), true)]);
    assert_eq!(hosts(&s), named(&[Some("Pitch"), Some("Tune")]));
    let clips = &s.project().arrangement.lanes[0].clips;
    assert_eq!(clips[0].ara, Some(s.project().channels[0].devices[1].id));
    assert_eq!(clips[1].ara, Some(legacy_id));

    // Turning an insert into a host beside the archive-bound device names no clip to it: the
    // legacy device keeps both, and the insert follows it as a second host.
    let mut s = legacy_session(&[TUNE, PITCH]);
    run(&mut s, "device.addPlugin", json!({ "track": 1, "plugin": "Pitch" })).unwrap();
    run(&mut s, "device.setAra", json!({ "track": 1, "device": 1, "on": true })).unwrap();
    assert_eq!(chain(&s), [("Tune".to_string(), true), ("Pitch".to_string(), true)]);
    assert_eq!(hosts(&s), named(&[Some("Tune"), Some("Tune")]));
}

/// `device.setAra` makes an insert of an ARA plug-in a clip host, first in the chain, with the
/// track's audio clips playing through it, and back: an insert at the end of the chain, its clips
/// playing as they are and its edits kept unbound (ADR 0033 › Amendment: several ARA plug-ins on
/// a track). A device that cannot edit clips is refused.
#[test]
fn an_insert_becomes_a_clip_host_and_back() {
    let mut s = vox();
    s.rack_mut().set_env(env_of(&[TUNE, VERB]));
    run(&mut s, "device.add", json!({ "track": 1, "id": "utility" })).unwrap();
    run(&mut s, "device.addPlugin", json!({ "track": 1, "plugin": "Tune" })).unwrap();
    let on = run(&mut s, "device.setAra", json!({ "track": 1, "device": 1, "on": true })).unwrap();
    assert_eq!((on["device"].clone(), on["clips"].clone()), (json!(0), json!(2)));
    let both = |names: &[(&str, bool)]| names.iter().map(|(n, h)| (n.to_string(), *h)).collect::<Vec<_>>();
    assert_eq!(chain(&s), both(&[("Tune", true), ("Utility", false)]));
    assert_eq!(hosts(&s), named(&[Some("Tune"), Some("Tune")]));
    let off = run(&mut s, "device.setAra", json!({ "track": 1, "device": 0, "on": false })).unwrap();
    assert_eq!(off["device"], json!(1));
    assert_eq!(chain(&s), both(&[("Utility", false), ("Tune", false)]));
    assert_eq!(hosts(&s), named(&[None, None]));
    let channel = s.project().tracks[0].channel.unwrap();
    let tune = &s.project().channels.iter().find(|c| c.id == channel).unwrap().devices[1];
    assert!(tune.is_ara_insert(), "its edits stay unbound");
    run(&mut s, "edit.undo", json!({})).unwrap();
    assert_eq!(hosts(&s), named(&[Some("Tune"), Some("Tune")]), "one undo step");
    // On again from the insert: the mark goes.
    run(&mut s, "edit.redo", json!({})).unwrap();
    run(&mut s, "device.setAra", json!({ "track": 1, "device": 1, "on": true })).unwrap();
    let tune = &s.project().channels.iter().find(|c| c.id == channel).unwrap().devices[0];
    assert!(tune.clip_host && !tune.is_ara_insert());
    // Not a plug-in, and a plug-in that edits no clips.
    assert!(run(&mut s, "device.setAra", json!({ "track": 1, "device": 1, "on": true })).is_err());
    run(&mut s, "device.addPlugin", json!({ "track": 1, "plugin": "Verb" })).unwrap();
    let refused = run(&mut s, "device.setAra", json!({ "track": 1, "device": 2, "on": true })).unwrap_err();
    assert!(refused.contains("does not edit clips"), "{refused}");
    assert!(run(&mut s, "device.setAra", json!({ "track": 1, "device": 9, "on": true })).is_err());
    assert!(run(&mut s, "device.setAra", json!({ "track": 1, "device": 0 })).is_err(), "on is needed");
}

#[test]
fn a_legacy_clip_does_not_change_hosts_when_the_first_is_removed_or_switched_off() {
    let mut project = vox().project().clone();
    for (_, id, name, _) in [TUNE, PITCH] {
        let mut device = Device::new(name, DeviceKind::Vst3 { id: id.into() });
        device.clip_host = true;
        project.channels[0].devices.push(device);
    }
    project.assign_ids().unwrap();
    project.arrangement.lanes[0].clips[0].ara = Some(DeviceId::NONE);
    project.arrangement.lanes[0].clips[1].ara = Some(project.channels[0].devices[1].id);
    let saved = suhina_project_file::to_json(&project);
    for command in ["device.remove", "device.setAra"] {
        let mut session = Session::new(suhina_project_file::from_json(&saved).unwrap());
        session.rack_mut().set_env(env_of(&[TUNE, PITCH]));
        assert_eq!(hosts(&session), named(&[Some("Tune"), Some("Pitch")]));
        let mut params = json!({"track": 1, "device": 0});
        if command == "device.setAra" {
            params["on"] = json!(false);
        }
        let result = run(&mut session, command, params).unwrap();
        if command == "device.setAra" {
            assert_eq!(result["clips"], json!(1));
        }
        let after = suhina_project_file::to_json(session.project());
        let reopened = Session::new(suhina_project_file::from_json(&after).unwrap());
        assert_eq!(hosts(&reopened), named(&[None, Some("Pitch")]));
        run(&mut session, "edit.undo", json!({})).unwrap();
        assert_eq!(session.project().arrangement.lanes[0].clips[0].ara, Some(DeviceId::NONE));
        assert_eq!(hosts(&session), named(&[Some("Tune"), Some("Pitch")]));
    }
}

#[test]
fn an_unconfirmed_vst3_insert_stays_an_insert() {
    let mut s = vox();
    s.rack_mut().set_env(env_of(&[("Verb.vst3", TUNE.1, "Verb", false)]));
    run(&mut s, "device.addPlugin", json!({"track": 1, "plugin": "Verb"})).unwrap();
    let before = s.project().clone();
    let error = run(&mut s, "device.setAra", json!({"track": 1, "device": 0, "on": true})).unwrap_err();
    assert!(error.contains("does not edit clips"), "{error}");
    assert_eq!(s.project(), &before);
}

/// A legacy archive-bound device (no `clip_host`, not marked as an insert) can still be
/// switched off with `device.setAra on: false` and on again: off marks it an insert, on makes
/// it a clip host again.
#[test]
fn a_legacy_archive_bound_device_switches_off_and_on_again() {
    let mut project = vox().project().clone();
    project.channels[0].devices.clear();
    let mut legacy = Device::new("Tune", DeviceKind::Vst3 { id: TUNE.1.into() });
    legacy.state = Some(suhina_plugins::protocol::wrap_ara_state(Vec::new(), Some(("doc".into(), vec![1]))).into());
    project.channels[0].devices.push(legacy);
    project.assign_ids().unwrap();
    let mut s = Session::new(project);
    s.rack_mut().set_env(env_of(&[TUNE]));
    let off = run(&mut s, "device.setAra", json!({ "track": 1, "device": 0, "on": false })).unwrap();
    assert_eq!(off["changed"], json!(true), "{off}");
    let device = &s.project().channels[0].devices[0];
    assert!(!device.clip_host && device.is_ara_insert(), "marked as an insert, edits kept");
    let again = run(&mut s, "device.setAra", json!({ "track": 1, "device": 0, "on": false })).unwrap();
    assert_eq!(again["changed"], json!(false));
    run(&mut s, "device.setAra", json!({ "track": 1, "device": 0, "on": true })).unwrap();
    let device = &s.project().channels[0].devices[0];
    assert!(device.clip_host && !device.is_ara_insert());
    assert_eq!(flags(&s), [true, true]);
}

/// Stage render and live preview are engine commands too, not only window actions.
#[test]
fn stage_render_and_preview_are_engine_commands() {
    let all = suhina_session::all_commands();
    let ids: Vec<&str> = all.as_array().unwrap().iter().filter_map(|c| c["id"].as_str()).collect();
    assert!(ids.contains(&"clip.renderAra"), "{ids:?}");
    assert!(ids.contains(&"clip.listenAra"));
    let mut s = session();
    let ended = run(&mut s, "clip.listenAra", json!({ "clips": [{ "track": 1, "index": 0 }], "on": false })).unwrap();
    assert_eq!(ended["listening"], json!(false));
    let preview = run(&mut s, "clip.listenAra", json!({ "clips": [{ "track": 1, "index": 0 }] }));
    assert!(preview.unwrap_err().contains("no audio engine"), "a transport command needs the engine first");
    let render = run(&mut s, "clip.renderAra", json!({ "clips": [{ "track": 1, "index": 0 }] }));
    assert!(render.unwrap_err().contains("no ARA editor"));
    let two =
        run(&mut s, "clip.renderAra", json!({ "clips": [{ "track": 1, "index": 0 }, { "track": 1, "index": 1 }] }));
    assert!(two.unwrap_err().contains("Select one clip"));
}
