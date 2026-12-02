// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The Live Set writer against the reader: a set read, written and read again is the same
//! project, and a project with parts Live has no place for lists them
//! (`docs/spec/als-format.md` › Writing a Live Set).
//!
//! `SUHINA_ALS_WRITE_DIR=<folder>` also writes each test set there as a `.als` file, with the
//! sample it uses, to open in Live by hand.
#![allow(clippy::unwrap_used, clippy::panic)] // test helpers outside #[test] functions

use std::path::{Path, PathBuf};

use suhina_als::{read_gzip, read_xml, write_gzip, write_xml};
use suhina_model::{ChannelRole, DeviceKind, DeviceParam, LaneData, Project, Rgb, StretchMode};

fn manual(name: &str, value: &str) -> String {
    format!(r#"<{name}><Manual Value="{value}"/></{name}>"#)
}

fn mixer(volume: &str, pan: &str, on: bool, sends: &[&str]) -> String {
    let sends: String = sends
        .iter()
        .enumerate()
        .map(|(i, v)| format!(r#"<TrackSendHolder Id="{i}">{}</TrackSendHolder>"#, manual("Send", v)))
        .collect();
    format!(
        "<Mixer><Sends>{sends}</Sends>{}{}{}</Mixer>",
        manual("Speaker", if on { "true" } else { "false" }),
        manual("Pan", pan),
        manual("Volume", volume)
    )
}

fn note(time: f64, duration: f64, velocity: f64, muted: bool) -> String {
    let enabled = if muted { r#" IsEnabled="false""# } else { "" };
    format!(
        r#"<MidiNoteEvent Time="{time}" Duration="{duration}" Velocity="{velocity}" OffVelocity="64" NoteId="1"{enabled}/>"#
    )
}

fn key(key: u8, notes: &str) -> String {
    format!(r#"<KeyTrack Id="0"><Notes>{notes}</Notes><MidiKey Value="{key}"/></KeyTrack>"#)
}

/// A MIDI clip: placement, loop fields and keys.
fn midi_clip(time: f64, extent: (f64, f64), lp: (f64, f64, f64, bool), name: &str, scale: &str, keys: &str) -> String {
    let (start, end) = extent;
    let (loop_start, loop_end, relative, on) = lp;
    format!(
        r#"<MidiClip Id="0" Time="{time}"><CurrentStart Value="{start}"/><CurrentEnd Value="{end}"/>
           <Loop><LoopStart Value="{loop_start}"/><LoopEnd Value="{loop_end}"/><StartRelative Value="{relative}"/>
           <LoopOn Value="{on}"/><OutMarker Value="{loop_end}"/></Loop>
           <Name Value="{name}"/><Disabled Value="false"/>{scale}<Notes><KeyTracks>{keys}</KeyTracks></Notes></MidiClip>"#
    )
}

fn audio_clip(time: f64, extent: (f64, f64), warped: bool, loop_end: f64) -> String {
    let (start, end) = extent;
    format!(
        r#"<AudioClip Id="0" Time="{time}"><CurrentStart Value="{start}"/><CurrentEnd Value="{end}"/>
           <Loop><LoopStart Value="0"/><LoopEnd Value="{loop_end}"/><StartRelative Value="0"/>
           <LoopOn Value="false"/><OutMarker Value="{loop_end}"/></Loop>
           <Name Value="tone"/><Disabled Value="false"/>
           <SampleRef><FileRef><RelativePath Value="Samples/tone.wav"/><Path Value=""/></FileRef>
             <DefaultDuration Value="192000"/><DefaultSampleRate Value="48000"/></SampleRef>
           <WarpMarkers><WarpMarker Id="0" SecTime="0" BeatTime="0"/><WarpMarker Id="1" SecTime="4" BeatTime="8"/></WarpMarkers>
           <WarpMode Value="4"/><IsWarped Value="{warped}"/><SampleVolume Value="0.5011872053"/>
           <PitchCoarse Value="-3"/><PitchFine Value="25"/></AudioClip>"#
    )
}

fn slots(clips: &[Option<String>]) -> String {
    let slots: String = clips
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let value = c.as_ref().map_or("<Value/>".to_string(), |c| format!("<Value>{c}</Value>"));
            format!(r#"<ClipSlot Id="{i}"><ClipSlot>{value}</ClipSlot><HasStop Value="{}"/></ClipSlot>"#, i != 1)
        })
        .collect();
    format!("<ClipSlotList>{slots}</ClipSlotList>")
}

#[allow(clippy::too_many_arguments)] // one argument per part of the hand-written track
fn track(
    element: &str,
    id: u32,
    name: &str,
    group: i32,
    output: &str,
    mixer: &str,
    sequencer: &str,
    devices: &str,
) -> String {
    format!(
        r#"<{element} Id="{id}"><Name><EffectiveName Value="{name}"/></Name><TrackGroupId Value="{group}"/>
           <DeviceChain><AudioOutputRouting><Target Value="{output}"/></AudioOutputRouting>{mixer}{sequencer}
           <DeviceChain><Devices>{devices}</Devices></DeviceChain></DeviceChain></{element}>"#
    )
}

fn device(tag: &str, values: &[(&str, &str)]) -> String {
    let inner: String = values.iter().map(|(n, v)| manual(n, v)).collect();
    format!(r#"<{tag} Id="0">{}<UserName Value=""/>{inner}</{tag}>"#, manual("On", "true"))
}

/// A Live Set using most of what the reader reads: tempo and signature changes, a loop region,
/// locators, a group, MIDI, audio and return tracks, sends, session and arrangement clips with
/// muted notes and a scale, warped and unwarped audio, Live devices, racks and a VST3 plug-in.
fn rich_set() -> String {
    let scale = r#"<IsInKey Value="true"/><ScaleInformation><Root Value="9"/><Name Value="1"/></ScaleInformation>"#;
    let bass_keys = key(45, &(note(0.0, 0.5, 100.0, false) + &note(1.5, 0.25, 63.5, true)))
        + &key(52, &note(1.0, 0.5, 127.0, false));
    let bass_session = midi_clip(0.0, (0.0, 4.0), (0.0, 4.0, 1.0, true), "Bass loop", scale, &bass_keys);
    let bass_arrangement =
        midi_clip(16.0, (16.0, 22.0), (2.0, 8.0, 0.0, false), "Bass line", "", &key(40, &note(2.0, 1.0, 90.0, false)));
    let kick_session = midi_clip(
        0.0,
        (0.0, 4.0),
        (0.0, 4.0, 0.0, true),
        "Kick",
        "",
        &key(36, &(note(0.0, 0.25, 120.0, false) + &note(1.0, 0.25, 120.0, false))),
    );
    let audio_session = audio_clip(0.0, (0.0, 8.0), true, 8.0);
    let audio_arrangement = audio_clip(8.0, (8.0, 10.0), false, 2.0);

    let reverb = device("Reverb", &[("DecayTime", "2500"), ("MixDirect", "0.4"), ("RoomSize", "80")]);
    let delay = device("Delay", &[("Feedback", "0.45"), ("DryWet", "0.3"), ("DelayLine_PingPong", "true")]);
    let utility = device("StereoGain", &[("Gain", "0.5011872053"), ("StereoWidth", "1.2")]);
    let eq3 = device("FilterEQ3", &[("GainLo", "0.5"), ("LowOn", "true")]);
    let pitch = device("MidiPitcher", &[("Pitch", "12")]);
    let saturator = device("Saturator", &[("PreDrive", "6"), ("Type", "2")]);
    let rack = format!(
        r#"<AudioEffectGroupDevice Id="1">{}<UserName Value="Space"/>
           <Branches>
             <AudioEffectBranch Id="0"><Name><UserName Value="Dry"/></Name><IsSoloed Value="false"/>
               <DeviceChain><AudioToAudioDeviceChain><Devices>{utility}</Devices></AudioToAudioDeviceChain></DeviceChain>
               <MixerDevice>{}{}{}</MixerDevice></AudioEffectBranch>
             <AudioEffectBranch Id="1"><Name><UserName Value="Wet"/></Name><IsSoloed Value="false"/>
               <DeviceChain><AudioToAudioDeviceChain><Devices>{saturator}</Devices></AudioToAudioDeviceChain></DeviceChain>
               <MixerDevice>{}{}{}</MixerDevice></AudioEffectBranch>
           </Branches>
           <MacroControls.0><Manual Value="63.5"/></MacroControls.0><MacroDisplayNames.0 Value="Size"/></AudioEffectGroupDevice>"#,
        manual("On", "true"),
        manual("Volume", "1"),
        manual("Panorama", "-0.5"),
        manual("Speaker", "true"),
        manual("Volume", "0.5"),
        manual("Panorama", "0.5"),
        manual("Speaker", "false"),
    );
    // A VST3 plug-in with made-up state (no real plug-in's state is committed).
    let vst3 = format!(
        r#"<PluginDevice Id="2">{}<UserName Value=""/><PluginDesc><Vst3PluginInfo Id="0"><Name Value="Test Synth"/>
           <Uid><Fields.0 Value="1450735460"/><Fields.1 Value="-1"/><Fields.2 Value="16"/><Fields.3 Value="-2023406815"/></Uid>
           <DeviceType Value="1"/><Preset><Vst3Preset Id="0"><ProcessorState>0001020304FF</ProcessorState>
           <ControllerState>CAFE</ControllerState></Vst3Preset></Preset></Vst3PluginInfo></PluginDesc></PluginDevice>"#,
        manual("On", "false"),
    );

    let sequencer = |slot_clips: &[Option<String>], timeable: &str, arrangement: &str| {
        format!(
            "<MainSequencer>{}<{timeable}><ArrangerAutomation><Events>{arrangement}</Events></ArrangerAutomation></{timeable}></MainSequencer>",
            slots(slot_clips)
        )
    };
    let tracks = [
        track(
            "GroupTrack",
            20,
            "Drums",
            -1,
            "AudioOut/Main",
            &mixer("0.8", "0", true, &["0.0003162277571", "0.0003162277571"]),
            "",
            "",
        ),
        track(
            "MidiTrack",
            21,
            "Kick",
            20,
            "AudioOut/GroupTrack",
            &mixer("1", "0.1", true, &["0.25", "0.0003162277571"]),
            &sequencer(&[Some(kick_session), None, None], "ClipTimeable", ""),
            "",
        ),
        track(
            "MidiTrack",
            22,
            "Bass",
            -1,
            "AudioOut/Main",
            &mixer("0.7", "-0.25", true, &["0.5", "0.125"]),
            &sequencer(&[Some(bass_session), None, None], "ClipTimeable", &bass_arrangement),
            &(pitch + &vst3),
        ),
        track(
            "AudioTrack",
            23,
            "Tone",
            -1,
            "AudioOut/Main",
            &mixer("0.5011872053", "0.5", false, &["0.0003162277571", "0.3"]),
            &sequencer(&[None, Some(audio_session), None], "Sample", &audio_arrangement),
            &(eq3 + &rack),
        ),
        track("ReturnTrack", 24, "A-Reverb", -1, "AudioOut/Main", &mixer("1", "0", true, &[]), "", &reverb),
        track("ReturnTrack", 25, "B-Delay", -1, "AudioOut/Main", &mixer("0.9", "0", true, &[]), "", &delay),
    ]
    .concat();
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<Ableton MajorVersion="5" MinorVersion="12.0_12402" Creator="Ableton Live 12.4.6">
  <LiveSet>
    <Tracks>{tracks}</Tracks>
    <MainTrack>
      <AutomationEnvelopes><Envelopes>
        <AutomationEnvelope Id="0"><EnvelopeTarget><PointeeId Value="100"/></EnvelopeTarget><Automation><Events>
          <FloatEvent Id="0" Time="-63072000" Value="97"/><FloatEvent Id="1" Time="16" Value="110"/>
          <FloatEvent Id="2" Time="32" Value="124"/></Events></Automation></AutomationEnvelope>
        <AutomationEnvelope Id="1"><EnvelopeTarget><PointeeId Value="101"/></EnvelopeTarget><Automation><Events>
          <EnumEvent Id="0" Time="-63072000" Value="200"/><EnumEvent Id="1" Time="12" Value="201"/></Events></Automation></AutomationEnvelope>
      </Envelopes></AutomationEnvelopes>
      <DeviceChain><Mixer>{}{}{}
        <Tempo><Manual Value="97"/><AutomationTarget Id="100"/></Tempo>
        <TimeSignature><Manual Value="201"/><AutomationTarget Id="101"/></TimeSignature>
      </Mixer><DeviceChain><Devices>{}</Devices></DeviceChain></DeviceChain>
    </MainTrack>
    <Scenes>
      <Scene Id="0"><Name Value="Intro"/><Tempo Value="90"/><IsTempoEnabled Value="true"/></Scene>
      <Scene Id="1"><Name Value="Verse"/><Tempo Value="120"/><IsTempoEnabled Value="false"/></Scene>
      <Scene Id="2"><Name Value=""/><Tempo Value="120"/><IsTempoEnabled Value="false"/></Scene>
    </Scenes>
    <Locators><Locators>
      <Locator Id="0"><Time Value="0"/><Name Value="Start"/></Locator>
      <Locator Id="1"><Time Value="16"/><Name Value="Drop &amp; more"/></Locator>
    </Locators></Locators>
    <Transport><LoopOn Value="true"/><LoopStart Value="4"/><LoopLength Value="16"/></Transport>
  </LiveSet>
</Ableton>"#,
        manual("Speaker", "true"),
        manual("Pan", "0"),
        manual("Volume", "0.9"),
        device("StereoGain", &[("Gain", "0.8")]),
    )
}

/// `value` as debug text with the open project's object ids (`NoteId(12)`, `ClipId(3)` …) left
/// out: a read hands them out in its own order, and they are not part of what is saved.
fn without_ids(value: &impl std::fmt::Debug) -> String {
    let text = format!("{value:?}");
    let mut out = String::with_capacity(text.len());
    let mut rest = text.as_str();
    while let Some(at) = rest.find("Id(") {
        let (before, after) = rest.split_at(at + 3);
        out.push_str(before);
        let digits = after.chars().take_while(char::is_ascii_digit).count();
        rest = &after[digits..];
    }
    out.push_str(rest);
    out
}

/// Reads `xml`, writes the project, reads that: both projects and the written XML.
fn read_write_read(xml: &str) -> (Project, Project, String, Vec<String>) {
    let first = read_xml(xml).unwrap_or_else(|e| panic!("{e}")).project;
    let written = write_xml(&first);
    let second = read_xml(&written.xml).unwrap_or_else(|e| panic!("{e}\n{}", written.xml)).project;
    (first, second, written.xml, written.warnings)
}

#[test]
fn a_set_read_written_and_read_again_is_the_same_project() {
    let (first, second, _, warnings) = read_write_read(&rich_set());
    assert_eq!(without_ids(&first.tracks), without_ids(&second.tracks));
    assert_eq!(without_ids(&first.channels), without_ids(&second.channels));
    assert_eq!(without_ids(&first.launcher), without_ids(&second.launcher));
    assert_eq!(without_ids(&first.arrangement), without_ids(&second.arrangement));
    assert_eq!(without_ids(&first.contents), without_ids(&second.contents));
    assert_eq!(without_ids(&first.transport), without_ids(&second.transport));
    assert_eq!(without_ids(&first), without_ids(&second));
    assert!(warnings.is_empty(), "{warnings:?}");
}

#[test]
fn writing_again_gives_the_same_file() {
    let (_, second, xml, _) = read_write_read(&rich_set());
    assert_eq!(write_xml(&second).xml, xml);
}

#[test]
fn the_rich_set_reads_as_expected() {
    // Guards the test set itself: if the reader stopped reading a part, the round trip above
    // would pass with that part missing on both sides.
    let p = read_xml(&rich_set()).unwrap().project;
    assert_eq!(p.transport.tempo_bpm, 97.0);
    assert_eq!(p.transport.tempo_changes.len(), 2);
    assert_eq!(p.transport.time_signature_changes.len(), 1);
    assert!(p.transport.loop_enabled);
    assert_eq!(p.arrangement.markers.len(), 2);
    assert_eq!(p.tracks.len(), 6);
    assert_eq!(p.tracks[1].parent, Some(p.tracks[0].id));
    assert_eq!(p.channels.iter().filter(|c| c.role == ChannelRole::Effect).count(), 2);
    let tone = p.channels.iter().find(|c| c.name == "Tone").unwrap();
    assert_eq!(tone.sends.len(), 1);
    assert!(tone.devices[1].as_group().is_some_and(|g| g.branches.len() == 2));
    let bass = p.channels.iter().find(|c| c.name == "Bass").unwrap();
    assert!(matches!(bass.devices[1].kind, DeviceKind::Vst3 { .. }));
    let notes = p.contents.iter().filter_map(|c| match &c.lanes[0].data {
        LaneData::Notes(n) => Some(n.iter().filter(|n| n.muted).count()),
        LaneData::Audio(_) => None,
    });
    assert_eq!(notes.sum::<usize>(), 1);
    assert!(p.contents.iter().any(|c| c.scale.is_some()));
    assert_eq!(p.launcher.scenes.len(), 3);
}

#[test]
fn gzip_written_set_reads_back() {
    let project = read_xml(&rich_set()).unwrap().project;
    let mut bytes = Vec::new();
    write_gzip(&project, &|_| None, &mut bytes).unwrap();
    assert_eq!(&bytes[..2], &[0x1f, 0x8b]);
    assert_eq!(without_ids(&read_gzip(bytes.as_slice()).unwrap().project), without_ids(&project));
}

#[test]
fn what_live_has_no_place_for_is_listed() {
    let mut project = read_xml(&rich_set()).unwrap().project;
    project.tracks[2].color = Some(Rgb(200, 10, 10));
    let bass = project.tracks[2].channel.unwrap();
    let channel = project.channels.iter_mut().find(|c| c.id == bass).unwrap();
    let mut clap =
        suhina_model::Device::new("Surge XT", DeviceKind::Clap { id: "org.surge-synth-team.surge-xt".into() });
    clap.params.push(DeviceParam::new("1", 0.5));
    channel.devices.push(clap);
    channel.devices.push(suhina_model::Device::new("Limiter", DeviceKind::Builtin("limiter".into())));
    let first_clip = project.launcher.columns[1].slots[0].clip.as_mut().unwrap();
    first_clip.fade_in = 0.5;
    let content = first_clip.content;
    if let Some(c) = project.contents.iter_mut().find(|c| c.id == content) {
        let mut lanes = c.lanes.clone().into_inner();
        if let LaneData::Notes(notes) = &mut lanes[0].data {
            notes.iter_mut().for_each(|n| n.channel = 3);
        }
        c.lanes = lanes.into();
    }
    let session = project.launcher.columns.iter_mut().flat_map(|c| &mut c.slots).filter_map(|s| s.clip.as_mut());
    let arranged = project.arrangement.lanes.iter_mut().flat_map(|l| &mut l.clips);
    for clip in session.chain(arranged) {
        clip.audio.stretch = StretchMode::Tonal;
    }
    let warnings = write_xml(&project).warnings;
    let has = |text: &str| warnings.iter().any(|w| w.contains(text));
    assert!(has("track colors"), "{warnings:?}");
    assert!(has("CLAP"), "{warnings:?}");
    assert!(has("Limiter has no Live counterpart"), "{warnings:?}");
    assert!(has("fades"), "{warnings:?}");
    assert!(has("MIDI channels"), "{warnings:?}");
    assert!(has("Tonal"), "{warnings:?}");
}

#[test]
fn suhina_projects_of_every_version_write_a_set_that_reads_back() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../project-file/tests/versions");
    let mut checked = 0;
    for entry in std::fs::read_dir(&folder).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|e| e != "suhina") {
            continue;
        }
        let project = suhina_project_file::read_file(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let written = write_xml(&project);
        let back = read_xml(&written.xml).unwrap_or_else(|e| panic!("{}: {e}", path.display())).project;
        assert_supported_parts_match(&project, &back, &path);
        checked += 1;
        write_for_live(&format!("version-{}", path.file_stem().unwrap().to_string_lossy()), &project);
    }
    assert!(checked >= 19);
}

/// The parts a Live Set holds, compared by name and position since ids are new after a read.
fn assert_supported_parts_match(ours: &Project, back: &Project, path: &Path) {
    let at = path.display();
    assert_eq!(ours.transport.tempo_bpm, back.transport.tempo_bpm, "{at}");
    assert_eq!(ours.transport.time_signature, back.transport.time_signature, "{at}");
    assert_eq!(ours.launcher.scenes.len(), back.launcher.scenes.len(), "{at}");
    let names = |p: &Project| {
        let mut names: Vec<String> = p
            .tracks
            .iter()
            .filter(|t| t.channel.and_then(|c| p.channel(c)).is_none_or(|c| c.role != ChannelRole::Master))
            .map(|t| t.name.clone())
            .collect();
        names.sort();
        names
    };
    assert_eq!(names(ours), names(back), "{at}");
    for track in &ours.tracks {
        let Some(theirs) = back.tracks.iter().find(|t| t.name == track.name) else { continue };
        let channel = |p: &Project, t: &suhina_model::Track| t.channel.and_then(|c| p.channel(c)).cloned();
        if let (Some(a), Some(b)) = (channel(ours, track), channel(back, theirs)) {
            assert!((a.volume - b.volume).abs() < 1e-9 && a.pan == b.pan && a.mute == b.mute, "{at}: {}", track.name);
        }
        let clips = |p: &Project, t: &suhina_model::Track| -> Vec<(f64, f64, f64)> {
            p.arrangement
                .lanes
                .iter()
                .filter(|l| l.track == Some(t.id))
                .flat_map(|l| &l.clips)
                .map(|c| (c.start, c.length, c.offset))
                .collect()
        };
        let mut a = clips(ours, track);
        a.sort_by(|x, y| x.0.total_cmp(&y.0));
        if back.tracks.iter().any(|t| t.name == track.name && (t.content.notes || t.content.audio)) {
            assert_eq!(a, clips(back, theirs), "{at}: {}", track.name);
        }
    }
}

/// With `SUHINA_ALS_WRITE_DIR` set, writes `project` there as `<name>.als` (and a test tone at
/// `Samples/tone.wav`), for opening in Live.
fn write_for_live(name: &str, project: &Project) {
    let Some(folder) = std::env::var_os("SUHINA_ALS_WRITE_DIR").map(PathBuf::from) else { return };
    std::fs::create_dir_all(folder.join("Samples")).unwrap();
    write_tone(&folder.join("Samples/tone.wav"));
    let warnings = suhina_als::write_file(&folder.join(format!("{name}.als")), project, &|_| None).unwrap();
    std::fs::write(folder.join(format!("{name}.warnings.txt")), warnings.join("\n")).unwrap();
}

#[test]
fn write_the_rich_set_for_live() {
    write_for_live("rich", &read_xml(&rich_set()).unwrap().project);
}

/// Four seconds of a 220 Hz tone, 48 kHz, 16-bit mono.
fn write_tone(path: &Path) {
    let frames: u32 = 192_000;
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + frames * 2).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&48_000u32.to_le_bytes());
    bytes.extend_from_slice(&96_000u32.to_le_bytes());
    bytes.extend_from_slice(&2u16.to_le_bytes());
    bytes.extend_from_slice(&16u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&(frames * 2).to_le_bytes());
    for i in 0..frames {
        let sample = (f64::from(i) * 220.0 * std::f64::consts::TAU / 48_000.0).sin() * 8000.0;
        bytes.extend_from_slice(&(sample as i16).to_le_bytes());
    }
    std::fs::write(path, bytes).unwrap();
}
