// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use suhina_model::{
    ArrangementLane, AudioRegion, Channel, ChannelId, Clip, ClipContent, ContentId, ContentLane, LaneData, Project,
    Track, TrackId,
};

use super::{key, path, stamp_of, write};

/// Track 1 plays `vocal.wav` through channel 1; track 2 (channel 2) plays nothing.
fn project() -> Project {
    let mut project = Project::default();
    project.transport.tempo_bpm = 120.0;
    for id in [1, 2] {
        let mut track = Track::new(TrackId(id), format!("T{id}"));
        track.content.audio = true;
        track.channel = Some(ChannelId(id));
        project.tracks.push(track);
        project.channels.push(Channel::new(ChannelId(id), format!("C{id}")));
    }
    let region = AudioRegion {
        file: "audio/vocal.wav".into(),
        absolute_file: None,
        sample_rate: Some(48_000),
        channels: Some(2),
        duration_seconds: None,
        stream: None,
    };
    project.contents.push(ClipContent {
        linked: false,
        id: ContentId(10),
        name: "take".into(),
        length: 4.0,
        lanes: vec![ContentLane { target: None, data: LaneData::Audio(region) }].into(),
        extensions: Default::default(),
        scale: None,
    });
    project.arrangement.lanes.push(ArrangementLane {
        track: Some(TrackId(1)),
        clips: vec![Clip::new(ContentId(10), 0.0, 4.0)],
        ..ArrangementLane::default()
    });
    project
}

fn stamped(_: &AudioRegion) -> super::Stamp {
    Some((1000, 1_700_000_000))
}

#[test]
fn a_key_is_a_sha256_in_hex_and_the_same_for_the_same_state() {
    let first = key(&project(), TrackId(1), 48_000, &stamped);
    assert_eq!(first.len(), 64);
    assert!(first.chars().all(|c| c.is_ascii_hexdigit()));
    assert_eq!(key(&project(), TrackId(1), 48_000, &stamped), first);
}

#[test]
fn the_key_follows_the_sample_rate_and_the_audio_files_but_not_another_track() {
    let base = key(&project(), TrackId(1), 48_000, &stamped);
    assert_ne!(key(&project(), TrackId(1), 44_100, &stamped), base, "another sample rate");
    assert_ne!(key(&project(), TrackId(1), 48_000, &|_| Some((1000, 1_700_000_001))), base, "the file changed");
    assert_ne!(key(&project(), TrackId(1), 48_000, &|_| None), base, "the file is missing");

    let mut other = project();
    other.channels[1].volume = 0.2;
    other.tracks[1].name = "renamed".into();
    assert_eq!(key(&other, TrackId(1), 48_000, &stamped), base, "track 2 is not in the render");
}

#[test]
fn a_render_is_written_whole_where_its_key_names_it() {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let settings = std::env::temp_dir().join(format!("suhina-freeze-cache-{}-{nanos}", std::process::id()));
    let samples: Vec<f32> = (0..2000).map(|i| (i as f32 * 0.01).sin() * 0.5).collect();
    let written = write(&settings, "abc", 48_000, &samples).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(written, path(&settings, "abc"));
    assert_eq!(written, settings.join("freeze").join("abc.wav"));
    assert!(stamp_of(&written).is_some_and(|(size, _)| size > 2000 * 4));
    let read = suhina_media::decode_file(&written).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(read.sample_rate, 48_000);
    assert_eq!(read.samples, samples, "32-bit float: the samples as rendered");
    let _ = std::fs::remove_dir_all(&settings);
}

#[test]
fn a_missing_file_has_no_stamp() {
    assert_eq!(stamp_of(&std::env::temp_dir().join("suhina-freeze-cache-never-written.wav")), None);
}
