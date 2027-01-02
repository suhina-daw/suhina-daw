// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Reading hand-written DAWproject files and writing a project back out.

#![allow(clippy::unwrap_used, clippy::panic)]

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use suhina_dawproject::{DawProjectError, read_file, write_file};
use suhina_model::{
    AudioRegion, AutomationPoint, Channel, ChannelId, ChannelRole, Clip, ClipContent, ContentId, ContentKinds,
    ContentLane, Device, DeviceKind, DeviceParam, Extensions, LaneData, LaneId, LoopRange, Note, Project, Scene,
    SceneId, Slot, TempoPoint, TimeSignature, TimeSignatureChange, Track, TrackId, Transport, WarpMarker, automation,
};

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("suhina-dawproject-{name}-{}", std::process::id()));
    let _fresh = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn zip_of(path: &Path, entries: &[(&str, &[u8])]) {
    let mut writer = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    let options = zip::write::SimpleFileOptions::default();
    for (name, bytes) in entries {
        writer.start_file(*name, options).unwrap();
        writer.write_all(bytes).unwrap();
    }
    writer.finish().unwrap();
}

fn zip_of_stored(path: &Path, entries: &[(&str, &[u8])]) {
    let mut writer = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, bytes) in entries {
        writer.start_file(*name, options).unwrap();
        writer.write_all(bytes).unwrap();
    }
    writer.finish().unwrap();
}

fn read_entry(path: &Path, name: &str) -> String {
    let mut archive = zip::ZipArchive::new(std::fs::File::open(path).unwrap()).unwrap();
    let mut text = String::new();
    archive.by_name(name).unwrap().read_to_string(&mut text).unwrap();
    text
}

/// The bytes of a VST3 `.vstpreset` holding a component and a controller state: the header
/// names the list offset, and the `List` chunk maps `Comp` and `Cont` to their bytes.
fn vst3_preset(class: &str, component: &[u8], controller: &[u8]) -> Vec<u8> {
    let list_offset = 48 + component.len() + controller.len();
    let mut out = Vec::new();
    out.extend_from_slice(b"VST3");
    out.extend_from_slice(&1i32.to_le_bytes());
    out.extend_from_slice(class.as_bytes());
    out.extend_from_slice(&(list_offset as u64).to_le_bytes());
    out.extend_from_slice(component);
    out.extend_from_slice(controller);
    out.extend_from_slice(b"List");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(b"Comp");
    out.extend_from_slice(&48u64.to_le_bytes());
    out.extend_from_slice(&(component.len() as u64).to_le_bytes());
    out.extend_from_slice(b"Cont");
    out.extend_from_slice(&((48 + component.len()) as u64).to_le_bytes());
    out.extend_from_slice(&(controller.len() as u64).to_le_bytes());
    out
}

const PROJECT: &str = r##"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Project version="1.0">
  <Application name="A DAW" version="1.0"/>
  <Transport>
    <Tempo max="666" min="20" unit="bpm" value="140" id="tempo" name="Tempo"/>
    <TimeSignature denominator="4" numerator="3" id="sig"/>
  </Transport>
  <Structure>
    <Track contentType="notes" id="t1" name="Bass" color="#a2eabf">
      <Channel audioChannels="2" destination="c2" id="c1" role="regular" solo="false">
        <Devices>
          <Vst3Plugin deviceID="01234567-89ab-cdef-0123-456789abcdef" deviceName="Synth" deviceRole="instrument" id="v1" name="Bass Synth">
            <Parameters>
              <RealParameter parameterID="1" value="0.5" min="0" max="1" unit="normalized" id="p1" name="Cutoff"/>
            </Parameters>
            <Enabled value="true" id="e1"/>
            <State path="state/synth.vstpreset"/>
          </Vst3Plugin>
          <Compressor deviceName="Compressor" deviceRole="audioFX" id="d1" name="Comp">
            <Threshold value="-12" unit="decibel"/>
          </Compressor>
        </Devices>
        <Mute value="true" id="m1"/>
        <Pan max="1" min="0" unit="normalized" value="0.25" id="pan1"/>
        <Sends>
          <Send destination="c2" type="pre">
            <Volume unit="linear" value="0.3" id="sv1"/>
          </Send>
        </Sends>
        <Volume max="2" min="0" unit="linear" value="0.5" id="vol1"/>
      </Channel>
      <Track contentType="tracks" id="t2" name="Drums">
        <Channel audioChannels="2" destination="c2" id="c2" role="submix">
          <Volume unit="linear" value="1" id="vol2"/>
        </Channel>
        <Track contentType="audio" id="t3" name="Kick">
          <Channel audioChannels="2" destination="c2" id="c3" role="regular">
            <Volume unit="linear" value="1" id="vol3"/>
          </Channel>
        </Track>
      </Track>
    </Track>
    <Track contentType="audio notes" id="t4" name="Main">
      <Channel audioChannels="2" id="c4" role="master" solo="false">
        <Volume unit="linear" value="1" id="vol4"/>
      </Channel>
    </Track>
  </Structure>
  <Arrangement id="arr">
    <Lanes timeUnit="beats">
      <Lanes track="t1">
        <Clips>
          <Clip time="4" duration="8" playStart="1" loopStart="1" loopEnd="5" fadeTimeUnit="beats" fadeInTime="0.5" fadeOutTime="0" name="Bass line" color="#ff9900">
            <Notes timeUnit="beats">
              <Note time="0" duration="1" channel="0" key="36" vel="0.8" rel="0.4">
                <Points timeUnit="beats" unit="normalized">
                  <Target expression="pan"/>
                  <RealPoint time="0" value="0.25" interpolation="linear"/>
                </Points>
              </Note>
              <Note time="1" duration="2" channel="0" key="40" vel="0.5" rel="0.5"/>
            </Notes>
          </Clip>
        </Clips>
        <Points timeUnit="beats" unit="normalized">
          <Target parameter="p1"/>
          <RealPoint time="0" value="0.25" interpolation="linear"/>
          <RealPoint time="4" value="0.75" interpolation="hold"/>
        </Points>
      </Lanes>
      <Lanes track="t3">
        <Clips>
          <Clip time="0" duration="4" name="Kick loop">
            <Warps contentTimeUnit="seconds" timeUnit="beats">
              <Audio duration="2" channels="2" sampleRate="48000" algorithm="stretch">
                <File path="audio/kick.wav"/>
              </Audio>
              <Warp time="0" contentTime="0"/>
              <Warp time="4" contentTime="2"/>
            </Warps>
          </Clip>
        </Clips>
      </Lanes>
    </Lanes>
    <Markers timeUnit="beats">
      <Marker time="16" name="Chorus"/>
    </Markers>
    <TempoAutomation timeUnit="beats">
      <Target parameter="tempo"/>
      <RealPoint time="0" value="140" interpolation="linear"/>
      <RealPoint time="8" value="120" interpolation="hold"/>
    </TempoAutomation>
    <TimeSignatureAutomation timeUnit="beats">
      <Target parameter="sig"/>
      <TimeSignaturePoint time="12" numerator="5" denominator="4"/>
    </TimeSignatureAutomation>
  </Arrangement>
  <Scenes>
    <Scene name="Intro" id="sc1">
      <Lanes>
        <ClipSlot track="t1" hasStop="true">
          <Clip time="0" duration="4" name="Bass intro">
            <Notes timeUnit="beats">
              <Note time="0" duration="4" channel="0" key="36" vel="1" rel="0.5"/>
            </Notes>
          </Clip>
        </ClipSlot>
        <ClipSlot track="t3" hasStop="false"/>
      </Lanes>
    </Scene>
  </Scenes>
</Project>
"##;

const METADATA: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<MetaData><Title>Fixture</Title></MetaData>
"#;

fn read_fixture(name: &str) -> (suhina_dawproject::Import, PathBuf) {
    let dir = folder(name);
    let file = dir.join("Song.dawproject");
    let state = vst3_preset("0123456789ABCDEF0123456789ABCDEF", b"component", b"controller");
    zip_of(
        &file,
        &[
            ("project.xml", PROJECT.as_bytes()),
            ("metadata.xml", METADATA.as_bytes()),
            ("audio/kick.wav", b"RIFF"),
            ("state/synth.vstpreset", &state),
        ],
    );
    let import = read_file(&file).unwrap_or_else(|e| panic!("{e}"));
    (import, file)
}

