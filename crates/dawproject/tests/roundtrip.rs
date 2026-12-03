// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Reading hand-written DAWproject files and writing a project back out.

#![allow(clippy::unwrap_used, clippy::panic)]

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use suhina_dawproject::{DawProjectError, read_file, write_file};
use suhina_model::{
    AudioRegion, AutomationPoint, ChannelId, ChannelRole, Clip, ClipContent, ContentId, ContentKinds, ContentLane,
    Device, DeviceKind, DeviceParam, Extensions, LaneData, LaneId, LoopRange, Note, Project, Scene, SceneId, Slot,
    TempoPoint, TimeSignature, TimeSignatureChange, Track, TrackId, Transport, WarpMarker, automation,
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
            .any(|e| e.format == "dawproject" && e.key == "vst3-controller" && e.data == b"controller"),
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
    assert_eq!(region.file, "audio/kick.wav");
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
        audio_input: Default::default(),
        folder: false,
        crossfade_assign: Default::default(),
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
    assert!(region.file.starts_with("audio/"), "{}", region.file);
    assert!(std::path::Path::new(region.absolute_file.as_deref().unwrap()).is_file());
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
                read.push((region.file.clone(), std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"))));
            }
        }
    }
    read.sort();
    assert_eq!(
        read,
        vec![("audio/Kick.wav".to_string(), b"upper".to_vec()), ("audio/kick.wav".to_string(), b"lower".to_vec())]
    );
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
    let audio = import.project.contents.iter().flat_map(|c| &c.lanes).find_map(|l| match &l.data {
        LaneData::Audio(region) => Some(region),
        _ => None,
    });
    assert_eq!(audio.and_then(|a| a.absolute_file.as_ref()), None);
    assert!(!dir.join("escape.wav").exists());
    assert!(import.warnings.iter().any(|w| w.contains("leaves the package")), "{:?}", import.warnings);

    let _clean = std::fs::remove_dir_all(&dir);
}
