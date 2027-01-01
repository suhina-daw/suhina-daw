// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests against small Live Set XML documents written by hand from `docs/spec/als-format.md`.

use std::io::Write;

use suhina_als::{AlsError, read_gzip, read_xml};
use suhina_model::{ChannelRole, LaneData, LoopRange, TempoPoint, TimeSignature, TimeSignatureChange};

fn mixer(volume: &str, pan: &str, on: &str, sends: &[&str]) -> String {
    let sends: String = sends
        .iter()
        .enumerate()
        .map(|(i, v)| format!(r#"<TrackSendHolder Id="{i}"><Send><Manual Value="{v}"/></Send></TrackSendHolder>"#))
        .collect();
    format!(
        r#"<Mixer><Sends>{sends}</Sends><Speaker><Manual Value="{on}"/></Speaker>
           <Pan><Manual Value="{pan}"/></Pan><Volume><Manual Value="{volume}"/></Volume></Mixer>"#
    )
}

fn midi_clip(time: &str, start: &str, end: &str, loop_on: &str, loop_end: &str, notes: &str) -> String {
    format!(
        r#"<MidiClip Id="0" Time="{time}">
             <CurrentStart Value="{start}"/><CurrentEnd Value="{end}"/>
             <Loop><LoopStart Value="0"/><LoopEnd Value="{loop_end}"/><StartRelative Value="0"/>
                   <LoopOn Value="{loop_on}"/><OutMarker Value="{loop_end}"/></Loop>
             <Name Value="Clip"/><Disabled Value="false"/>
             <Notes><KeyTracks>{notes}</KeyTracks></Notes>
           </MidiClip>"#
    )
}

fn key_track(key: u8, events: &str) -> String {
    format!(r#"<KeyTrack Id="0"><Notes>{events}</Notes><MidiKey Value="{key}"/></KeyTrack>"#)
}

/// Two MIDI tracks, one audio track, one return; two scenes.
fn live_set() -> String {
    let note = |t: &str, d: &str, v: &str| {
        format!(r#"<MidiNoteEvent Time="{t}" Duration="{d}" Velocity="{v}" OffVelocity="64" NoteId="1"/>"#)
    };
    let arrangement_clip = midi_clip("8", "8", "12", "false", "4", &key_track(64, &note("1", "2", "63.5")));
    let session_clip = midi_clip("0", "0", "8", "true", "8", &key_track(60, &note("0", "1", "127")));
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<Ableton MajorVersion="5" MinorVersion="12.0_12402" Creator="Ableton Live 12.4.6">
  <LiveSet>
    <Tracks>
      <MidiTrack Id="12">
        <Name><EffectiveName Value="1-MIDI"/></Name><TrackGroupId Value="-1"/>
        <DeviceChain>
          <AudioOutputRouting><Target Value="AudioOut/Main"/></AudioOutputRouting>
          {mixer_midi}
          <MainSequencer>
            <ClipSlotList>
              <ClipSlot Id="0"><ClipSlot><Value>{session_clip}</Value></ClipSlot><HasStop Value="true"/></ClipSlot>
              <ClipSlot Id="1"><ClipSlot><Value/></ClipSlot><HasStop Value="false"/></ClipSlot>
            </ClipSlotList>
            <ClipTimeable><ArrangerAutomation><Events>{arrangement_clip}</Events></ArrangerAutomation></ClipTimeable>
          </MainSequencer>
          <DeviceChain><Devices/></DeviceChain>
        </DeviceChain>
      </MidiTrack>
      <AudioTrack Id="8">
        <Name><EffectiveName Value="3-Audio"/></Name><TrackGroupId Value="-1"/>
        <DeviceChain>
          {mixer_audio}
          <MainSequencer>
            <ClipSlotList>
              <ClipSlot Id="0"><ClipSlot><Value><AudioClip Id="0" Time="0"/></Value></ClipSlot><HasStop Value="true"/></ClipSlot>
              <ClipSlot Id="1"><ClipSlot><Value/></ClipSlot><HasStop Value="true"/></ClipSlot>
            </ClipSlotList>
          </MainSequencer>
        </DeviceChain>
      </AudioTrack>
      <ReturnTrack Id="2">
        <Name><EffectiveName Value="A-Reverb"/></Name><TrackGroupId Value="-1"/>
        <DeviceChain>{mixer_return}<DeviceChain><Devices><AutoFilter Id="0"/></Devices></DeviceChain></DeviceChain>
      </ReturnTrack>
    </Tracks>
    <MainTrack>
      <DeviceChain><Mixer>
        <Speaker><Manual Value="true"/></Speaker><Pan><Manual Value="0"/></Pan><Volume><Manual Value="1"/></Volume>
        <Tempo><Manual Value="128"/></Tempo><TimeSignature><Manual Value="201"/></TimeSignature>
      </Mixer></DeviceChain>
    </MainTrack>
    <Scenes>
      <Scene Id="0"><Name Value="Intro"/><Tempo Value="90"/><IsTempoEnabled Value="true"/></Scene>
      <Scene Id="5"><Name Value=""/><Tempo Value="120"/><IsTempoEnabled Value="false"/></Scene>
    </Scenes>
  </LiveSet>
</Ableton>"#,
        mixer_midi = mixer("1", "0", "true", &["0.0003162277571"]),
        mixer_audio = mixer("0.5011872053", "-1", "false", &["0.2511887252"]),
        mixer_return = mixer("1", "0", "true", &["0.0003162277571"]),
    )
}

#[test]
fn reads_transport_tracks_and_mixer() {
    let import = read_xml(&live_set()).unwrap();
    let p = &import.project;
    assert_eq!(p.transport.tempo_bpm, 128.0);
    assert_eq!(p.tracks.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["1-MIDI", "3-Audio", "A-Reverb"]);

    let main = p.channels.iter().find(|c| c.role == ChannelRole::Master).unwrap();
    assert_eq!(main.volume, 1.0);

    let audio = p.channels.iter().find(|c| c.name == "3-Audio").unwrap();
    assert!((audio.volume - 0.501).abs() < 1e-3);
    assert_eq!(audio.pan, -1.0);
    assert!(audio.mute);
    let ret = p.channels.iter().find(|c| c.name == "A-Reverb").unwrap();
    assert_eq!(ret.role, ChannelRole::Effect);
    assert_eq!(audio.sends.len(), 1);
    assert_eq!(audio.sends[0].target, ret.id);
    assert!((audio.sends[0].level - 0.251).abs() < 1e-3);

    // A send at -70 dB ("-inf" in Live) is no send.
    let midi = p.channels.iter().find(|c| c.name == "1-MIDI").unwrap();
    assert!(midi.sends.is_empty());
    assert!(!midi.mute);
}

#[test]
fn reads_arrangement_clip_and_notes() {
    let p = read_xml(&live_set()).unwrap().project;
    let lane = p.arrangement.lanes.iter().find(|l| l.name == "1-MIDI").unwrap();
    let clip = &lane.clips[0];
    assert_eq!((clip.start, clip.length, clip.offset), (8.0, 4.0, 0.0));
    assert_eq!(clip.loop_range, None);

    let content = p.content(clip.content).unwrap();
    let LaneData::Notes(notes) = &content.lanes[0].data else { panic!("expected notes") };
    assert_eq!(notes.len(), 1);
    assert_eq!((notes[0].key, notes[0].time, notes[0].duration), (64, 1.0, 2.0));
    assert!((notes[0].velocity - 0.5).abs() < 1e-6);
}

/// A clip with one enabled note and one deactivated note (`IsEnabled="false"`): the deactivated
/// note is kept and read as muted, not dropped (`docs/spec/als-format.md` › Notes).
#[test]
fn a_deactivated_note_is_read_as_muted() {
    let events = concat!(
        r#"<MidiNoteEvent Time="0" Duration="1" Velocity="100" OffVelocity="64" NoteId="1"/>"#,
        r#"<MidiNoteEvent Time="1" Duration="1" Velocity="100" OffVelocity="64" NoteId="2" IsEnabled="false"/>"#,
    );
    let clip = midi_clip("0", "0", "4", "false", "4", &key_track(60, events));
    let xml = format!(
        r#"<Ableton><LiveSet><Tracks><MidiTrack Id="1"><Name><EffectiveName Value="Keys"/></Name>
           <DeviceChain><MainSequencer><ClipSlotList>
             <ClipSlot Id="0"><ClipSlot><Value>{clip}</Value></ClipSlot><HasStop Value="true"/></ClipSlot>
           </ClipSlotList></MainSequencer></DeviceChain></MidiTrack></Tracks></LiveSet></Ableton>"#
    );
    let p = read_xml(&xml).unwrap().project;
    let content = p.contents.first().expect("the clip's content");
    let LaneData::Notes(notes) = &content.lanes[0].data else { panic!("expected notes") };
    assert_eq!(notes.len(), 2, "the deactivated note is kept, not dropped");
    assert_eq!((notes[0].muted, notes[1].muted), (false, true));
    assert_eq!((notes[1].time, notes[1].duration, notes[1].key), (1.0, 1.0, 60));
}

/// A note's `VelocityDeviation` becomes its velocity range, whole steps within ±127; a note
/// without one, or with an unreadable one, has none (`docs/spec/als-format.md` › Notes).
#[test]
fn a_notes_velocity_deviation_becomes_its_velocity_range() {
    let events = [
        ("0", r#"VelocityDeviation="-40""#),
        ("1", r#"VelocityDeviation="20""#),
        ("2", r#"VelocityDeviation="-127""#),
        ("3", r#"VelocityDeviation="127""#),
        ("4", ""),
        ("5", r#"VelocityDeviation="0""#),
        ("6", r#"VelocityDeviation="12.6""#),
        ("7", r#"VelocityDeviation="-500""#),
        ("8", r#"VelocityDeviation="nan""#),
        ("9", r#"VelocityDeviation="wide""#),
    ]
    .iter()
    .map(|(time, range)| {
        format!(r#"<MidiNoteEvent Time="{time}" Duration="1" Velocity="100" {range} OffVelocity="64" NoteId="1"/>"#)
    })
    .collect::<String>();
    let clip = midi_clip("0", "0", "16", "false", "16", &key_track(60, &events));
    let xml = format!(
        r#"<Ableton><LiveSet><Tracks><MidiTrack Id="1"><Name><EffectiveName Value="Keys"/></Name>
           <DeviceChain><MainSequencer><ClipSlotList>
             <ClipSlot Id="0"><ClipSlot><Value>{clip}</Value></ClipSlot><HasStop Value="true"/></ClipSlot>
           </ClipSlotList></MainSequencer></DeviceChain></MidiTrack></Tracks></LiveSet></Ableton>"#
    );
    let p = read_xml(&xml).unwrap().project;
    let content = p.contents.first().expect("the clip's content");
    let LaneData::Notes(notes) = &content.lanes[0].data else { panic!("expected notes") };
    let ranges: Vec<i8> = notes.iter().map(|n| n.velocity_range).collect();
    assert_eq!(ranges, [-40, 20, -127, 127, 0, 0, 13, -127, 0, 0]);
    assert!(notes.iter().all(|n| (n.velocity - 100.0 / 127.0).abs() < 1e-6), "the velocity stays");
}

/// One MIDI track with `devices` and an arrangement clip holding D3 (key 62) for a beat, with
/// the scale elements a Live 12 clip stores (`docs/spec/als-format.md` › MIDI clips › Scale).
fn scaled_clip_set(in_key: &str, root: &str, name: &str, devices: &str) -> String {
    let scale = format!(
        r#"<IsInKey Value="{in_key}"/><ScaleInformation><Root Value="{root}"/><Name Value="{name}"/></ScaleInformation>"#
    );
    let note = r#"<MidiNoteEvent Time="0" Duration="1" Velocity="100" OffVelocity="64" NoteId="1"/>"#;
    let clip = midi_clip("0", "0", "2", "false", "2", &key_track(62, note))
        .replace("</MidiClip>", &format!("{scale}</MidiClip>"));
    format!(
        r#"<Ableton><LiveSet><Tracks><MidiTrack Id="1"><Name><EffectiveName Value="Keys"/></Name>
           <DeviceChain><DeviceChain><Devices>{devices}</Devices></DeviceChain>
             <MainSequencer><ClipTimeable><ArrangerAutomation><Events>{clip}</Events></ArrangerAutomation></ClipTimeable></MainSequencer>
           </DeviceChain></MidiTrack></Tracks></LiveSet></Ableton>"#
    )
}

/// A clip's Scale Mode, root and scale become the content's scale; a scale Suhina cannot hold,
/// or a stored number out of range, imports as no scale with a warning.
#[test]
fn reads_a_clips_scale() {
    use suhina_model::{Scale, ScaleMode};
    let scale_of = |in_key: &str, root: &str, name: &str| {
        let import = read_xml(&scaled_clip_set(in_key, root, name, "")).unwrap();
        let scale = import.project.contents.first().expect("the clip's content").scale;
        let warned = import.warnings.iter().any(|w| w.contains("without a scale"));
        (scale, warned)
    };
    assert_eq!(scale_of("true", "0", "0"), (Scale::new(0, ScaleMode::Major), false), "C Major");
    assert_eq!(scale_of("true", "2", "2"), (Scale::new(2, ScaleMode::Dorian), false), "D Dorian");
    assert_eq!(scale_of("true", "9", "11"), (Scale::new(9, ScaleMode::MinorPentatonic), false), "A minor pentatonic");
    assert_eq!(scale_of("false", "2", "2"), (None, false), "Scale Mode off");
    assert_eq!(scale_of("true", "2", "35"), (None, true), "Name past the end of the list");
    assert_eq!(scale_of("true", "2", "-1"), (None, true), "negative Name");
    assert_eq!(scale_of("true", "12", "0"), (None, true), "Root past B");
    assert_eq!(scale_of("true", "0", "7"), (None, true), "Whole Tone, which Suhina has no mode for");
}

/// An imported Pitch with Use Current Scale on moves the notes by degrees of the clip's imported
/// scale: two degrees up from D in D Dorian is F, three semitones, not the two it would be
/// without the scale.
#[test]
fn imported_pitch_follows_the_imported_clip_scale() {
    let manual = |name: &str, value: &str| format!(r#"<{name}><Manual Value="{value}"/></{name}>"#);
    let pitch = format!(
        r#"<MidiPitcher Id="0">{}{}{}<UserName Value=""/></MidiPitcher>"#,
        manual("On", "true"),
        manual("UseCurrentScale", "true"),
        manual("PitchScaleDegrees", "2")
    );
    let imported = read_xml(&scaled_clip_set("true", "2", "2", &pitch)).unwrap().project;
    let render = |p: &suhina_model::Project| {
        suhina_engine::render_offline(p, 48_000, 512, suhina_device_registry::factory()).unwrap()
    };
    let out = render(&imported);
    assert!(out.iter().any(|s| s.abs() > 0.05), "the note plays");

    // The same set with Pitch moving three semitones on its own, and no scale.
    let semitones = |by: f64| {
        let mut p = imported.clone();
        p.contents[0].scale = None;
        let channel = p.channels.iter_mut().find(|c| c.name == "Keys").unwrap();
        let params = &mut channel.devices[0].params;
        params.retain(|param| param.id != "followScale" && param.id != "pitch");
        params.push(suhina_model::DeviceParam::new("followScale", 0.0));
        params.push(suhina_model::DeviceParam::new("pitch", by));
        render(&p)
    };
    let max_diff = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(x, y)| (x - y).abs()).fold(0.0f32, f32::max);
    assert!(max_diff(&out, &semitones(3.0)) < 1e-6, "{}", max_diff(&out, &semitones(3.0)));
    assert!(max_diff(&out, &semitones(2.0)) > 0.05, "without the scale the degrees would count as semitones");
}

#[test]
fn reads_scenes_and_session_slots() {
    let p = read_xml(&live_set()).unwrap().project;
    assert_eq!(p.launcher.scenes.len(), 2);
    assert_eq!(p.launcher.scenes[0].name, "Intro");
    assert_eq!(p.launcher.scenes[0].tempo_bpm, Some(90.0));
    assert_eq!(p.launcher.scenes[1].tempo_bpm, None);

    // Columns only for MIDI and audio tracks, one slot per scene.
    assert_eq!(p.launcher.columns.len(), 2);
    let midi = &p.launcher.columns[0];
    assert_eq!(midi.slots.len(), 2);
    let clip = midi.slots[0].clip.as_ref().unwrap();
    assert_eq!(clip.loop_range.map(|r| (r.start, r.end)), Some((0.0, 8.0)));
    assert_eq!(clip.length, 8.0);
    assert!(midi.slots[0].has_stop);
    assert!(midi.slots[1].clip.is_none());
    assert!(!midi.slots[1].has_stop);
}

#[test]
fn unsupported_content_becomes_warnings() {
    let import = read_xml(&live_set()).unwrap();
    assert!(import.warnings.iter().any(|w| w.contains("has no file")), "{:?}", import.warnings);
    assert!(import.warnings.iter().any(|w| w.contains("AutoFilter")), "{:?}", import.warnings);
    assert!(import.project.launcher.columns[1].slots[0].clip.is_none());
}

#[test]
fn reads_gzip() {
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(live_set().as_bytes()).unwrap();
    let bytes = encoder.finish().unwrap();
    let import = read_gzip(bytes.as_slice()).unwrap();
    assert_eq!(import.project.transport.tempo_bpm, 128.0);
}

#[test]
fn rejects_files_that_are_not_live_sets() {
    assert!(matches!(read_gzip(&b"not gzip at all"[..]), Err(AlsError::Io(_))));
    assert!(matches!(read_xml("<not xml"), Err(AlsError::Xml(_))));
    assert!(matches!(read_xml("<Other/>"), Err(AlsError::NotALiveSet)));
    assert!(matches!(read_xml("<Ableton/>"), Err(AlsError::NotALiveSet)));
}

#[test]
fn hostile_values_do_not_panic() {
    let xml = live_set()
        .replace(r#"<Tempo><Manual Value="128"/>"#, r#"<Tempo><Manual Value="NaN"/>"#)
        .replace(r#"Velocity="63.5""#, r#"Velocity="1e400""#)
        .replace(r#"<MidiKey Value="64"/>"#, r#"<MidiKey Value="300"/>"#)
        .replace(r#"<TimeSignature><Manual Value="201"/>"#, r#"<TimeSignature><Manual Value="999"/>"#)
        .replace(r#"<CurrentEnd Value="12"/>"#, r#"<CurrentEnd Value="-5"/>"#);
    let import = read_xml(&xml).unwrap();
    assert_eq!(import.project.transport.tempo_bpm, 120.0);
    assert!(import.warnings.iter().any(|w| w.contains("tempo")));
    assert!(import.warnings.iter().any(|w| w.contains("time signature")));
    assert!(import.warnings.iter().any(|w| w.contains("no length")));

    let empty = read_xml(r#"<Ableton><LiveSet/></Ableton>"#).unwrap();
    assert!(empty.project.tracks.is_empty());
}

/// An audio track whose arrangement holds one clip for each `SampleVolume`, four beats apart.
fn audio_clips_set(volumes: &[&str]) -> String {
    let clips: String = volumes
        .iter()
        .enumerate()
        .map(|(i, volume)| {
            let (start, end) = (i * 4, i * 4 + 4);
            format!(
                r#"<AudioClip Id="{i}" Time="{start}">
                     <CurrentStart Value="{start}"/><CurrentEnd Value="{end}"/>
                     <Loop><LoopStart Value="0"/><LoopEnd Value="4"/><StartRelative Value="0"/>
                           <LoopOn Value="false"/><OutMarker Value="4"/></Loop>
                     <Name Value="Vox"/><IsWarped Value="true"/>
                     <SampleRef><FileRef><RelativePath Value="Samples/vox.wav"/></FileRef></SampleRef>
                     <SampleVolume Value="{volume}"/>
                   </AudioClip>"#
            )
        })
        .collect();
    format!(
        r#"<Ableton><LiveSet><Tracks><AudioTrack Id="1"><Name><EffectiveName Value="Vox"/></Name>
           <DeviceChain><MainSequencer><Sample><ArrangerAutomation><Events>{clips}</Events></ArrangerAutomation></Sample>
           </MainSequencer></DeviceChain></AudioTrack></Tracks></LiveSet></Ableton>"#
    )
}

/// Live writes its top clip gain, +24 dB, in single precision (15.8489332), a hair over the
/// model's +24 dB: it is read as +24 dB, as is anything over it, so the project saves into a file
/// that opens again; a gain under the top is read as it is.
#[test]
fn a_clip_gain_at_lives_top_is_read_as_the_highest_a_clip_takes() {
    let project = read_xml(&audio_clips_set(&["15.8489332", "0.5011872053", "100"])).unwrap().project;
    let gains: Vec<f64> = project.arrangement.lanes[0].clips.iter().map(|c| c.audio.gain).collect();
    assert_eq!(gains, vec![suhina_model::max_clip_gain(), 0.5011872053, suhina_model::max_clip_gain()]);
    assert!(project.arrangement.lanes[0].clips.iter().all(|c| c.audio.is_valid()));
}

#[test]
fn reads_plugins_and_placeholders() {
    use suhina_model::DeviceKind;
    let devices = r#"
        <PluginDevice Id="0"><On><Manual Value="true"/></On><UserName Value=""/>
          <PluginDesc><VstPluginInfo Id="0">
            <Path Value="C:/Plugins/Thing.dll"/><PlugName Value="Thing"/><UniqueId Value="-2"/>
            <Preset><VstPreset Id="0"><Type Value="1178747752"/><ProgramCount Value="1"/><ParameterCount Value="4"/>
              <ProgramNumber Value="0"/><PluginVersion Value="5"/><ByteOrder Value="2"/><Buffer>0A0b
              FF</Buffer></VstPreset></Preset>
          </VstPluginInfo></PluginDesc>
        </PluginDevice>
        <PluginDevice Id="3"><On><Manual Value="true"/></On><UserName Value=""/>
          <PluginDesc><VstPluginInfo Id="0"><PlugName Value="Odd"/><UniqueId Value="9"/>
            <Preset><VstPreset Id="0"><Type Value="12"/><ProgramCount Value="1"/><ParameterCount Value="0"/><Buffer>01</Buffer></VstPreset></Preset>
          </VstPluginInfo></PluginDesc>
        </PluginDevice>
        <PluginDevice Id="1"><On><Manual Value="false"/></On><UserName Value="My Synth"/>
          <PluginDesc><Vst3PluginInfo Id="0">
            <Preset><Vst3Preset Id="0"><ProcessorState>0102</ProcessorState><ControllerState>zz</ControllerState></Vst3Preset></Preset>
            <Name Value="Synth"/>
            <Uid><Fields.0 Value="1448301683"/><Fields.1 Value="-1"/><Fields.2 Value="0"/><Fields.3 Value="16"/></Uid>
          </Vst3PluginInfo></PluginDesc>
        </PluginDevice>
        <AutoFilter Id="2"><On><Manual Value="false"/></On><UserName Value=""/></AutoFilter>"#;
    let xml = format!(
        r#"<Ableton><LiveSet><Tracks><MidiTrack Id="1"><Name><EffectiveName Value="M"/></Name>
           <DeviceChain><DeviceChain><Devices>{devices}</Devices></DeviceChain></DeviceChain></MidiTrack></Tracks></LiveSet></Ableton>"#
    );
    let import = read_xml(&xml).unwrap();
    let channel = import.project.channels.iter().find(|c| c.name == "M").unwrap();
    let [vst2, odd, vst3, filter] = channel.devices.as_slice() else {
        panic!("expected four devices: {:?}", channel.devices)
    };

    assert_eq!(vst2.kind, DeviceKind::Vst2 { id: u32::MAX - 1, inputs: None });
    assert_eq!(vst2.name, "Thing");
    // The chunk becomes a standard VST2 bank: CcnK, size, FBCh, version 2, id, plug-in version,
    // programs, current program, 124 zero bytes, chunk size, chunk.
    let bank = vst2.state.as_deref().unwrap();
    assert_eq!(&bank[..4], b"CcnK");
    assert_eq!(&bank[8..12], b"FBCh");
    assert_eq!(&bank[16..24], [0xff, 0xff, 0xff, 0xfe, 0, 0, 0, 5]);
    assert_eq!(&bank[156..], [0, 0, 0, 3, 0x0a, 0x0b, 0xff]);
    // State of a kind that cannot be read is kept as it was.
    assert_eq!(odd.state, None);
    assert!(odd.extensions.0.iter().any(|e| e.key == "VstPresetBuffer" && e.data == [1]));
    assert!(import.warnings.iter().any(|w| w.contains("VST2 state not read")));
    assert!(vst2.extensions.0.iter().any(|e| e.key == "VstPath" && e.data == b"C:/Plugins/Thing.dll"));

    assert_eq!(vst3.kind, DeviceKind::Vst3 { id: "56535473FFFFFFFF0000000000000010".into() });
    assert_eq!(vst3.name, "My Synth");
    assert!(!vst3.enabled);
    assert_eq!(vst3.state.as_deref(), Some(&[1, 2][..]));
    assert!(import.warnings.iter().any(|w| w.contains("ControllerState is not valid hex")));

    assert_eq!(filter.kind, DeviceKind::Foreign { format: "als".into(), id: "AutoFilter".into() });
    assert!(!filter.enabled);
}

/// MIDI effects come before the instrument and keep that order: Pitch becomes Suhina's pitch, a
/// MIDI effect without a Suhina device a placeholder (`docs/spec/als-format.md` › MIDI effects).
#[test]
fn midi_effects_keep_their_place_before_the_instrument() {
    use suhina_model::DeviceKind;
    let manual = |name: &str, value: &str| format!(r#"<{name}><Manual Value="{value}"/></{name}>"#);
    let pitch: String = [
        ("On", "true"),
        ("Pitch", "-5.6"),
        ("PitchScaleDegrees", "2"),
        ("Lowest", "48"),
        ("Range", "24"),
        ("RangeMode", "1"),
        ("UseCurrentScale", "false"),
        ("StepWidth", "12"),
    ]
    .iter()
    .map(|(name, value)| manual(name, value))
    .collect();
    let chord = format!(r#"{}{}<UserName Value="Stack"/>"#, manual("On", "false"), manual("Shift1", "7"));
    let devices = format!(
        r#"<MidiChord Id="0">{chord}</MidiChord>
           <MidiPitcher Id="1">{pitch}<UserName Value=""/></MidiPitcher>
           <OriginalSimpler Id="2">{}<UserName Value=""/></OriginalSimpler>"#,
        manual("On", "true")
    );
    let xml = format!(
        r#"<Ableton><LiveSet><Tracks><MidiTrack Id="1"><Name><EffectiveName Value="M"/></Name>
           <DeviceChain><DeviceChain><Devices>{devices}</Devices></DeviceChain></DeviceChain></MidiTrack></Tracks></LiveSet></Ableton>"#
    );
    let import = read_xml(&xml).unwrap();
    let channel = import.project.channels.iter().find(|c| c.name == "M").unwrap();
    let [chord, pitch, simpler] = channel.devices.as_slice() else {
        panic!("expected three devices: {:?}", channel.devices)
    };

    assert_eq!(chord.kind, DeviceKind::Foreign { format: "als".into(), id: "MidiChord".into() });
    assert_eq!(chord.name, "Stack");
    assert!(!chord.enabled);
    assert!(chord.params.is_empty());

    assert_eq!(pitch.kind, DeviceKind::Builtin("pitch".into()));
    assert_eq!(pitch.name, "Pitch");
    assert!(pitch.enabled);
    let value = |id: &str| pitch.params.iter().find(|p| p.id == id).map(|p| p.value);
    // The stored number goes in as it is; the device drops the fraction, as Live does.
    assert_eq!(value("pitch"), Some(-5.6));
    assert_eq!(value("pitchDegrees"), Some(2.0));
    assert_eq!(value("followScale"), Some(0.0));
    assert_eq!(value("lowest"), Some(48.0));
    assert_eq!(value("range"), Some(24.0));
    assert_eq!(value("mode"), Some(1.0));

    // Simpler plays in Suhina's sampler (docs/spec/als-format.md › Simpler and Sampler).
    assert_eq!(simpler.kind, DeviceKind::Builtin("sampler".into()));
    assert_eq!(simpler.name, "Simpler");
    let placeholders: Vec<_> = import.warnings.iter().filter(|w| w.contains("placeholder")).collect();
    assert_eq!(placeholders.len(), 1, "{:?}", import.warnings);
    assert!(placeholders.iter().any(|w| w.contains("MidiChord")), "{placeholders:?}");
}

/// Locators become arrangement markers in beat order; one without a usable time is skipped with
/// a warning, and a set without locators has no markers (`docs/spec/als-format.md` › Locators).
#[test]
fn reads_locators_as_markers() {
    let set = |locators: &str| format!(r#"<Ableton><LiveSet><Tracks/>{locators}</LiveSet></Ableton>"#);
    let locator = |id: u32, time: &str, name: &str| {
        format!(
            r#"<Locator Id="{id}"><LomId Value="0"/><Time Value="{time}"/><Name Value="{name}"/>
               <Annotation Value=""/><IsSongStart Value="false"/></Locator>"#
        )
    };
    let locators =
        [locator(0, "32", "Chorus"), locator(1, "0", "Intro"), locator(2, "-4", "Early"), locator(3, "x", "")];
    let import = read_xml(&set(&format!("<Locators><Locators>{}</Locators></Locators>", locators.concat()))).unwrap();
    let markers: Vec<(f64, &str)> =
        import.project.arrangement.markers.iter().map(|m| (m.beat, m.name.as_str())).collect();
    assert_eq!(markers, [(0.0, "Intro"), (32.0, "Chorus")]);
    assert_eq!(import.warnings.iter().filter(|w| w.contains("locator")).count(), 2, "{:?}", import.warnings);

    assert!(read_xml(&set("")).unwrap().project.arrangement.markers.is_empty());
    assert!(read_xml(&set("<Locators><Locators/></Locators>")).unwrap().project.arrangement.markers.is_empty());
}

/// The transport's loop region and its on/off are read; a region without a length, or one that
/// does not end after it starts, is skipped with a warning (`docs/spec/als-format.md` ›
/// Arrangement loop).
#[test]
fn reads_the_arrangement_loop() {
    let set = |transport: &str| format!(r#"<Ableton><LiveSet><Tracks/>{transport}</LiveSet></Ableton>"#);
    let transport = |on: &str, start: &str, length: &str| {
        format!(
            r#"<Transport><PhaseNudgeTempo Value="10"/><LoopOn Value="{on}"/><LoopStart Value="{start}"/>
               <LoopLength Value="{length}"/><LoopIsSongStart Value="false"/><CurrentTime Value="0"/></Transport>"#
        )
    };
    let read = |xml: &str| read_xml(&set(xml)).unwrap();

    let on = read(&transport("true", "8", "16")).project.transport;
    assert_eq!((on.loop_range, on.loop_enabled), (Some(LoopRange { start: 8.0, end: 24.0 }), true));
    let off = read(&transport("false", "0", "4")).project.transport;
    assert_eq!((off.loop_range, off.loop_enabled), (Some(LoopRange { start: 0.0, end: 4.0 }), false));

    for bad in [transport("true", "8", "0"), transport("true", "-4", "8"), transport("true", "x", "8")] {
        let import = read(&bad);
        assert_eq!(import.project.transport.loop_range, None, "{bad}");
        assert!(!import.project.transport.loop_enabled);
        assert_eq!(import.warnings.iter().filter(|w| w.contains("loop")).count(), 1, "{:?}", import.warnings);
    }
    let none = read("").project.transport;
    assert_eq!((none.loop_range, none.loop_enabled), (None, false));
}

/// A Live Set of the tracks `(kind, id, name, group id)`, each routed into its group when it has
/// one ("-1" is none).
fn grouped_set(tracks: &[(&str, &str, &str, &str)]) -> String {
    let tracks: String = tracks
        .iter()
        .map(|(kind, id, name, group)| {
            let target = if *group == "-1" { "AudioOut/Main" } else { "AudioOut/GroupTrack" };
            format!(
                r#"<{kind} Id="{id}"><Name><EffectiveName Value="{name}"/></Name><TrackGroupId Value="{group}"/>
                   <DeviceChain><AudioOutputRouting><Target Value="{target}"/></AudioOutputRouting>{mixer}</DeviceChain>
                   </{kind}>"#,
                mixer = mixer("1", "0", "true", &[]),
            )
        })
        .collect();
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<Ableton MajorVersion="5" MinorVersion="12.0_12402" Creator="Ableton Live 12.4.6">
  <LiveSet><Tracks>{tracks}</Tracks>
    <MainTrack><DeviceChain><Mixer><Tempo><Manual Value="120"/></Tempo></Mixer></DeviceChain></MainTrack>
  </LiveSet>
</Ableton>"#
    )
}

/// The live set with tempo and time-signature envelopes on its main track holding `tempo` and
/// `signature` events after their default events (`docs/spec/als-format.md` › Tempo and
/// time-signature changes).
fn with_envelopes(tempo: &str, signature: &str) -> String {
    live_set().replace(
        r#"<Tempo><Manual Value="128"/></Tempo><TimeSignature><Manual Value="201"/></TimeSignature>
      </Mixer></DeviceChain>"#,
        &format!(
            r#"<Tempo><Manual Value="128"/><AutomationTarget Id="8"/></Tempo>
        <TimeSignature><Manual Value="201"/><AutomationTarget Id="9"/></TimeSignature>
      </Mixer></DeviceChain>
      <AutomationEnvelopes><Envelopes>
        <AutomationEnvelope Id="0"><EnvelopeTarget><PointeeId Value="8"/></EnvelopeTarget><Automation><Events>
          <FloatEvent Id="1" Time="-63072000" Value="128"/>{tempo}
        </Events></Automation></AutomationEnvelope>
        <AutomationEnvelope Id="1"><EnvelopeTarget><PointeeId Value="9"/></EnvelopeTarget><Automation><Events>
          <EnumEvent Id="2" Time="-63072000" Value="201"/>{signature}
        </Events></Automation></AutomationEnvelope>
      </Envelopes></AutomationEnvelopes>"#
        ),
    )
}

#[test]
fn reads_groups_inside_groups() {
    let set = grouped_set(&[
        ("GroupTrack", "20", "Band", "-1"),
        ("GroupTrack", "21", "Drums", "20"),
        ("MidiTrack", "22", "Kick", "21"),
        ("AudioTrack", "23", "Vocal", "20"),
        ("MidiTrack", "24", "Pad", "-1"),
    ]);
    let import = read_xml(&set).unwrap();
    let p = &import.project;
    let id = |name: &str| p.tracks.iter().find(|t| t.name == name).unwrap().id;
    let output = |name: &str| {
        let channel = p.tracks.iter().find(|t| t.name == name).unwrap().channel.unwrap();
        let out = p.channel(channel).unwrap().output?;
        p.tracks.iter().find(|t| t.channel == Some(out)).map(|t| t.name.clone())
    };
    assert_eq!(p.ancestors(id("Kick")), [id("Drums"), id("Band")]);
    assert_eq!(p.group_depth(id("Vocal")), Some(1));
    assert_eq!(p.group_depth(id("Pad")), Some(0));
    assert_eq!(output("Kick").as_deref(), Some("Drums"));
    assert_eq!(output("Drums").as_deref(), Some("Band"));
    assert_eq!(output("Band"), None);
    let roles: Vec<ChannelRole> =
        ["Band", "Drums"].iter().map(|n| p.channels.iter().find(|c| c.name == *n).unwrap().role).collect();
    assert_eq!(roles, [ChannelRole::Submix, ChannelRole::Submix]);
    assert!(import.warnings.is_empty(), "{:?}", import.warnings);
}

#[test]
fn groups_that_contain_each_other_or_nest_too_deep_still_open() {
    // Two groups inside each other: one of them is taken out, with a warning.
    let set = grouped_set(&[
        ("GroupTrack", "20", "A", "21"),
        ("GroupTrack", "21", "B", "20"),
        ("MidiTrack", "22", "Kick", "21"),
    ]);
    let import = read_xml(&set).unwrap();
    assert_eq!(import.project.validate(), Ok(()));
    assert!(import.warnings.iter().any(|w| w.contains("contain each other")), "{:?}", import.warnings);
    let a = import.project.tracks.iter().find(|t| t.name == "A").unwrap();
    assert_eq!(a.parent, None);
    assert_eq!(import.project.channels.iter().find(|c| c.name == "A").unwrap().output, None);

    // Groups deeper than Suhina nests them: the deepest is taken out.
    let ids: Vec<String> = (0..=suhina_model::MAX_GROUP_DEPTH + 1).map(|i| (100 + i).to_string()).collect();
    let names: Vec<String> = (0..ids.len()).map(|i| format!("G{i}")).collect();
    let tracks: Vec<(&str, &str, &str, &str)> = ids
        .iter()
        .enumerate()
        .map(|(i, id)| ("GroupTrack", id.as_str(), names[i].as_str(), if i == 0 { "-1" } else { ids[i - 1].as_str() }))
        .collect();
    let import = read_xml(&grouped_set(&tracks)).unwrap();
    assert_eq!(import.project.validate(), Ok(()));
    assert!(import.warnings.iter().any(|w| w.contains("nest more than")), "{:?}", import.warnings);
    let last = import.project.tracks.last().unwrap();
    assert_eq!(last.parent, None);
    assert_eq!(
        import.project.group_depth(import.project.tracks[ids.len() - 2].id),
        Some(suhina_model::MAX_GROUP_DEPTH)
    );
}

#[test]
fn leaves_out_time_signatures_past_a_sixteenth() {
    // 3/16 from bar 2 (code 99 × 4 + 2), then 4/32 at beat 4.75, the next bar line (code 99 × 5 + 3),
    // which Suhina does not keep: the denominators stop at 16.
    let xml = with_envelopes(
        r#"<FloatEvent Id="3" Time="0" Value="120"/>"#,
        r#"<EnumEvent Id="7" Time="4" Value="398"/><EnumEvent Id="8" Time="4.75" Value="498"/>"#,
    );
    let import = read_xml(&xml).unwrap();
    let ts = |numerator, denominator| TimeSignature { numerator, denominator };
    assert_eq!(
        import.project.transport.time_signature_changes,
        [TimeSignatureChange { bar: 1, time_signature: ts(3, 16) }]
    );
    assert!(
        import.warnings.iter().any(|w| w.contains("code 498") && w.contains("not understood")),
        "{:?}",
        import.warnings
    );
}

#[test]
fn reads_tempo_and_time_signature_changes() {
    // 120 at bar 1, a glide to 140 at bar 3, a jump to 90 at bar 5; 3/4 from bar 2, 7/8 from
    // beat 10 (bar 4 in 3/4).
    let xml = with_envelopes(
        r#"<FloatEvent Id="3" Time="0" Value="120"/><FloatEvent Id="4" Time="8" Value="140"/>
           <FloatEvent Id="5" Time="16" Value="140"/><FloatEvent Id="6" Time="16" Value="90"/>"#,
        r#"<EnumEvent Id="7" Time="4" Value="200"/><EnumEvent Id="8" Time="10" Value="303"/>"#,
    );
    let import = read_xml(&xml).unwrap();
    let t = &import.project.transport;
    assert_eq!(t.tempo_bpm, 120.0);
    // Compared without the ids the project gave them.
    assert_eq!(
        t.tempo_changes.iter().map(|p| TempoPoint { ..*p }).collect::<Vec<_>>(),
        [
            TempoPoint { beat: 8.0, bpm: 140.0, ramp: true },
            TempoPoint { beat: 16.0, bpm: 140.0, ramp: true },
            TempoPoint { beat: 16.0, bpm: 90.0, ramp: false },
        ]
    );
    let ts = |numerator, denominator| TimeSignature { numerator, denominator };
    assert_eq!(
        t.time_signature_changes,
        [
            TimeSignatureChange { bar: 1, time_signature: ts(3, 4) },
            TimeSignatureChange { bar: 3, time_signature: ts(7, 8) },
        ]
    );
    assert!(
        !import.warnings.iter().any(|w| w.contains("tempo") || w.contains("time signature")),
        "{:?}",
        import.warnings
    );
}

#[test]
fn malformed_tempo_and_time_signature_events_are_left_out() {
    let xml = with_envelopes(
        r#"<FloatEvent Id="3" Time="4" Value="NaN"/><FloatEvent Id="4" Time="8" Value="5000"/>
           <FloatEvent Id="5" Time="1e300" Value="100"/><FloatEvent Id="6" Time="x" Value="100"/>
           <FloatEvent Id="7" Time="12" Value="100"/>"#,
        r#"<EnumEvent Id="8" Time="6" Value="200"/><EnumEvent Id="9" Time="8" Value="99999"/>
           <EnumEvent Id="10" Time="16" Value="200"/>"#,
    );
    let import = read_xml(&xml).unwrap();
    let t = &import.project.transport;
    // The one good tempo point is a step: nothing before it is a breakpoint to glide from.
    assert_eq!(
        t.tempo_changes.iter().map(|p| TempoPoint { ..*p }).collect::<Vec<_>>(),
        [TempoPoint { beat: 12.0, bpm: 100.0, ramp: false }]
    );
    assert_eq!(t.time_signature_changes.len(), 1);
    assert_eq!(t.time_signature_changes[0].bar, 4);
    assert!(import.warnings.iter().any(|w| w.contains("not on a bar line")), "{:?}", import.warnings);
    assert!(import.warnings.iter().any(|w| w.contains("out of range")), "{:?}", import.warnings);
}

/// A set with one audio track whose chain is `devices` (Live's XML).
fn audio_track_set(devices: &str) -> String {
    format!(
        r#"<Ableton><LiveSet><Tracks><AudioTrack Id="1"><Name><EffectiveName Value="Vox"/></Name>
           <DeviceChain><DeviceChain><Devices>{devices}</Devices></DeviceChain></DeviceChain></AudioTrack></Tracks></LiveSet></Ableton>"#
    )
}

/// A rack chain (`AudioEffectBranch` or `InstrumentBranch`) as Live stores it.
fn rack_chain(tag: &str, name: &str, volume: &str, pan: &str, speaker: &str, solo: &str, devices: &str) -> String {
    let inner = if tag == "InstrumentBranch" { "MidiToAudioDeviceChain" } else { "AudioToAudioDeviceChain" };
    format!(
        r#"<{tag} Id="0"><Name><EffectiveName Value="{name}"/><UserName Value=""/></Name>
           <DeviceChain><{inner} Id="0"><Devices>{devices}</Devices></{inner}></DeviceChain>
           <MixerDevice><Speaker><Manual Value="{speaker}"/></Speaker><Volume><Manual Value="{volume}"/></Volume>
           <Panorama><Manual Value="{pan}"/></Panorama></MixerDevice><IsSoloed Value="{solo}"/></{tag}>"#
    )
}

fn effect_rack(chains: &str, extra: &str) -> String {
    format!(
        r#"<AudioEffectGroupDevice Id="0"><On><Manual Value="true"/></On><UserName Value=""/>
           <Branches>{chains}</Branches>{extra}</AudioEffectGroupDevice>"#
    )
}

/// A Glue Compressor in a track's chain or a rack becomes the built-in Bus Compressor, not a
/// placeholder.
#[test]
fn a_glue_compressor_becomes_the_bus_compressor_in_a_chain_or_a_rack() {
    use suhina_model::DeviceKind;
    let glue = r#"<GlueCompressor Id="0"><On><Manual Value="true"/></On></GlueCompressor>"#;
    let direct = read_xml(&audio_track_set(glue)).unwrap();
    let channel = direct.project.channels.iter().find(|c| c.name == "Vox").unwrap();
    assert_eq!(channel.devices[0].kind, DeviceKind::Builtin("bus-compressor".into()));
    assert_eq!(channel.devices[0].name, "Bus Compressor");
    assert!(!direct.warnings.iter().any(|w| w.contains("placeholder")), "{:?}", direct.warnings);

    let chain = rack_chain("AudioEffectBranch", "Glue", "1", "0", "true", "false", glue);
    let racked = read_xml(&audio_track_set(&effect_rack(&chain, ""))).unwrap();
    let channel = racked.project.channels.iter().find(|c| c.name == "Vox").unwrap();
    let group = channel.devices[0].as_group().unwrap_or_else(|| panic!("a group: {:?}", channel.devices[0].kind));
    assert_eq!(group.branches[0].devices[0].kind, DeviceKind::Builtin("bus-compressor".into()));
    assert_eq!(group.branches[0].devices[0].name, "Bus Compressor");
    assert!(!racked.warnings.iter().any(|w| w.contains("placeholder")), "{:?}", racked.warnings);
}

/// The UK Garage set's vocal rack: one chain of five plug-ins in a row.
#[test]
fn an_effect_rack_of_plug_ins_becomes_a_group_that_keeps_them() {
    use suhina_model::DeviceKind;
    let plugin = |name: &str| {
        format!(
            r#"<PluginDevice Id="0"><On><Manual Value="true"/></On><UserName Value=""/><PluginDesc><Vst3PluginInfo Id="0">
               <Name Value="{name}"/><Uid><Fields.0 Value="1"/><Fields.1 Value="2"/><Fields.2 Value="3"/><Fields.3 Value="4"/></Uid>
               </Vst3PluginInfo></PluginDesc></PluginDevice>"#
        )
    };
    let plugins: String =
        ["Saturn 2", "OTT", "Auto-Tune Pro", "ValhallaVintageVerb", "ShaperBox 3"].map(plugin).concat();
    let chain = rack_chain("AudioEffectBranch", "Saturn 2 | OTT", "1", "0", "true", "false", &plugins);
    let import = read_xml(&audio_track_set(&effect_rack(&chain, ""))).unwrap();
    let channel = import.project.channels.iter().find(|c| c.name == "Vox").unwrap();
    let [rack] = channel.devices.as_slice() else { panic!("one device: {:?}", channel.devices) };
    assert_eq!(rack.name, "Audio Effect Rack");
    let group = rack.as_group().unwrap_or_else(|| panic!("a group: {:?}", rack.kind));
    let [branch] = group.branches.as_slice() else { panic!("one branch") };
    assert_eq!(branch.name, "Saturn 2 | OTT");
    assert_eq!((branch.volume, branch.pan, branch.mute, branch.solo), (1.0, 0.0, false, false));
    assert_eq!(branch.devices.len(), 5);
    assert!(branch.devices.iter().all(|d| matches!(d.kind, DeviceKind::Vst3 { .. })), "{:?}", branch.devices);
    assert!(!import.warnings.iter().any(|w| w.contains("placeholder")), "{:?}", import.warnings);
}

#[test]
fn rack_chains_keep_their_volume_pan_mute_and_solo() {
    let chains = [
        rack_chain("AudioEffectBranch", "Dry", "0.5011872053", "-0.390625", "true", "true", ""),
        rack_chain("AudioEffectBranch", "Wet", "0.2511886358", "2", "false", "false", ""),
    ]
    .concat();
    let macros = r#"<MacroControls.0><Manual Value="63.5"/></MacroControls.0><MacroDisplayNames.0 Value="PUNCH"/>
                    <MacroControls.9><Manual Value="70"/></MacroControls.9>"#;
    let import = read_xml(&audio_track_set(&effect_rack(&chains, macros))).unwrap();
    let rack = &import.project.channels.iter().find(|c| c.name == "Vox").unwrap().devices[0];
    let group = rack.as_group().unwrap();
    let [dry, wet] = group.branches.as_slice() else { panic!("two branches") };
    assert_eq!((dry.volume, dry.pan, dry.mute, dry.solo), (0.5011872053, -0.390625, false, true));
    assert_eq!((wet.volume, wet.pan, wet.mute, wet.solo), (0.2511886358, 1.0, true, false), "pan clamped to 1");
    assert_eq!(group.macros[0].name, "PUNCH");
    let macro_1 = rack.params.iter().find(|p| p.id == "macro.1").map(|p| p.value);
    assert_eq!(macro_1, Some(0.5));
    assert!(import.warnings.iter().any(|w| w.contains("past the eighth")), "{:?}", import.warnings);
}

#[test]
fn racks_nested_past_the_limit_stay_placeholders() {
    use suhina_model::DeviceKind;
    // Five racks, each in the one before: the fifth is one too deep.
    let mut rack = String::new();
    for _ in 0..5 {
        rack = effect_rack(&rack_chain("AudioEffectBranch", "", "1", "0", "true", "false", &rack), "");
    }
    let import = read_xml(&audio_track_set(&rack)).unwrap();
    let mut device = &import.project.channels.iter().find(|c| c.name == "Vox").unwrap().devices[0];
    for _ in 0..3 {
        device = &device.as_group().unwrap().branches[0].devices[0];
    }
    let innermost = &device.as_group().unwrap().branches[0].devices[0];
    assert_eq!(innermost.kind, DeviceKind::Foreign { format: "als".into(), id: "AudioEffectGroupDevice".into() });
    assert!(import.warnings.iter().any(|w| w.contains("nested deeper")), "{:?}", import.warnings);
}

#[test]
fn an_instrument_rack_with_zones_plays_every_chain_and_says_so() {
    let zones = r#"<ZoneSettings><KeyRange><Min Value="0"/><Max Value="59"/></KeyRange>
                   <VelocityRange><Min Value="1"/><Max Value="127"/></VelocityRange></ZoneSettings>"#;
    let chain = rack_chain("InstrumentBranch", "Low", "1", "0", "true", "false", r#"<OriginalSimpler Id="0"/>"#)
        .replace("<IsSoloed", &format!("{zones}<IsSoloed"));
    let rack = format!(
        r#"<InstrumentGroupDevice Id="0"><On><Manual Value="false"/></On><UserName Value="Keys"/>
           <Branches>{chain}</Branches></InstrumentGroupDevice>"#
    );
    let xml = audio_track_set(&rack).replace("AudioTrack", "MidiTrack");
    let import = read_xml(&xml).unwrap();
    let rack = &import.project.channels.iter().find(|c| c.name == "Vox").unwrap().devices[0];
    assert_eq!(rack.name, "Keys");
    assert!(!rack.enabled);
    let branch = &rack.as_group().unwrap().branches[0];
    assert_eq!(branch.devices[0].kind, suhina_model::DeviceKind::Builtin("sampler".into()));
    assert!(import.warnings.iter().any(|w| w.contains("zones")), "{:?}", import.warnings);
}

#[test]
fn a_rack_without_chains_or_values_is_an_empty_group() {
    let import = read_xml(&audio_track_set("<AudioEffectGroupDevice Id=\"0\"/>")).unwrap();
    let rack = &import.project.channels.iter().find(|c| c.name == "Vox").unwrap().devices[0];
    let group = rack.as_group().unwrap();
    assert_eq!(group.branches.len(), 1);
    assert!(group.branches[0].devices.is_empty());
    let chains = rack_chain("AudioEffectBranch", "Broken", "-3", "nan", "maybe", "no", "");
    let import = read_xml(&audio_track_set(&effect_rack(&chains, ""))).unwrap();
    let branch =
        &import.project.channels.iter().find(|c| c.name == "Vox").unwrap().devices[0].as_group().unwrap().branches[0];
    assert_eq!((branch.volume, branch.pan, branch.mute, branch.solo), (1.0, 0.0, false, false));
}

/// One MIDI track whose session clip holds `key_tracks` and, beside them, `lists` in the clip's
/// per-note event store (`docs/spec/als-format.md` › Notes › Per-note expression).
fn per_note_set(key_tracks: &str, lists: &str) -> String {
    let clip = midi_clip("0", "0", "4", "false", "4", key_tracks).replace(
        "</KeyTracks>",
        &format!("</KeyTracks><PerNoteEventStore><EventLists>{lists}</EventLists></PerNoteEventStore>"),
    );
    format!(
        r#"<Ableton><LiveSet><Tracks><MidiTrack Id="1"><Name><EffectiveName Value="Keys"/></Name>
           <DeviceChain><MainSequencer><ClipSlotList>
             <ClipSlot Id="0"><ClipSlot><Value>{clip}</Value></ClipSlot><HasStop Value="true"/></ClipSlot>
           </ClipSlotList></MainSequencer></DeviceChain></MidiTrack></Tracks></LiveSet></Ableton>"#
    )
}

fn per_note_list(id: u32, note: &str, cc: &str, events: &[(&str, &str)]) -> String {
    let events: String = events
        .iter()
        .map(|(offset, value)| format!(r#"<PerNoteEvent TimeOffset="{offset}" Value="{value}"/>"#))
        .collect();
    format!(r#"<PerNoteEventList Id="{id}" NoteId="{note}" CC="{cc}"><Events>{events}</Events></PerNoteEventList>"#)
}

/// C3 (NoteId 1) for two beats from 0 and E3 (NoteId 2) for one beat from 2.
fn two_notes() -> String {
    key_track(60, r#"<MidiNoteEvent Time="0" Duration="2" Velocity="100" OffVelocity="64" NoteId="1"/>"#)
        + &key_track(64, r#"<MidiNoteEvent Time="2" Duration="1" Velocity="100" OffVelocity="64" NoteId="2"/>"#)
}

#[allow(clippy::panic, clippy::unwrap_used, clippy::expect_used)] // a test helper outside #[test] functions
fn imported_notes(xml: &str) -> (Vec<suhina_model::Note>, Vec<String>) {
    let import = read_xml(xml).unwrap();
    let content = import.project.contents.first().expect("the clip's content");
    let LaneData::Notes(notes) = &content.lanes[0].data else { panic!("expected notes") };
    (notes.to_vec(), import.warnings)
}

fn points(curve: &[suhina_model::ExpressionPoint]) -> Vec<(f64, f64)> {
    curve.iter().map(|p| (p.offset, p.value)).collect()
}

/// Per-note pitch (CC -2, 8191.5 for 48 semitones), pressure (CC -1) and slide (CC 74, both
/// 0 … 127) become the notes' curves, with offsets from each note's start.
#[test]
fn reads_per_note_pitch_pressure_and_slide() {
    let lists = per_note_list(10, "1", "-2", &[("0", "0"), ("1", "0"), ("1.5", "682.625")])
        + &per_note_list(11, "2", "-1", &[("0", "127"), ("0.5", "63.5")])
        + &per_note_list(12, "2", "74", &[("0", "63.5"), ("0.25", "127")])
        + &per_note_list(13, "2", "-2", &[]);
    let (notes, warnings) = imported_notes(&per_note_set(&two_notes(), &lists));
    assert_eq!(notes.len(), 2);

    let bent = notes[0].expression().expect("C3 is bent");
    assert_eq!(notes[0].key, 60);
    assert_eq!(points(&bent.pitch), [(0.0, 0.0), (1.0, 0.0), (1.5, 4.0)], "bent up to E3, 4 semitones");
    assert!(bent.pressure.is_empty() && bent.timbre.is_empty());

    let pressed = notes[1].expression().expect("E3 has pressure and slide");
    assert!(pressed.pitch.is_empty());
    assert_eq!(points(&pressed.pressure), [(0.0, 1.0), (0.5, 0.5)]);
    assert_eq!(points(&pressed.timbre), [(0.0, 0.5), (0.25, 1.0)]);
    // An empty list adds nothing and is no warning.
    assert!(warnings.iter().all(|w| !w.contains("per-note")), "{warnings:?}");
}

/// Negative pitch bends down; out-of-range values clamp into the kind's range; offsets clamp
/// into the note and are sorted, the last of points at one offset kept.
#[test]
fn per_note_points_are_clamped_sorted_and_deduplicated() {
    let lists = per_note_list(
        10,
        "1",
        "-2",
        &[("1", "-341.3125"), ("0", "0"), ("1", "-170.65625"), ("-3", "170.65625"), ("9", "1e9")],
    ) + &per_note_list(11, "2", "-1", &[("0", "300"), ("0.5", "-5")]);
    let (notes, _) = imported_notes(&per_note_set(&two_notes(), &lists));
    let pitch = &notes[0].expression().unwrap().pitch;
    // -3 clamps to 0 after (0, 0) in the file, so it wins; 9 clamps to the note's end (2).
    assert_eq!(points(pitch), [(0.0, 1.0), (1.0, -1.0), (2.0, 256.0)]);
    assert_eq!(points(&notes[1].expression().unwrap().pressure), [(0.0, 1.0), (0.5, 0.0)]);
}

/// Lists for no note, of an unknown kind, or repeating a curve, and points that are not
/// numbers, are left out with warnings; the rest still import.
#[test]
fn malformed_per_note_lists_are_left_out() {
    let lists = per_note_list(10, "99", "-2", &[("0", "170.65625")])
        + &per_note_list(11, "x", "-2", &[("0", "170.65625")])
        + &per_note_list(12, "1", "7", &[("0", "64")])
        + &per_note_list(13, "1", "-2", &[("0", "NaN"), ("inf", "1"), ("0.5", "170.65625"), ("1", "oops")])
        + &per_note_list(14, "1", "-2", &[("0", "1194.59375")])
        + &per_note_list(15, "2", "-1", &[("0", "inf")]);
    let (notes, warnings) = imported_notes(&per_note_set(&two_notes(), &lists));
    assert_eq!(points(&notes[0].expression().unwrap().pitch), [(0.5, 1.0)], "the first list for the note wins");
    assert_eq!(notes[1].expression, None, "a list of only bad points leaves no curve");
    let warned = |text: &str| warnings.iter().any(|w| w.contains(text));
    assert!(warned("2 per-note expression lists name no note"), "{warnings:?}");
    assert!(warned("1 per-note expression lists move something Suhina does not read"), "{warnings:?}");
    assert!(warned("1 per-note expression lists repeat"), "{warnings:?}");
    assert!(warned("4 per-note expression points are not numbers"), "{warnings:?}");
}

/// A curve keeps its first MAX_CURVE_POINTS points; a clip keeps at most
/// MAX_CONTENT_EXPRESSION_POINTS points over all its curves, the later lists left out.
#[test]
fn per_note_curves_are_cut_at_the_limits() {
    use suhina_model::{MAX_CONTENT_EXPRESSION_POINTS, MAX_CURVE_POINTS};
    let offsets: Vec<String> = (0..=MAX_CURVE_POINTS).map(|i| format!("{}", i as f64 / 8192.0)).collect();
    let events: Vec<(&str, &str)> = offsets.iter().map(|o| (o.as_str(), "170.65625")).collect();
    let (notes, warnings) = imported_notes(&per_note_set(&two_notes(), &per_note_list(10, "1", "-2", &events)));
    let pitch = &notes[0].expression().unwrap().pitch;
    assert_eq!(pitch.len(), MAX_CURVE_POINTS);
    assert_eq!(pitch.last().unwrap().offset, (MAX_CURVE_POINTS - 1) as f64 / 8192.0, "the first points stay");
    assert!(warnings.iter().any(|w| w.contains("1 per-note curves reach the point limit")), "{warnings:?}");

    // Enough full curves to pass the clip's budget: one note each, three curves per note.
    let full = &events[..MAX_CURVE_POINTS];
    let curves = MAX_CONTENT_EXPRESSION_POINTS / MAX_CURVE_POINTS + 2;
    let note_count = curves.div_ceil(3);
    let key_tracks: String = (0..note_count)
        .map(|i| {
            key_track(
                (i % 128) as u8,
                &format!(r#"<MidiNoteEvent Time="{i}" Duration="1" Velocity="100" OffVelocity="64" NoteId="{i}"/>"#),
            )
        })
        .collect();
    let lists: String =
        (0..curves).map(|c| per_note_list(c as u32, &(c / 3).to_string(), ["-2", "-1", "74"][c % 3], full)).collect();
    let (notes, warnings) = imported_notes(&per_note_set(&key_tracks, &lists));
    let total: usize = notes.iter().filter_map(|n| n.expression()).map(|e| e.point_count()).sum();
    assert_eq!(total, MAX_CONTENT_EXPRESSION_POINTS);
    assert!(warnings.iter().any(|w| w.contains("2 per-note curves are past the")), "{warnings:?}");
}
