// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use suhina_model::{Device, DeviceKind, Project, TrackId};
use suhina_test_support::ProjectBuilder;

use super::*;

fn tune() -> DeviceKind {
    DeviceKind::Vst3 { id: "00112233445566778899AABBCCDDEEFF".into() }
}

/// "Vox" (track 1) with Tune as its clip host, "Lead" (track 2) with Tune as an insert.
fn project() -> Project {
    let mut p = ProjectBuilder::new().audio_track(1, "Vox").audio_track(2, "Lead").build();
    let mut host = Device::new("Tune", tune());
    host.clip_host = true;
    devices(&mut p, 1).push(host);
    devices(&mut p, 2).push(Device::new("Tune", tune()));
    p
}

fn devices(p: &mut Project, track: u32) -> &mut Vec<Device> {
    let channel = p.track(TrackId(track)).and_then(|t| t.channel).unwrap();
    &mut p.channel_mut(channel).unwrap().devices
}

fn chain(p: &Project, track: u32) -> Vec<(String, bool)> {
    let channel = p.track(TrackId(track)).and_then(|t| t.channel).unwrap();
    p.channel(channel).unwrap().devices.iter().map(|d| (d.name.clone(), d.clip_host)).collect()
}

/// A clip moved with its edits kept to a track that has the plug-in only as an insert gets a
/// clip host of it there, first, for the carry to restore its edits into (ADR 0033, amendment: an
/// insert edits no clip). A second clip moved there finds the host and adds none.
#[test]
fn a_kept_edit_gets_a_clip_host_beside_an_insert() {
    let mut p = project();
    add_editor_like(&mut p, TrackId(1), 0, TrackId(2)).unwrap();
    assert_eq!(chain(&p, 2), [("Tune".to_string(), true), ("Tune".to_string(), false)]);
    add_editor_like(&mut p, TrackId(1), 0, TrackId(2)).unwrap();
    assert_eq!(chain(&p, 2).len(), 2, "the host is there already");
}

#[test]
fn keeping_edits_adds_the_new_host_after_the_legacy_clips_host() {
    let mut p = project();
    let mut first = Device::new("Pitch", DeviceKind::Vst3 { id: "pitch".into() });
    first.clip_host = true;
    devices(&mut p, 2).insert(0, first);
    let mut legacy = suhina_model::Clip::new(suhina_model::ContentId(1), 0.0, 4.0);
    legacy.ara = Some(suhina_model::DeviceId::NONE);
    add_editor_like(&mut p, TrackId(1), 0, TrackId(2)).unwrap();
    assert_eq!(p.clip_host_of(TrackId(2), &legacy), Some(0));
    assert_eq!(chain(&p, 2), [("Pitch".to_string(), true), ("Tune".to_string(), true), ("Tune".to_string(), false)]);
}

#[test]
fn a_split_of_transposed_audio_keeps_the_content_rate() {
    let p = ProjectBuilder::new()
        .audio_track(1, "Audio")
        .audio(1, "Loop", 16.0, suhina_model::AudioRegion::new("loop.wav"))
        .clip(
            1,
            suhina_model::Clip {
                audio: suhina_model::ClipAudio { warped: false, transpose: 12.0, ..Default::default() },
                ..suhina_model::Clip::new(suhina_model::ContentId(1), 0.0, 8.0)
            },
        )
        .build();
    let mut clips = p.arrangement.lanes[0].clips.clone();
    crate::commands::make_room(&p, &mut clips, 4.0, 4.0);
    assert_eq!(clips.len(), 2);
    // At +12 semitones the clip reads content at twice the song's rate: the second half starts
    // at content beat 8, not 4.
    assert_eq!(clips[1].offset, 8.0);
}
