// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use suhina_model::{
    ArrangementLane, AudioRegion, Channel, ChannelId, Clip, ClipContent, ContentId, ContentLane, Device, DeviceKind,
    LaneData, Project, Track, TrackId,
};

use super::{Source, clean, create, key, path, stamp_of};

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

fn stamped(_: Source<'_>) -> super::Stamp {
    Some((1000, 1_700_000_000))
}

#[test]
fn a_key_is_a_sha256_in_hex_and_the_same_for_the_same_state() {
    let first = key(&project(), TrackId(1), 48_000, true, &stamped);
    assert_eq!(first.len(), 64);
    assert!(first.chars().all(|c| c.is_ascii_hexdigit()));
    assert_eq!(key(&project(), TrackId(1), 48_000, true, &stamped), first);
}

#[test]
fn the_key_follows_the_sample_rate_and_the_audio_files_but_not_another_track() {
    let base = key(&project(), TrackId(1), 48_000, true, &stamped);
    assert_ne!(key(&project(), TrackId(1), 44_100, true, &stamped), base, "another sample rate");
    assert_ne!(key(&project(), TrackId(1), 48_000, false, &stamped), base, "no tones without an instrument");
    assert_ne!(key(&project(), TrackId(1), 48_000, true, &|_| Some((1000, 1_700_000_001))), base, "the file changed");
    assert_ne!(key(&project(), TrackId(1), 48_000, true, &|_| None), base, "the file is missing");

    let mut other = project();
    other.channels[1].volume = 0.2;
    other.tracks[1].name = "renamed".into();
    assert_eq!(key(&other, TrackId(1), 48_000, true, &stamped), base, "track 2 is not in the render");
}

/// `project()` with `device` on track 1's channel.
fn with_device(device: Device) -> Project {
    let mut project = project();
    project.channels[0].devices.push(device);
    project
}

#[test]
fn a_devices_state_changes_the_key_even_at_the_same_length() {
    let of = |state: &[u8]| {
        let device =
            Device { state: Some(state.into()), ..Device::new("synth", DeviceKind::Vst3 { id: "0".repeat(32) }) };
        key(&with_device(device), TrackId(1), 48_000, true, &stamped)
    };
    assert_eq!(of(b"preset 1"), of(b"preset 1"));
    assert_ne!(of(b"preset 1"), of(b"preset 2"));
}

#[test]
fn the_key_follows_the_files_on_disk_that_devices_read() {
    let folder = temp_folder("devices");
    std::fs::create_dir_all(&folder).unwrap_or_else(|e| panic!("{e}"));
    let on_disk = |source: Source<'_>| stamp_of(&folder.join(source.name()));
    let mut sampler = Device::new("Sampler", DeviceKind::Builtin("sampler".into()));
    sampler.set_sample_file("kick.wav");
    let amp = Device {
        state: Some(b"amp.nam".as_slice().into()),
        ..Device::new("Amp", DeviceKind::Builtin("nam-amp-modeler".into()))
    };
    for (device, file) in [(sampler, "kick.wav"), (amp, "amp.nam")] {
        let project = with_device(device);
        let of = || key(&project, TrackId(1), 48_000, true, &on_disk);
        let missing = of();
        std::fs::write(folder.join(file), b"first").unwrap_or_else(|e| panic!("{e}"));
        let first = of();
        assert_ne!(first, missing, "{file} is there now");
        assert_eq!(of(), first);
        std::fs::write(folder.join(file), b"another take").unwrap_or_else(|e| panic!("{e}"));
        assert_ne!(of(), first, "{file} was changed in another program");
    }
    let _ = std::fs::remove_dir_all(&folder);
}

/// A folder of this test's own, not made yet.
fn temp_folder(name: &str) -> std::path::PathBuf {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    std::env::temp_dir().join(format!("suhina-freeze-cache-{name}-{}-{nanos}", std::process::id()))
}

#[test]
fn a_render_is_written_whole_where_its_key_names_it() {
    let settings = temp_folder("write");
    let samples: Vec<f32> = (0..2000).map(|i| (i as f32 * 0.01).sin() * 0.5).collect();
    let written = path(&settings, "abc");
    let mut file = create(&settings, "abc", 48_000).unwrap_or_else(|e| panic!("{e}"));
    for block in samples.chunks(512) {
        file.write(block).unwrap_or_else(|e| panic!("{e}"));
    }
    assert!(!written.exists(), "not there until it is whole");
    file.finish().unwrap_or_else(|e| panic!("{e}"));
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

/// The cache goes down to its limit, the longest unused first, and keeps what is in use and what
/// is not its own.
#[test]
fn the_cleanup_removes_the_longest_unused_files_down_to_the_limit() {
    use std::collections::HashSet;
    use std::time::{Duration, SystemTime};
    let settings = temp_folder("clean");
    let folder = settings.join("freeze");
    std::fs::create_dir_all(&folder).unwrap();
    let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    let put = |name: &str, hours: u64| {
        std::fs::write(folder.join(name), [0u8; 100]).unwrap();
        let file = std::fs::File::options().write(true).open(folder.join(name)).unwrap();
        file.set_modified(now - Duration::from_secs(hours * 3600)).unwrap();
    };
    let name = |digit: &str| digit.repeat(64);
    for (digit, hours) in [("a", 50), ("b", 40), ("c", 30), ("d", 20)] {
        put(&format!("{}.wav", name(digit)), hours);
    }
    put("notes.txt", 999);
    put("my mix.wav", 999);
    let (old, new) = (format!(".{}.wav.suhina-part-1-0", name("e")), format!(".{}.wav.suhina-part-2-0", name("f")));
    put(&old, 25);
    put(&new, 1);
    let there = |name: &str| folder.join(name).exists();
    let files = || ["a", "b", "c", "d"].map(|digit| there(&format!("{}.wav", name(digit))));

    let in_use = HashSet::from([name("a")]);
    assert_eq!(clean(&settings, 400, &in_use, now), 1, "the abandoned one alone");
    assert!(!there(&old) && there(&new));
    assert_eq!(files(), [true; 4]);
    assert_eq!(clean(&settings, 250, &in_use, now), 2);
    assert_eq!(files(), [true, false, false, true], "the oldest is in use");
    assert_eq!(clean(&settings, 0, &in_use, now), 1);
    assert_eq!(files(), [true, false, false, false], "above the limit, but in use");
    assert!(there("notes.txt") && there("my mix.wav") && there(&new));
    assert_eq!(clean(&settings.join("none"), 0, &in_use, now), 0);
    let _ = std::fs::remove_dir_all(&settings);
}

#[test]
fn reading_a_file_counts_as_using_it() {
    let settings = temp_folder("used");
    let mut file = create(&settings, "abc", 48_000).unwrap();
    file.write(&[0.5; 64]).unwrap();
    file.finish().unwrap();
    let long_ago = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
    let written = path(&settings, "abc");
    std::fs::File::options().write(true).open(&written).unwrap().set_modified(long_ago).unwrap();
    assert!(super::load(&settings, "abc", 48_000, &|| false).unwrap().is_some());
    assert!(std::fs::metadata(&written).unwrap().modified().unwrap() > long_ago);
    let _ = std::fs::remove_dir_all(&settings);
}