#[test]
fn a_hand_written_file_maps_onto_the_model() {
    let (import, _file) = read_fixture("fixture");
    let p = &import.project;

    assert_eq!(p.transport.tempo_bpm, 140.0);
    assert_eq!(p.transport.time_signature, TimeSignature { numerator: 3, denominator: 4 });
    assert_eq!(&*p.transport.tempo_changes, &[TempoPoint { beat: 8.0, bpm: 120.0, ramp: true }]);
    assert_eq!(
        p.transport.time_signature_changes.as_slice(),
        &[TimeSignatureChange { bar: 4, time_signature: TimeSignature { numerator: 5, denominator: 4 } }]
    );

    // The master channel is not a track; the group nests its child.
    assert_eq!(p.tracks.len(), 3, "{:?}", p.tracks.iter().map(|t| &t.name).collect::<Vec<_>>());
    let bass = p.track(TrackId(1)).unwrap();
    assert_eq!((bass.name.as_str(), bass.content.notes, bass.content.audio), ("Bass", true, false));
    let drums = p.track(TrackId(2)).unwrap();
    assert_eq!((drums.name.as_str(), drums.parent), ("Drums", Some(TrackId(1))));
    let kick = p.track(TrackId(3)).unwrap();
    assert_eq!((kick.name.as_str(), kick.parent), ("Kick", Some(TrackId(2))));

    // Channels: volume linear, pan normalized, mute, send, routing.
    let bass_channel = p.channel(ChannelId(2)).unwrap();
    assert_eq!(bass_channel.volume, 0.5);
    assert_eq!(bass_channel.pan, -0.5);
    assert!(bass_channel.mute);
    assert_eq!(bass_channel.sends.len(), 1);
    assert!(bass_channel.sends[0].pre_fader);
    assert_eq!(bass_channel.output, Some(ChannelId(3)));
    assert_eq!(p.main_channel().map(|c| c.role), Some(ChannelRole::Master));

    // The VST3 state is split into the component state and the controller extension.
    let device = &bass_channel.devices[0];
    assert_eq!(device.kind, DeviceKind::Vst3 { id: "0123456789ABCDEF0123456789ABCDEF".into() });
    assert_eq!(device.state.as_deref(), Some(b"component".as_slice()));
    assert!(
        device
            .extensions
            .0
            .iter()
            .any(|e| e.format == "dawproject" && e.key == "Vst3ControllerState" && e.data == b"controller"),
        "{:?}",
        device.extensions
    );
    assert_eq!(device.params, vec![DeviceParam::new("1", 0.5)]);
    assert!(device.instrument);
    // The generic compressor stays a placeholder with its XML.
    assert!(matches!(&bass_channel.devices[1].kind, DeviceKind::Foreign { id, .. } if id == "Compressor"));
    assert!(!bass_channel.devices[1].extensions.0.is_empty());

    // The device parameter's automation, with the hold point as a jump.
    let lane = &device.automation[0];
    assert_eq!(lane.param, "1");
    let points: Vec<(f64, f64)> = lane.points.iter().map(|p| (p.beat, p.value)).collect();
    // The `hold` starts at beat 4 and holds there; a jump needs a point after it.
    assert_eq!(points, vec![(0.0, 0.25), (4.0, 0.75)]);
    assert!(lane.points.iter().all(|p| p.curve.is_straight()));

    // The arrangement clip: placement in beats, the content in the pool.
    let lane = &p.arrangement.lanes[0];
    let clip = &lane.clips[0];
    assert_eq!((clip.start, clip.length, clip.offset), (4.0, 8.0, 1.0));
    assert_eq!(clip.loop_range, Some(LoopRange { start: 1.0, end: 5.0 }));
    assert_eq!(clip.fade_in, 0.5);
    assert_eq!(clip.color, Some(suhina_model::Rgb(0xff, 0x99, 0x00)));
    let content = p.content(clip.content).unwrap();
    let LaneData::Notes(notes) = &content.lanes[0].data else { panic!("notes expected") };
    assert_eq!(notes.len(), 2);
    assert_eq!((notes[0].time, notes[0].duration, notes[0].key), (0.0, 1.0, 36));
    assert!((notes[0].velocity - 0.8).abs() < 1e-6);
    // A note expression is not modeled; its XML is kept and reported.
    assert!(content.extensions.0.iter().any(|e| e.key == "note-expression"), "{:?}", content.extensions);
    assert!(import.warnings.iter().any(|w| w.contains("note expressions")), "{:?}", import.warnings);

    // Audio: the embedded file was extracted to the cache, the warps are markers.
    let audio_clip = &p.arrangement.lanes[1].clips[0];
    assert_eq!((audio_clip.start, audio_clip.length), (0.0, 4.0));
    let audio_content = p.content(audio_clip.content).unwrap();
    let LaneData::Audio(region) = &audio_content.lanes[0].data else { panic!("audio expected") };
    // The extracted file is the content's identity, so a same-named file beside the package is
    // never read in its place.
    assert_eq!(&region.file, region.absolute_file.as_ref().unwrap());
    assert_eq!(std::path::Path::new(&region.file).file_name().and_then(|name| name.to_str()), Some("kick.wav"));
    let extracted = region.absolute_file.as_ref().unwrap();
    assert!(std::path::Path::new(extracted).is_file(), "{extracted} was not extracted");
    assert_eq!(
        audio_clip.audio.warp_markers,
        vec![WarpMarker { time: 0.0, audio_time: 0.0 }, WarpMarker { time: 4.0, audio_time: 2.0 },]
    );
    assert!(audio_clip.audio.warped);

    // Markers, scenes and their slots.
    assert_eq!((p.arrangement.markers[0].beat, p.arrangement.markers[0].name.as_str()), (16.0, "Chorus"));
    assert_eq!(p.launcher.scenes.len(), 1);
    assert_eq!(p.launcher.scenes[0].name, "Intro");
    let column = p.launcher.columns.iter().find(|c| c.track == TrackId(1)).unwrap();
    assert!(column.slots[0].clip.is_some());
    assert!(column.slots[0].has_stop);
    let kick_column = p.launcher.columns.iter().find(|c| c.track == TrackId(3)).unwrap();
    assert!(!kick_column.slots[0].has_stop);

    // The metadata is kept verbatim.
    assert!(p.extensions.0.iter().any(|e| e.key == "metadata.xml"));
    assert!(import.warnings.iter().all(|w| !w.contains("panic")), "{:?}", import.warnings);
}

/// A project that covers what the writer can represent, written and read back.
fn sample_project(audio: &Path) -> Project {
    let mut project =
        Project { transport: Transport { tempo_bpm: 128.0, ..Transport::default() }, ..Project::default() };
    project.transport.time_signature = TimeSignature { numerator: 4, denominator: 4 };
    project.transport.tempo_changes.push(TempoPoint { beat: 16.0, bpm: 100.0, ramp: true });
    project
        .transport
        .time_signature_changes
        .push(TimeSignatureChange { bar: 4, time_signature: TimeSignature { numerator: 3, denominator: 4 } });

    let master = suhina_model::Channel::new(ChannelId(1), "Main");
    let mut master = master;
    master.role = ChannelRole::Master;
    project.channels.push(master);

    let mut channel = suhina_model::Channel::new(ChannelId(2), "Synth");
    channel.volume = 0.8;
    channel.pan = 0.25;
    let mut plugin = Device::new("Synth", DeviceKind::Vst3 { id: "0123456789ABCDEF0123456789ABCDEF".into() });
    plugin.instrument = true;
    plugin.state = Some(vec![1, 2, 3, 4].into());
    plugin.params.push(DeviceParam::new("1", 0.5));
    plugin.automation.push(suhina_model::AutomationLane {
        param: "1".into(),
        points: vec![
            AutomationPoint { beat: 0.0, value: 0.25, curve: automation::Curve::STRAIGHT },
            AutomationPoint { beat: 8.0, value: 0.75, curve: automation::Curve::STRAIGHT },
        ]
        .into(),
        enabled: true,
    });
    channel.devices.push(plugin);
    channel.automation.push(suhina_model::AutomationLane {
        param: "volume".into(),
        points: vec![
            AutomationPoint { beat: 0.0, value: 0.8, curve: automation::Curve::STRAIGHT },
            AutomationPoint { beat: 16.0, value: 0.4, curve: automation::Curve::STRAIGHT },
        ]
        .into(),
        enabled: true,
    });
    project.channels.push(channel);

    project.tracks.push(Track {
        id: TrackId(1),
        name: "Synth".into(),
        color: Some(suhina_model::Rgb(0x57, 0xc0, 0xff)),
        content: ContentKinds { notes: true, audio: false },
        channel: Some(ChannelId(2)),
        parent: None,
        midi_input: Default::default(),
        midi_output: Default::default(),
        audio_input: Default::default(),
        folder: false,
        crossfade_assign: Default::default(),
        frozen: false,
        bus: false,
        among_tracks: false,
        extensions: Extensions::default(),
    });
    let mut audio_track = Track::new(TrackId(2), "Drums");
    audio_track.content = ContentKinds { notes: false, audio: true };
    let mut audio_channel = suhina_model::Channel::new(ChannelId(3), "Drums");
    audio_channel.output = Some(ChannelId(2));
    project.channels.push(audio_channel);
    audio_track.channel = Some(ChannelId(3));
    project.tracks.push(audio_track);

    let notes = ClipContent {
        id: ContentId(1),
        name: "Synth line".into(),
        length: 8.0,
        lanes: vec![ContentLane {
            target: None,
            data: LaneData::Notes(vec![Note::new(0.0, 1.0, 60, 0.8), Note::new(1.0, 2.0, 64, 0.6)].into()),
        }]
        .into(),
        extensions: Extensions::default(),
        scale: None,
        linked: false,
    };
    project.contents.push(notes);
    let audio = ClipContent {
        id: ContentId(2),
        name: "Kick".into(),
        length: 4.0,
        lanes: vec![ContentLane {
            target: None,
            data: LaneData::Audio(AudioRegion {
                file: "kick.wav".into(),
                absolute_file: Some(audio.display().to_string()),
                sample_rate: Some(48_000),
                channels: Some(2),
                duration_seconds: Some(2.0),
                stream: None,
            }),
        }]
        .into(),
        extensions: Extensions::default(),
        scale: None,
        linked: false,
    };
    project.contents.push(audio);

    let mut clip = Clip::new(ContentId(1), 0.0, 8.0);
    clip.color = Some(suhina_model::Rgb(0xff, 0x99, 0x39));
    project.arrangement.lanes.push(suhina_model::ArrangementLane {
        id: LaneId::NONE,
        name: String::new(),
        track: Some(TrackId(1)),
        clips: vec![clip],
    });
    let mut audio_clip = Clip::new(ContentId(2), 8.0, 4.0);
    audio_clip.audio.warped = true;
    audio_clip.audio.warp_markers =
        vec![WarpMarker { time: 0.0, audio_time: 0.0 }, WarpMarker { time: 4.0, audio_time: 2.0 }];
    project.arrangement.lanes.push(suhina_model::ArrangementLane {
        id: LaneId::NONE,
        name: String::new(),
        track: Some(TrackId(2)),
        clips: vec![audio_clip],
    });
    project.arrangement.insert_marker(suhina_model::Marker::new(16.0, "Chorus"));

    project.launcher.scenes.push(Scene {
        id: SceneId::NONE,
        name: "Intro".into(),
        tempo_bpm: None,
        time_signature: None,
    });
    project.launcher.columns.push(suhina_model::LauncherColumn {
        track: TrackId(1),
        slots: vec![Slot { clip: Some(Clip::new(ContentId(1), 0.0, 8.0)), has_stop: true }],
    });
    project
}

#[test]
fn a_project_round_trips_through_a_written_file() {
    let dir = folder("roundtrip");
    let wav = dir.join("kick.wav");
    std::fs::write(&wav, b"RIFF").unwrap();
    let source = sample_project(&wav);
    let file = dir.join("Written.dawproject");
    let warnings = write_file(&file, &source, Some(&dir)).unwrap_or_else(|e| panic!("{e}"));
    assert!(warnings.is_empty(), "{warnings:?}");
    assert!(file.is_file());
    // VST3 classes are written as the FUID text real files and Cubase's cache use: no dashes.
    let xml = read_entry(&file, "project.xml");
    assert!(xml.contains(r#"deviceID="0123456789ABCDEF0123456789ABCDEF""#), "{xml}");
    assert!(!xml.contains("01234567-89ab"), "a dashed UUID is not the FUID text: {xml}");

    let import = read_file(&file).unwrap_or_else(|e| panic!("{e}"));
    let p = &import.project;
    assert_eq!(p.transport.tempo_bpm, 128.0);
    assert_eq!(&*p.transport.tempo_changes, &[TempoPoint { beat: 16.0, bpm: 100.0, ramp: true }]);
    assert_eq!(p.transport.time_signature_changes[0].bar, 4);
    assert_eq!(p.tracks.len(), 2);
    assert_eq!(p.tracks[0].name, "Synth");
    let channel = p.tracks[0].channel.and_then(|c| p.channel(c)).unwrap();
    assert_eq!((channel.volume, channel.pan), (0.8, 0.25));
    let device = &channel.devices[0];
    assert_eq!(device.state.as_deref(), Some([1, 2, 3, 4].as_slice()));
    assert!(device.instrument, "an instrument stays one through its role");
    assert_eq!(device.params, vec![DeviceParam::new("1", 0.5)]);
    let pitch = device.automation.iter().find(|lane| lane.param == "1").unwrap();
    assert_eq!(pitch.points.len(), 2);
    let volume = channel.automation.iter().find(|lane| lane.param == "volume").unwrap();
    assert_eq!(volume.points[1].beat, 16.0);

    let notes_clip = &p.arrangement.lanes[0].clips[0];
    assert_eq!((notes_clip.start, notes_clip.length), (0.0, 8.0));
    let notes = p.content(notes_clip.content).unwrap();
    let LaneData::Notes(found) = &notes.lanes[0].data else { panic!("notes expected") };
    assert_eq!(found.len(), 2);
    assert_eq!((found[1].time, found[1].key), (1.0, 64));

    // The audio was embedded; reading the written file extracts it again.
    let audio_clip = &p.arrangement.lanes[1].clips[0];
    let audio = p.content(audio_clip.content).unwrap();
    let LaneData::Audio(region) = &audio.lanes[0].data else { panic!("audio expected") };
    assert!(std::path::Path::new(&region.file).is_file(), "{}", region.file);
    assert_eq!(Some(&region.file), region.absolute_file.as_ref());
    assert_eq!(audio_clip.audio.warp_markers.len(), 2);

    assert_eq!(p.arrangement.markers[0].name, "Chorus");
    assert_eq!(p.launcher.scenes[0].name, "Intro");
    let _clean = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_looped_notes_clip_is_written_unrolled() {
    let dir = folder("unroll");
    let mut project = sample_project(&dir.join("missing.wav"));
    let clip = &mut project.arrangement.lanes[0].clips[0];
    clip.length = 12.0;
    clip.loop_range = Some(LoopRange { start: 0.0, end: 4.0 });
    let file = dir.join("Unrolled.dawproject");
    write_file(&file, &project, Some(&dir)).unwrap_or_else(|e| panic!("{e}"));
    let import = read_file(&file).unwrap_or_else(|e| panic!("{e}"));
    let clip = &import.project.arrangement.lanes[0].clips[0];
    assert_eq!(clip.loop_range, None, "the loop was unrolled into the clip");
    assert_eq!(clip.offset, 0.0);
    let content = import.project.content(clip.content).unwrap();
    let LaneData::Notes(notes) = &content.lanes[0].data else { panic!("notes expected") };
    // Two notes at 0 and 1 in a four-beat loop, three passes over the twelve beats.
    assert_eq!(notes.len(), 6);
    assert_eq!(notes.iter().map(|n| n.time).collect::<Vec<_>>(), vec![0.0, 1.0, 4.0, 5.0, 8.0, 9.0]);
    let _clean = std::fs::remove_dir_all(&dir);
}

#[test]
fn what_the_writer_does_not_keep_is_reported() {
    let dir = folder("left-out");
    let mut project = sample_project(&dir.join("missing.wav"));
    project.arrangement.lanes[0].clips[0].fade_in = 0.0;
    project.transport.loop_range = Some(LoopRange { start: 0.0, end: 8.0 });
    project.transport.loop_enabled = true;
    let file = dir.join("Song.dawproject");
    let warnings = write_file(&file, &project, Some(&dir)).unwrap();
    assert!(
        warnings.iter().any(|w| w.contains("audio file") && w.contains("not found")),
        "a missing audio file is reported: {warnings:?}"
    );
    let _clean = std::fs::remove_dir_all(&dir);
}

#[test]
fn audio_units_are_left_out_with_a_warning() {
    let dir = folder("audio-units");
    let mut project = sample_project(&dir.join("missing.wav"));
    let channel = project.channels.iter_mut().find(|channel| channel.id == ChannelId(2)).unwrap();
    // The ids the model keeps: a component's triple, and an app extension's with its prefix.
    channel.devices.push(Device::new("Low pass", DeviceKind::Au { id: "aufx/lpas/appl".into() }));
    channel.devices.push(Device::new("Extension", DeviceKind::Au3 { id: "au3:aufx/lpas/appl".into() }));
    let file = dir.join("Units.dawproject");
    let warnings = write_file(&file, &project, Some(&dir)).unwrap_or_else(|e| panic!("{e}"));
    for name in ["Low pass", "Extension"] {
        assert!(
            warnings.iter().any(|w| w.contains(name) && w.contains("Audio Units are not written yet")),
            "{name} is reported: {warnings:?}"
        );
    }
    // Neither becomes an element, and the plug-in before them is written as it was.
    let xml = read_entry(&file, "project.xml");
    assert!(!xml.contains("AuPlugin"), "{xml}");
    let import = read_file(&file).unwrap_or_else(|e| panic!("{e}"));
    let p = &import.project;
    let channel = p.tracks[0].channel.and_then(|c| p.channel(c)).unwrap();
    assert_eq!(channel.devices.len(), 1);
    assert_eq!(channel.devices[0].kind, DeviceKind::Vst3 { id: "0123456789ABCDEF0123456789ABCDEF".into() });
    let _clean = std::fs::remove_dir_all(&dir);
}

#[test]
fn embedded_names_that_differ_only_by_case_keep_their_own_file() {
    let dir = folder("case");
    let file = dir.join("Case.dawproject");
    // Two entries whose names differ only by letter case are one file on a case-insensitive
    // filesystem; each must keep its own bytes.
    let xml = br#"<Project version="1.0"><Application name="A" version="1"/><Structure><Track contentType="audio" id="t1" name="T"><Channel id="c1"><Devices/><Volume unit="linear" value="1"/></Channel></Track></Structure><Arrangement><Lanes><Clips><Clip time="0" duration="4"><Warps contentTimeUnit="seconds"><Audio duration="1" channels="1" sampleRate="48000"><File path="audio/Kick.wav"/></Audio><Warp time="0" contentTime="0"/><Warp time="4" contentTime="1"/></Warps></Clip><Clip time="4" duration="4"><Warps contentTimeUnit="seconds"><Audio duration="1" channels="1" sampleRate="48000"><File path="audio/kick.wav"/></Audio><Warp time="0" contentTime="0"/><Warp time="4" contentTime="1"/></Warps></Clip></Clips></Lanes></Arrangement></Project>"#;
    zip_of(&file, &[("project.xml", xml), ("audio/Kick.wav", b"upper"), ("audio/kick.wav", b"lower")]);
    let import = read_file(&file).unwrap_or_else(|e| panic!("{e}"));
    let mut read: Vec<(String, Vec<u8>)> = Vec::new();
    for content in &import.project.contents {
        for lane in &content.lanes {
            if let LaneData::Audio(region) = &lane.data {
                let path = region.absolute_file.clone().unwrap_or_else(|| panic!("{region:?} was not extracted"));
                let name = std::path::Path::new(&region.file)
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default();
                read.push((name, std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"))));
            }
        }
    }
    read.sort();
    assert_eq!(read, vec![("Kick.wav".to_string(), b"upper".to_vec()), ("kick.wav".to_string(), b"lower".to_vec())]);
    let _clean = std::fs::remove_dir_all(&dir);
}

/// A file written as version 0.1, as Studio Pro 8 does: tracks, folders, bare bus and effect channels,
/// clips placed in beats and cut in seconds. Its effect channels say `solo`, which is no solo here, and
/// a part cut from a longer file is no approximation.
#[test]
fn a_version_0_1_file_is_read_with_its_buses_and_no_soloed_effect_channel() {
    let dir = folder("version-0-1");
    let file = dir.join("song.dawproject");
    let project = |program: &str| {
        // A byte order mark first, as that program writes one.
        format!(
            "\u{feff}{}",
            r#"<?xml version="1.0" encoding="UTF-8"?>
<Project version="0.1">
  <Application version="8.0.1" name="PROGRAM"/>
  <Transport><Tempo id="id0" value="120.0" unit="bpm"/></Transport>
  <Structure>
    <Track id="id1" name="Drums" contentType="tracks" loaded="true">
      <Track id="id2" name="Kick" contentType="audio" loaded="true">
        <Channel id="id3" role="regular" audioChannels="2" destination="id4">
          <Sends><Send id="id5" type="post" destination="id6"><Volume id="id7" unit="linear" value="0.5"/></Send></Sends>
        </Channel>
      </Track>
    </Track>
    <Channel id="id4" name="Drum Bus" role="submix" audioChannels="2" destination="id8"/>
    <Channel id="id6" name="FX 1" role="effect" audioChannels="2" solo="true" destination="id8"/>
    <Channel id="id8" name="Main" role="master" audioChannels="2"/>
  </Structure>
  <Arrangement id="id9"><Lanes id="id10" timeUnit="beats"><Lanes id="id11" track="id2"><Clips id="id12">
    <Clip name="Kick" contentTimeUnit="seconds" fadeTimeUnit="seconds" time="16.0" playStart="3.0" playStop="5.0">
      <Clips id="id13" timeUnit="seconds"><Clip contentTimeUnit="seconds" time="0.0" duration="10.0">
        <Audio id="id14" sampleRate="44100" duration="10.0" channels="2"><File external="true" path="C:/kick.wav"/></Audio>
      </Clip></Clips>
    </Clip>
  </Clips></Lanes></Lanes></Arrangement>
  <Scenes/>
</Project>"#
                .replace("PROGRAM", program)
        )
    };
    zip_of(&file, &[("project.xml", project("Studio Pro").as_bytes())]);
    let import = read_file(&file).unwrap();
    let read = &import.project;
    let track = |name: &str| read.tracks.iter().find(|t| t.name == name).unwrap();
    let channel = |name: &str| read.channel_of_track(track(name).id).unwrap();
    assert_eq!(track("Kick").parent, Some(track("Drums").id));
    assert!(track("Drum Bus").bus && channel("Kick").output == Some(channel("Drum Bus").id));
    assert_eq!(channel("FX 1").role, ChannelRole::Effect);
    assert_eq!(channel("Kick").sends[0].target, channel("FX 1").id);
    assert!(!read.channels.iter().any(|c| c.solo), "nothing is silenced");
    let lane = read.arrangement.lanes.iter().find(|l| l.track == Some(track("Kick").id)).unwrap();
    let clip = &lane.clips[0];
    assert_eq!((clip.start, clip.offset, clip.length), (16.0, 6.0, 4.0), "two seconds at 120 bpm from the third");
    assert!(!import.warnings.iter().any(|w| w.contains("approximated")), "{:?}", import.warnings);
    // A solo Suhina wrote itself comes back.
    zip_of(&file, &[("project.xml", project("Suhina").as_bytes())]);
    assert!(read_file(&file).unwrap().project.channels.iter().any(|c| c.solo && c.role == ChannelRole::Effect));
    let _clean = std::fs::remove_dir_all(&dir);
}

#[test]
fn malformed_containers_are_refused_without_a_panic() {
    let dir = folder("malformed");
    let not_a_zip = dir.join("bad.dawproject");
    std::fs::write(&not_a_zip, b"not a zip").unwrap();
    assert!(matches!(read_file(&not_a_zip), Err(DawProjectError::NotAZip(_))));

    let empty = dir.join("empty.dawproject");
    zip_of(&empty, &[]);
    assert!(matches!(read_file(&empty), Err(DawProjectError::MissingProject)));

    let future = dir.join("future.dawproject");
    zip_of(&future, &[("project.xml", b"<Project version=\"2.0\"/>")]);
    assert!(matches!(read_file(&future), Err(DawProjectError::UnsupportedVersion(_))));

    let broken = dir.join("broken.dawproject");
    zip_of(&broken, &[("project.xml", b"<Project")]);
    assert!(matches!(read_file(&broken), Err(DawProjectError::Xml(_))));

    // An embedded path that leaves the package is not extracted.
    let escape = dir.join("escape.dawproject");
    let xml = br#"<Project version="1.0"><Application name="A" version="1"/><Structure><Track contentType="audio" id="t1" name="T"><Channel id="c1"><Devices/><Volume unit="linear" value="1"/></Channel></Track></Structure><Arrangement><Lanes><Lanes track="t1"><Clips><Clip time="0" duration="4"><Warps contentTimeUnit="seconds"><Audio duration="1" channels="1" sampleRate="48000"><File path="../escape.wav"/></Audio><Warp time="0" contentTime="0"/><Warp time="4" contentTime="1"/></Warps></Clip></Clips></Lanes></Lanes></Arrangement></Project>"#;
    zip_of(&escape, &[("project.xml", xml), ("../escape.wav", b"RIFF")]);
    let import = read_file(&escape).unwrap_or_else(|e| panic!("{e}"));
    let audio = import
        .project
        .contents
        .iter()
        .flat_map(|content| &content.lanes)
        .find_map(|lane| match &lane.data {
            LaneData::Audio(region) => Some(region),
            _ => None,
        })
        .expect("the unresolvable region stays in the project");
    assert_eq!(audio.absolute_file, None);
    assert!(import.warnings.iter().any(|w| w.contains("leaves the package")), "{:?}", import.warnings);

    let _clean = std::fs::remove_dir_all(&dir);
}

#[test]
fn time_units_nested_tracks_and_forward_references_are_read() {
    let dir = folder("units-refs");
    let file = dir.join("Units.dawproject");
    // The clip's content positions are seconds while its placement is beats; the nested Notes
    // timeline has a unit of its own. The first clip references a content defined later, and a
    // nested lane without a track plays on the track its parent lane names.
    let xml = br#"<Project version="1.0"><Application name="A" version="1"/><Transport><Tempo value="120" unit="bpm"/><TimeSignature numerator="4" denominator="4"/></Transport><Structure><Track contentType="notes" id="t1" name="T"><Channel id="c1" role="regular"><Devices/><Volume unit="linear" value="1"/></Channel></Track></Structure><Arrangement><Lanes><Lanes track="t1"><Lanes><Clips timeUnit="beats"><Clip time="0" duration="4" playStart="1" contentTimeUnit="seconds" fadeTimeUnit="seconds" fadeInTime="0.5"><Notes timeUnit="seconds" id="n1"><Note time="1" duration="0.5" key="60" vel="1"/></Notes></Clip><Clip time="4" duration="4" reference="n1"/><Clip time="8" duration="4" reference="n2"/><Clip time="12" duration="4"><Notes id="n2"><Note time="0" duration="1" key="62"/></Notes></Clip></Clips></Lanes></Lanes></Lanes></Arrangement></Project>"#;
    zip_of(&file, &[("project.xml", xml)]);
    let import = read_file(&file).unwrap_or_else(|e| panic!("{e}"));
    let p = &import.project;
    assert!(import.warnings.is_empty(), "{:?}", import.warnings);
    let lane = &p.arrangement.lanes[0];
    assert_eq!(lane.track, Some(TrackId(1)), "a nested lane inherits its parent's track");
    let first = &lane.clips[0];
    assert_eq!(first.offset, 2.0, "playStart is a second at 120 BPM, two beats");
    assert_eq!(first.fade_in, 1.0, "fadeInTime is a second at 120 BPM, one beat");
    let LaneData::Notes(notes) = &p.content(first.content).unwrap().lanes[0].data else { panic!("notes") };
    assert_eq!((notes[0].time, notes[0].duration), (2.0, 1.0), "the Notes timeline is in seconds too");
    // The reference before the definition resolves to the same content, and both are linked.
    assert_eq!(lane.clips[0].content, lane.clips[1].content);
    assert_eq!(lane.clips[2].content, lane.clips[3].content);
    assert!(p.content(first.content).unwrap().linked);
    assert!(p.content(lane.clips[2].content).unwrap().linked);
    assert_eq!(p.contents.len(), 2);
    let _clean = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_reference_the_file_never_defines_drops_its_clip_with_a_warning() {
    let dir = folder("missing-ref");
    let file = dir.join("Missing.dawproject");
    let xml = br#"<Project version="1.0"><Application name="A" version="1"/><Structure><Track contentType="notes" id="t1" name="T"><Channel id="c1"><Devices/><Volume unit="linear" value="1"/></Channel></Track></Structure><Arrangement><Lanes><Lanes track="t1"><Clips><Clip time="0" duration="4" reference="gone"/></Clips></Lanes></Lanes></Arrangement></Project>"#;
    zip_of(&file, &[("project.xml", xml)]);
    let import = read_file(&file).unwrap_or_else(|e| panic!("{e}"));
    assert!(import.project.arrangement.lanes.is_empty(), "{:?}", import.project.arrangement);
    assert!(
        import.warnings.iter().any(|warning| warning.contains("referenced but not defined")),
        "{:?}",
        import.warnings
    );
    let _clean = std::fs::remove_dir_all(&dir);
}

#[test]
fn normalized_pan_and_clap_automation_keep_their_units() {
    let dir = folder("automation-units");
    let file = dir.join("Automation.dawproject");
    let xml = br#"<Project version="1.0"><Application name="A" version="1"/><Structure><Track contentType="notes" id="t1" name="T"><Channel id="c1" role="regular"><Devices><ClapPlugin deviceID="com.example.synth" deviceName="Synth" deviceRole="audioFX" id="d1"><Parameters><RealParameter parameterID="7" value="50" min="0" max="100" unit="linear" id="p1" name="Cutoff"/></Parameters></ClapPlugin></Devices><Pan min="0" max="1" unit="normalized" value="0.5" id="pan" name="Pan"/><Volume unit="linear" value="1" id="vol" name="Volume"/></Channel></Track></Structure><Arrangement><Lanes><Lanes track="t1"><Points timeUnit="beats" unit="normalized"><Target parameter="pan"/><RealPoint time="0" value="0" interpolation="linear"/><RealPoint time="4" value="0.5" interpolation="linear"/><RealPoint time="8" value="1" interpolation="linear"/></Points><Points timeUnit="beats" unit="linear"><Target parameter="p1"/><RealPoint time="0" value="50"/></Points></Lanes></Lanes></Arrangement></Project>"#;
    zip_of(&file, &[("project.xml", xml)]);
    let import = read_file(&file).unwrap_or_else(|e| panic!("{e}"));
    let channel = import.project.channels.iter().find(|channel| channel.name == "T").unwrap();
    assert_eq!(channel.pan, 0.0, "the static normalized pan center is 0");
    let pan = channel.automation.iter().find(|lane| lane.param == "pan").unwrap();
    let values: Vec<f64> = pan.points.iter().map(|point| point.value).collect();
    assert_eq!(values, vec![-1.0, 0.0, 1.0]);
    // CLAP keeps a parameter's plain value, in the static value and in automation alike.
    assert_eq!(channel.devices[0].params[0].value, 50.0);
    let cutoff = channel.devices[0].automation.iter().find(|lane| lane.param == "7").unwrap();
    assert_eq!(cutoff.points[0].value, 50.0);
    let _clean = std::fs::remove_dir_all(&dir);
}

#[test]
fn unsupported_content_keeps_its_xml_on_the_project() {
    let dir = folder("unsupported");
    let file = dir.join("Video.dawproject");
    let xml = br#"<Project version="1.0"><Application name="A" version="1"/><Structure><Track contentType="notes" id="t1" name="T"><Channel id="c1"><Devices/><Volume unit="linear" value="1"/></Channel></Track></Structure><Arrangement><Lanes><Lanes track="t1"><Clips><Clip time="0" duration="4"><Video timeUnit="beats"><File path="movie.mp4"/></Video></Clip></Clips></Lanes></Lanes></Arrangement></Project>"#;
    zip_of(&file, &[("project.xml", xml)]);
    let import = read_file(&file).unwrap_or_else(|e| panic!("{e}"));
    let clip = &import.project.arrangement.lanes[0].clips[0];
    let content = import.project.content(clip.content).unwrap();
    assert!(content.lanes.is_empty(), "nothing playable is invented");
    assert!(content.extensions.0.iter().any(|extension| extension.key == "clip"), "{:?}", content.extensions);
    assert!(import.warnings.iter().any(|warning| warning.contains("not imported yet")), "{:?}", import.warnings);
    // A native save keeps it; exporting again says it has nothing the format can play.
    let again = dir.join("Again.dawproject");
    let warnings = write_file(&again, &import.project, None).unwrap_or_else(|e| panic!("{e}"));
    assert!(warnings.iter().any(|warning| warning.contains("no content DAWproject can play")), "{warnings:?}");
    let _clean = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_looped_clip_that_starts_inside_its_loop_is_unrolled() {
    let dir = folder("unroll-partial");
    let wav = dir.join("kick.wav");
    std::fs::write(&wav, b"RIFF").unwrap();
    let mut project = sample_project(&wav);
    let clip = &mut project.arrangement.lanes[0].clips[0];
    clip.length = 6.0;
    clip.offset = 2.0;
    clip.loop_range = Some(LoopRange { start: 0.0, end: 4.0 });
    let file = dir.join("Partial.dawproject");
    write_file(&file, &project, Some(&dir)).unwrap_or_else(|e| panic!("{e}"));
    let import = read_file(&file).unwrap_or_else(|e| panic!("{e}"));
    let clip = &import.project.arrangement.lanes[0].clips[0];
    assert_eq!(clip.loop_range, None, "the loop is unrolled, not left to loop points");
    let content = import.project.content(clip.content).unwrap();
    let LaneData::Notes(notes) = &content.lanes[0].data else { panic!("notes") };
    // At 120 BPM the content starts two beats in: notes at 0 and 1 are heard at 2 and 3.
    let heard: Vec<(f64, u8)> = notes.iter().map(|note| (note.time, note.key)).collect();
    assert_eq!(heard, vec![(2.0, 60), (3.0, 64)]);
    let _clean = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_note_tail_runs_to_the_clip_end_across_a_loop_boundary() {
    let dir = folder("note-tail");
    let wav = dir.join("kick.wav");
    std::fs::write(&wav, b"RIFF").unwrap();
    let mut project = sample_project(&wav);
    let content = project.contents.iter_mut().find(|content| content.id == ContentId(1)).unwrap();
    let LaneData::Notes(notes) = &mut content.lanes[0].data else { panic!("notes") };
    notes.push(Note::new(3.0, 2.0, 67, 0.8));
    content.length = 4.0;
    let clip = &mut project.arrangement.lanes[0].clips[0];
    clip.length = 6.0;
    clip.loop_range = Some(LoopRange { start: 0.0, end: 4.0 });
    let file = dir.join("Tail.dawproject");
    write_file(&file, &project, Some(&dir)).unwrap_or_else(|e| panic!("{e}"));
    let import = read_file(&file).unwrap_or_else(|e| panic!("{e}"));
    let clip = &import.project.arrangement.lanes[0].clips[0];
    let content = import.project.content(clip.content).unwrap();
    let LaneData::Notes(notes) = &content.lanes[0].data else { panic!("notes") };
    let tail = notes.iter().find(|note| note.key == 67).unwrap();
    assert_eq!((tail.time, tail.duration), (3.0, 2.0), "the tail is heard to beat 5, not cut at the loop end");
    let _clean = std::fs::remove_dir_all(&dir);
}

#[test]
fn muted_notes_and_turned_off_automation_are_left_out_with_warnings() {
    let dir = folder("omitted");
    let wav = dir.join("kick.wav");
    std::fs::write(&wav, b"RIFF").unwrap();
    let mut project = sample_project(&wav);
    let content = project.contents.iter_mut().find(|content| content.id == ContentId(1)).unwrap();
    let LaneData::Notes(notes) = &mut content.lanes[0].data else { panic!("notes") };
    notes[0].muted = true;
    project.channels.iter_mut().find(|channel| channel.id == ChannelId(2)).unwrap().automation[0].enabled = false;
    let file = dir.join("Omitted.dawproject");
    let warnings = write_file(&file, &project, Some(&dir)).unwrap_or_else(|e| panic!("{e}"));
    assert!(warnings.iter().any(|warning| warning.contains("muted notes")), "{warnings:?}");
    assert!(warnings.iter().any(|warning| warning.contains("turned-off automation")), "{warnings:?}");
    let import = read_file(&file).unwrap_or_else(|e| panic!("{e}"));
    let audio = &import.project;
    let content = audio.contents.iter().find(|content| content.id == ContentId(1)).unwrap();
    let LaneData::Notes(notes) = &content.lanes[0].data else { panic!("notes") };
    assert!(notes.iter().all(|note| note.key != 60), "the muted note is not played: {notes:?}");
    let channel = audio.channels.iter().find(|channel| channel.name == "Synth").unwrap();
    assert!(channel.automation.iter().all(|lane| lane.param != "volume"), "{:?}", channel.automation);
    let _clean = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_clip_with_its_own_warps_keeps_them_beside_a_linked_clip() {
    let dir = folder("own-warps");
    let wav = dir.join("kick.wav");
    std::fs::write(&wav, b"RIFF").unwrap();
    let mut project = sample_project(&wav);
    let mut second = project.arrangement.lanes[1].clips[0].clone();
    second.start = 12.0;
    second.audio.warp_markers =
        vec![WarpMarker { time: 0.0, audio_time: 0.0 }, WarpMarker { time: 4.0, audio_time: 1.5 }];
    project.arrangement.lanes[1].clips.push(second);
    let file = dir.join("Warps.dawproject");
    write_file(&file, &project, Some(&dir)).unwrap_or_else(|e| panic!("{e}"));
    let import = read_file(&file).unwrap_or_else(|e| panic!("{e}"));
    let clips = &import.project.arrangement.lanes[1].clips;
    assert_eq!(clips.len(), 2);
    assert_ne!(clips[0].audio.warp_markers, clips[1].audio.warp_markers);
    assert_eq!(clips[0].audio.warp_markers[1].audio_time, 2.0);
    assert_eq!(clips[1].audio.warp_markers[1].audio_time, 1.5);
    let _clean = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_forbidden_xml_character_is_replaced_and_reported() {
    let dir = folder("xml-char");
    let wav = dir.join("kick.wav");
    std::fs::write(&wav, b"RIFF").unwrap();
    let mut project = sample_project(&wav);
    project.tracks[0].name = "Bad\u{1}Name".into();
    let file = dir.join("Char.dawproject");
    let warnings = write_file(&file, &project, Some(&dir)).unwrap_or_else(|e| panic!("{e}"));
    assert!(warnings.iter().any(|warning| warning.contains("XML cannot hold")), "{warnings:?}");
    let import = read_file(&file).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(import.project.tracks[0].name, "Bad\u{FFFD}Name");
    let _clean = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_clip_with_warp_off_is_written_unwarped() {
    let dir = folder("warp-off");
    let wav = dir.join("kick.wav");
    std::fs::write(&wav, b"RIFF").unwrap();
    let mut project = sample_project(&wav);
    let clip = &mut project.arrangement.lanes[1].clips[0];
    clip.audio.warped = false;
    // Markers the model keeps but playback does not use must not become live Warps.
    clip.audio.warp_markers =
        vec![WarpMarker { time: 0.0, audio_time: 0.0 }, WarpMarker { time: 4.0, audio_time: 2.0 }];
    let file = dir.join("Unwarped.dawproject");
    write_file(&file, &project, Some(&dir)).unwrap_or_else(|e| panic!("{e}"));
    let xml = read_entry(&file, "project.xml");
    assert!(!xml.contains("<Warp "), "warp off writes no Warp points: {xml}");
    let import = read_file(&file).unwrap_or_else(|e| panic!("{e}"));
    let clip = &import.project.arrangement.lanes[1].clips[0];
    assert!(!clip.audio.warped, "warp off reads back off");
    assert!(clip.audio.warp_markers.is_empty());
    let _clean = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_transport_loop_and_scene_settings_are_reported() {
    let dir = folder("omitted-settings");
    let wav = dir.join("kick.wav");
    std::fs::write(&wav, b"RIFF").unwrap();
    let mut project = sample_project(&wav);
    project.transport.loop_range = Some(LoopRange { start: 0.0, end: 8.0 });
    project.transport.loop_enabled = true;
    project.launcher.scenes[0].tempo_bpm = Some(130.0);
    let file = dir.join("Settings.dawproject");
    let warnings = write_file(&file, &project, Some(&dir)).unwrap_or_else(|e| panic!("{e}"));
    assert!(warnings.iter().any(|warning| warning.contains("loop region")), "{warnings:?}");
    assert!(warnings.iter().any(|warning| warning.contains("scene")), "{warnings:?}");
    let _clean = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_negative_fade_is_clipped_with_a_warning() {
    let dir = folder("negative-fade");
    let file = dir.join("Fade.dawproject");
    let xml = br#"<Project version="1.0"><Application name="A" version="1"/><Structure><Track contentType="notes" id="t1" name="T"><Channel id="c1"><Devices/><Volume unit="linear" value="1"/></Channel></Track></Structure><Arrangement><Lanes><Lanes track="t1"><Clips><Clip time="0" duration="4" fadeInTime="-1" fadeTimeUnit="beats"><Notes><Note time="0" duration="1" key="60"/></Notes></Clip></Clips></Lanes></Lanes></Arrangement></Project>"#;
    zip_of(&file, &[("project.xml", xml)]);
    let import = read_file(&file).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(import.project.arrangement.lanes[0].clips[0].fade_in, 0.0);
    assert!(import.warnings.iter().any(|warning| warning.contains("negative fade-in")), "{:?}", import.warnings);
    let _clean = std::fs::remove_dir_all(&dir);
}

#[test]
fn note_expressions_in_a_track_lane_are_kept() {
    let dir = folder("lane-expression");
    let file = dir.join("Expression.dawproject");
    let xml = br#"<Project version="1.0"><Application name="A" version="1"/><Structure><Track contentType="notes" id="t1" name="T"><Channel id="c1"><Devices/><Volume unit="linear" value="1"/></Channel></Track></Structure><Arrangement><Lanes><Lanes track="t1"><Clips><Clip time="0" duration="4"><Lanes><Notes><Note time="0" duration="1" key="60"><Bend value="0.5"/></Note></Notes></Lanes></Clip></Clips></Lanes></Lanes></Arrangement></Project>"#;
    zip_of(&file, &[("project.xml", xml)]);
    let import = read_file(&file).unwrap_or_else(|e| panic!("{e}"));
    let clip = &import.project.arrangement.lanes[0].clips[0];
    let content = import.project.content(clip.content).unwrap();
    assert!(
        content.extensions.0.iter().any(|extension| extension.key == "note-expression"),
        "{:?}",
        content.extensions
    );
    let _clean = std::fs::remove_dir_all(&dir);
}

#[test]
fn tracks_nested_beyond_the_limit_are_left_out_with_a_warning() {
    let dir = folder("deep-tracks");
    let file = dir.join("Deep.dawproject");
    let mut xml = String::from("<Project version=\"1.0\"><Application name=\"A\" version=\"1\"/><Structure>");
    for depth in 0..70 {
        xml.push_str(&format!("<Track contentType=\"notes\" id=\"t{depth}\" name=\"T{depth}\">"));
    }
    xml.push_str("<Channel id=\"c1\"><Devices/><Volume unit=\"linear\" value=\"1\"/></Channel>");
    for _ in 0..70 {
        xml.push_str("</Track>");
    }
    xml.push_str("</Structure></Project>");
    zip_of(&file, &[("project.xml", xml.as_bytes())]);
    let import = read_file(&file).unwrap_or_else(|e| panic!("{e}"));
    assert!(import.project.tracks.len() <= 17, "{} tracks", import.project.tracks.len());
    assert!(import.warnings.iter().any(|warning| warning.contains("nested deeper")), "{:?}", import.warnings);
    let _clean = std::fs::remove_dir_all(&dir);
}

#[test]
fn seconds_tempo_points_use_the_tempo_before_them() {
    let dir = folder("tempo-seconds");
    let file = dir.join("Tempo.dawproject");
    let xml = br#"<Project version="1.0"><Application name="A" version="1"/><Transport><Tempo value="60" unit="bpm"/><TimeSignature numerator="4" denominator="4"/></Transport><Structure><Track contentType="notes" id="t1" name="T"><Channel id="c1"><Devices/><Volume unit="linear" value="1"/></Channel></Track></Structure><Arrangement><TempoAutomation timeUnit="seconds"><RealPoint time="0" value="60" interpolation="hold"/><RealPoint time="4" value="120" interpolation="hold"/></TempoAutomation><Lanes><Lanes track="t1"><Clips><Clip time="0" duration="8" fadeTimeUnit="seconds" fadeOutTime="1"><Notes><Note time="0" duration="1" key="60"/></Notes></Clip></Clips></Lanes></Lanes></Arrangement></Project>"#;
    zip_of(&file, &[("project.xml", xml)]);
    let import = read_file(&file).unwrap_or_else(|e| panic!("{e}"));
    let change = &import.project.transport.tempo_changes[0];
    assert_eq!((change.beat, change.bpm), (4.0, 120.0), "the 4-second change is beat 4 at 60 BPM");
    // The clip ends at 6 seconds (4 beats at 60, 2 at 120); its last second is beats 6 to 8.
    assert_eq!(import.project.arrangement.lanes[0].clips[0].fade_out, 2.0);
    let _clean = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_turned_off_send_is_kept_as_xml_not_as_a_live_route() {
    let dir = folder("send-off");
    let file = dir.join("Send.dawproject");
    let xml = br#"<Project version="1.0"><Application name="A" version="1"/><Structure><Track contentType="notes" id="t1" name="A"><Channel id="c1" role="regular"><Devices/><Volume unit="linear" value="1"/><Sends><Send destination="c2"><Enable value="false"/><Volume unit="linear" value="0.5"/></Send></Sends></Channel></Track><Track contentType="notes" id="t2" name="B"><Channel id="c2" role="regular"><Devices/><Volume unit="linear" value="1"/></Channel></Track></Structure></Project>"#;
    zip_of(&file, &[("project.xml", xml)]);
    let import = read_file(&file).unwrap_or_else(|e| panic!("{e}"));
    let channel = import.project.channels.iter().find(|channel| channel.name == "A").unwrap();
    assert!(channel.sends.is_empty(), "a disabled send is not a live route: {:?}", channel.sends);
    assert!(
        import.project.extensions.0.iter().any(|extension| extension.key == "send"),
        "{:?}",
        import.project.extensions
    );
    assert!(import.warnings.iter().any(|warning| warning.contains("turned-off send")), "{:?}", import.warnings);
    let _clean = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_unsupported_arrangement_timeline_is_kept_as_xml() {
    let dir = folder("arrangement-video");
    let file = dir.join("Video.dawproject");
    let xml = br#"<Project version="1.0"><Application name="A" version="1"/><Structure><Track contentType="video" id="t1" name="Video"><Channel id="c1"><Devices/><Volume unit="linear" value="1"/></Channel></Track></Structure><Arrangement><Lanes><Video timeUnit="beats"><File path="movie.mp4"/></Video></Lanes></Arrangement></Project>"#;
    zip_of(&file, &[("project.xml", xml)]);
    let import = read_file(&file).unwrap_or_else(|e| panic!("{e}"));
    assert!(
        import.project.extensions.0.iter().any(|extension| extension.key == "arrangement-timeline"),
        "{:?}",
        import.project.extensions
    );
    assert!(import.warnings.iter().any(|warning| warning.contains("not imported yet")), "{:?}", import.warnings);
    let _clean = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_nested_event_with_its_own_timing_is_reported() {
    let dir = folder("nested-timing");
    let file = dir.join("Nested.dawproject");
    let xml = br#"<Project version="1.0"><Application name="A" version="1"/><Structure><Track contentType="notes" id="t1" name="T"><Channel id="c1"><Devices/><Volume unit="linear" value="1"/></Channel></Track></Structure><Arrangement><Lanes><Lanes track="t1"><Clips><Clip time="0" duration="8"><Clips timeUnit="beats"><Clip time="4" duration="2"><Notes><Note time="0" duration="1" key="60"/></Notes></Clip></Clips></Clip></Clips></Lanes></Lanes></Arrangement></Project>"#;
    zip_of(&file, &[("project.xml", xml)]);
    let import = read_file(&file).unwrap_or_else(|e| panic!("{e}"));
    assert!(
        import.warnings.iter().any(|warning| warning.contains("nested event") && warning.contains("approximated")),
        "{:?}",
        import.warnings
    );
    let _clean = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_second_audio_lane_with_its_own_warps_is_reported() {
    let dir = folder("two-audio-lanes");
    let file = dir.join("Lanes.dawproject");
    let xml = br#"<Project version="1.0"><Application name="A" version="1"/><Structure><Track contentType="audio" id="t1" name="T"><Channel id="c1"><Devices/><Volume unit="linear" value="1"/></Channel></Track></Structure><Arrangement><Lanes><Lanes track="t1"><Clips><Clip time="0" duration="8"><Lanes timeUnit="beats"><Warps timeUnit="beats" contentTimeUnit="seconds"><Audio duration="2" channels="1" sampleRate="48000"><File path="a.wav"/></Audio><Warp time="0" contentTime="0"/><Warp time="8" contentTime="2"/></Warps><Warps timeUnit="beats" contentTimeUnit="seconds"><Audio duration="1" channels="1" sampleRate="48000"><File path="b.wav"/></Audio><Warp time="0" contentTime="0"/><Warp time="8" contentTime="1"/></Warps></Lanes></Clip></Clips></Lanes></Lanes></Arrangement></Project>"#;
    zip_of(&file, &[("project.xml", xml), ("a.wav", b"a"), ("b.wav", b"b")]);
    let import = read_file(&file).unwrap_or_else(|e| panic!("{e}"));
    assert!(
        import.warnings.iter().any(|warning| warning.contains("warp map")),
        "a lane whose map differs is reported: {:?}",
        import.warnings
    );
    let clip = &import.project.arrangement.lanes[0].clips[0];
    assert_eq!(clip.audio.warp_markers[1].audio_time, 2.0, "the first lane's map is the clip's");
    let content = import.project.content(clip.content).unwrap();
    assert_eq!(content.lanes.len(), 2, "both audio lanes are kept");
    let _clean = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_failed_embedded_extraction_does_not_use_a_sibling_file() {
    let dir = folder("failed-embedded");
    let file = dir.join("Broken.dawproject");
    let xml = br#"<Project version="1.0"><Application name="A" version="1"/><Structure><Track contentType="audio" id="t1" name="T"><Channel id="c1"><Devices/><Volume unit="linear" value="1"/></Channel></Track></Structure><Arrangement><Lanes><Lanes track="t1"><Clips><Clip time="0" duration="4"><Warps contentTimeUnit="seconds"><Audio duration="1" channels="1" sampleRate="48000"><File path="audio/kick.wav"/></Audio><Warp time="0" contentTime="0"/><Warp time="4" contentTime="1"/></Warps></Clip></Clips></Lanes></Lanes></Arrangement></Project>"#;
    zip_of_stored(&file, &[("project.xml", xml), ("audio/kick.wav", b"RIFF-ORIGINAL")]);
    let mut bytes = std::fs::read(&file).unwrap();
    let at = bytes.windows(b"RIFF-ORIGINAL".len()).position(|window| window == b"RIFF-ORIGINAL").unwrap();
    bytes[at + 4] ^= 0xff;
    std::fs::write(&file, bytes).unwrap();
    std::fs::create_dir_all(dir.join("audio")).unwrap();
    std::fs::write(dir.join("audio").join("kick.wav"), b"sibling").unwrap();
    let import = read_file(&file).unwrap_or_else(|e| panic!("{e}"));
    let region = import
        .project
        .contents
        .iter()
        .flat_map(|content| &content.lanes)
        .find_map(|lane| match &lane.data {
            LaneData::Audio(region) => Some(region),
            _ => None,
        })
        .unwrap();
    assert!(std::path::Path::new(&region.file).is_absolute(), "{} is not an unresolved cache identity", region.file);
    assert_eq!(region.absolute_file, None);
    let _clean = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_scene_holds_its_slots_directly_or_in_lanes() {
    let dir = folder("scene-slots");
    let file = dir.join("Scenes.dawproject");
    let xml = br#"<Project version="1.0"><Application name="A" version="1"/><Transport><Tempo value="120" unit="bpm"/><TimeSignature numerator="4" denominator="4"/></Transport><Structure><Track contentType="notes" id="t1" name="T"><Channel id="c1"><Devices/><Volume unit="linear" value="1"/></Channel></Track></Structure><Scenes><Scene name="Direct"><ClipSlot track="t1"><Clip time="0" duration="4"><Notes><Note time="0" duration="1" key="60"/></Notes></Clip></ClipSlot></Scene><Scene name="Seconds"><Lanes timeUnit="seconds"><ClipSlot track="t1"><Clip time="0" duration="4"><Notes><Note time="0" duration="1" key="62"/></Notes></Clip></ClipSlot></Lanes></Scene></Scenes></Project>"#;
    zip_of(&file, &[("project.xml", xml)]);
    let import = read_file(&file).unwrap_or_else(|e| panic!("{e}"));
    let column = &import.project.launcher.columns[0];
    assert_eq!(column.slots[0].clip.as_ref().map(|clip| clip.length), Some(4.0));
    assert_eq!(column.slots[1].clip.as_ref().map(|clip| clip.length), Some(8.0), "a 4-second slot is 8 beats");
    let _clean = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_vst_timeline_unit_wins_and_booleans_accept_zero_and_one() {
    let dir = folder("unit-bool");
    let file = dir.join("Bool.dawproject");
    let xml = br#"<Project version="1.0"><Application name="A" version="1"/><Structure><Track contentType="notes" id="t1" name="T"><Channel id="c1" role="regular" solo="0"><Devices><Vst3Plugin deviceID="0123456789ABCDEF0123456789ABCDEF" deviceName="Synth" deviceRole="audioFX" id="d1"><Parameters><RealParameter parameterID="7" value="50" min="0" max="100" unit="linear" id="p7" name="Cutoff"/></Parameters><Enabled value="0"/></Vst3Plugin></Devices><Volume unit="decibel" value="-6" id="vol"/></Channel></Track></Structure><Arrangement><Lanes><Lanes track="t1"><Clips><Clip time="0" duration="4" enable="0"><Notes><Note time="0" duration="1" key="60"/></Notes></Clip></Clips><Points timeUnit="beats" unit="normalized"><Target parameter="p7"/><RealPoint time="0" value="0.5" interpolation="linear"/></Points><Points timeUnit="beats" unit="decibel"><Target parameter="vol"/><RealPoint time="0" value="-6" interpolation="linear"/></Points></Lanes></Lanes></Arrangement></Project>"#;
    zip_of(&file, &[("project.xml", xml)]);
    let import = read_file(&file).unwrap_or_else(|e| panic!("{e}"));
    let channel = import.project.channels.iter().find(|channel| channel.name == "T").unwrap();
    assert!(!channel.solo);
    let clip = &import.project.arrangement.lanes[0].clips[0];
    assert!(!clip.enabled);
    assert!(!channel.devices[0].enabled);
    assert_eq!(channel.devices[0].params[0].value, 0.5);
    let cutoff = &channel.devices[0].automation[0];
    assert_eq!(cutoff.points[0].value, 0.5, "the timeline's normalized unit wins");
    let volume = channel.automation.iter().find(|lane| lane.param == "volume").unwrap();
    assert!((volume.points[0].value - 10f64.powf(-6.0 / 20.0)).abs() < 1e-9, "{:?}", volume.points[0]);
    let _clean = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_preset_for_another_vst3_class_is_kept_uninterpreted() {
    let dir = folder("class-mismatch");
    let file = dir.join("Class.dawproject");
    let xml = br#"<Project version="1.0"><Application name="A" version="1"/><Structure><Track contentType="notes" id="t1" name="T"><Channel id="c1" role="regular"><Devices><Vst3Plugin deviceID="0123456789ABCDEF0123456789ABCDEF" deviceName="Synth" deviceRole="audioFX" id="d1"><State path="state/synth.vstpreset"/></Vst3Plugin></Devices><Volume unit="linear" value="1"/></Channel></Track></Structure></Project>"#;
    let preset = vst3_preset("FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF", b"component", b"controller");
    zip_of(&file, &[("project.xml", xml), ("state/synth.vstpreset", &preset)]);
    let import = read_file(&file).unwrap_or_else(|e| panic!("{e}"));
    let channel = import.project.channels.iter().find(|channel| channel.name == "T").unwrap();
    let device = &channel.devices[0];
    assert_eq!(device.state, None, "another class's state is not attached");
    assert!(
        device.extensions.0.iter().any(|extension| extension.key == "VstPresetBuffer" && extension.data == preset),
        "the original preset is kept"
    );
    assert!(import.warnings.iter().any(|warning| warning.contains("not the XML's")), "{:?}", import.warnings);
    let _clean = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_loop_past_the_pass_cap_keeps_its_loop_points() {
    let dir = folder("loop-cap");
    let wav = dir.join("kick.wav");
    std::fs::write(&wav, b"RIFF").unwrap();
    let mut project = sample_project(&wav);
    let clip = &mut project.arrangement.lanes[0].clips[0];
    clip.length = 100_002.0;
    clip.loop_range = Some(LoopRange { start: 0.0, end: 1.0 });
    let file = dir.join("Long.dawproject");
    write_file(&file, &project, Some(&dir)).unwrap_or_else(|e| panic!("{e}"));
    let import = read_file(&file).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(import.project.arrangement.lanes[0].clips[0].loop_range, Some(LoopRange { start: 0.0, end: 1.0 }));
    let _clean = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_mute_lane_does_not_grow_on_each_round_trip() {
    let dir = folder("mute-pairs");
    let wav = dir.join("kick.wav");
    std::fs::write(&wav, b"RIFF").unwrap();
    let mut project = sample_project(&wav);
    let channel = project.channels.iter_mut().find(|channel| channel.name == "Synth").unwrap();
    channel.automation.push(suhina_model::AutomationLane {
        param: "mute".into(),
        points: vec![
            AutomationPoint { beat: 0.0, value: 0.0, curve: automation::Curve::STRAIGHT },
            AutomationPoint { beat: 4.0, value: 0.0, curve: automation::Curve::STRAIGHT },
            AutomationPoint { beat: 4.0, value: 1.0, curve: automation::Curve::STRAIGHT },
        ]
        .into(),
        enabled: true,
    });
    let first = dir.join("First.dawproject");
    write_file(&first, &project, Some(&dir)).unwrap_or_else(|e| panic!("{e}"));
    let once = read_file(&first).unwrap_or_else(|e| panic!("{e}"));
    let second = dir.join("Second.dawproject");
    write_file(&second, &once.project, Some(&dir)).unwrap_or_else(|e| panic!("{e}"));
    let twice = read_file(&second).unwrap_or_else(|e| panic!("{e}"));
    let count = |project: &Project| {
        project
            .channels
            .iter()
            .flat_map(|channel| &channel.automation)
            .find(|lane| lane.param == "mute")
            .map(|lane| lane.points.len())
            .unwrap_or(0)
    };
    assert_eq!(count(&once.project), count(&twice.project), "a hold pair does not grow on export");
    let _clean = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_clips_gain_transpose_and_envelope_are_reported() {
    let dir = folder("clip-audio-settings");
    let wav = dir.join("kick.wav");
    std::fs::write(&wav, b"RIFF").unwrap();
    let mut project = sample_project(&wav);
    let clip = &mut project.arrangement.lanes[1].clips[0];
    clip.audio.gain = 0.5;
    clip.audio.transpose = 2.0;
    clip.audio.gain_envelope.push(suhina_model::GainPoint { beat: 0.0, db: 3.0, curve: automation::Curve::STRAIGHT });
    let file = dir.join("Settings.dawproject");
    let warnings = write_file(&file, &project, Some(&dir)).unwrap_or_else(|e| panic!("{e}"));
    assert!(warnings.iter().any(|warning| warning.contains("gain envelope")), "{warnings:?}");
    assert!(warnings.iter().any(|warning| warning.contains("transpose")), "{warnings:?}");
    assert!(warnings.iter().any(|warning| warning.contains("its gain")), "{warnings:?}");
    let _clean = std::fs::remove_dir_all(&dir);
}

#[test]
fn writing_a_written_file_again_gives_the_same_xml() {
    let dir = folder("stable-write");
    let wav = dir.join("kick.wav");
    std::fs::write(&wav, b"RIFF").unwrap();
    let first = dir.join("First.dawproject");
    write_file(&first, &sample_project(&wav), Some(&dir)).unwrap_or_else(|e| panic!("{e}"));
    let import = read_file(&first).unwrap_or_else(|e| panic!("{e}"));
    let second = dir.join("Second.dawproject");
    write_file(&second, &import.project, Some(&dir)).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(read_entry(&first, "project.xml"), read_entry(&second, "project.xml"));
    let _clean = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_staging_file_left_by_another_save_is_untouched() {
    let dir = folder("staging");
    let wav = dir.join("kick.wav");
    std::fs::write(&wav, b"RIFF").unwrap();
    let file = dir.join("Mix.dawproject");
    let stale = dir.join("Mix.dawproject.saving");
    std::fs::write(&stale, b"another save's file").unwrap();
    write_file(&file, &sample_project(&wav), Some(&dir)).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(std::fs::read(&stale).unwrap(), b"another save's file");
    assert!(file.is_file());
    let _clean = std::fs::remove_dir_all(&dir);
}

/// A bus is written as a submix channel on a track with no tracks inside, and read back as one; a
/// group, which holds tracks, stays a group.
#[test]
fn a_bus_round_trips_and_a_group_stays_a_group() {
    let dir = folder("bus");
    let channel = |id: u32, role: ChannelRole, output: Option<u32>| Channel {
        role,
        output: output.map(ChannelId),
        ..Channel::new(ChannelId(id), format!("C{id}"))
    };
    let track = |id: u32, name: &str| Track { channel: Some(ChannelId(id + 1)), ..Track::new(TrackId(id), name) };
    let mut project = Project {
        tracks: vec![
            track(1, "Drums"),
            Track { parent: Some(TrackId(1)), ..track(2, "Kick") },
            Track { bus: true, ..track(3, "Bus") },
            track(4, "Return"),
        ],
        channels: vec![
            channel(1, ChannelRole::Master, None),
            channel(2, ChannelRole::Submix, Some(1)),
            channel(3, ChannelRole::Regular, Some(4)),
            channel(4, ChannelRole::Submix, Some(1)),
            channel(5, ChannelRole::Effect, Some(1)),
        ],
        ..Project::default()
    };
    project.assign_ids().unwrap();
    let path = dir.join("bus.dawproject");
    write_file(&path, &project, None).unwrap();
    let read = read_file(&path).unwrap().project;
    let kinds: Vec<(&str, bool)> = read.tracks.iter().map(|t| (t.name.as_str(), t.bus)).collect();
    assert_eq!(kinds, [("Drums", false), ("Kick", false), ("Bus", true), ("Return", false)]);
    let kick = read.channel_of_track(read.tracks[1].id).unwrap();
    assert_eq!(kick.output, read.tracks[2].channel, "Kick still plays into the bus");
    assert!(read.launcher.columns.iter().all(|c| c.track != read.tracks[2].id), "a bus has no clip slots");
}
