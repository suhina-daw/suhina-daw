---
description: The DAWproject (.dawproject) container and project.xml as read and written by crates/dawproject, and how embedded media is handled
read_when: reading or writing .dawproject, DAWproject container, project.xml, metadata.xml, scenes, clip slots, warps, plug-in state files, embedded audio, time units
type: spec
status: draft
last_verified: 2026-12-08
covers:
  - crates/dawproject/src/lib.rs
  - crates/dawproject/src/read.rs
  - crates/dawproject/src/write.rs
  - crates/dawproject/src/state.rs
---

# DAWproject (`.dawproject`) format

What the DAWproject 1.0 container and `project.xml` hold, from the format's public documents:
the `Project.xsd` and `MetaData.xsd` schemas and the XML reference in
[bitwig/dawproject](https://github.com/bitwig/dawproject) (MIT). This spec covers what
`crates/dawproject` reads and writes; the mapping onto the model is in
[`dawproject-model-mapping.md`](dawproject-model-mapping.md).

DAWproject is a vendor-neutral interchange format for DAW projects. It is version 1.0 and
stable.

## Container

A `.dawproject` file is a ZIP container holding:

- `project.xml` — the song: transport, structure, arrangement and scenes.
- `metadata.xml` — title, artist and other text metadata (both optional).
- The media and state files the XML references: audio, video and plug-in state.

There is no fixed folder layout: the exporting application chooses where media and state files
go, and the XML names them. A file reference is:

```xml
<File path="audio/Drums.wav"/>
<File path="../Samples/Kick.wav" external="true"/>
<File path="/Users/me/Samples/Kick.wav" external="true"/>
```

- Without `external`, or with `external="false"`, the path is inside the container.
  Plug-in state must be stored this way.
- With `external="true"`, the path is relative to the `.dawproject` file, or absolute.

All text is UTF-8 XML. Numeric attributes are decimal strings; real values may be `inf` and
`-inf` where the schema says so (a parameter's range).

## Root

```xml
<Project version="1.0">
  <Application name="Suhina" version="0.0.1"/>
  <Transport>…</Transport>
  <Structure>…</Structure>
  <Arrangement>…</Arrangement>
  <Scenes>…</Scenes>
</Project>
```

`Application` is required; `Transport`, `Structure`, `Arrangement` and `Scenes` are optional.
`metadata.xml` has a `<MetaData>` root with the optional text elements `Title`, `Artist`,
`Album`, `OriginalArtist`, `Composer`, `Songwriter`, `Producer`, `Arranger`, `Year`, `Genre`,
`Copyright`, `Website` and `Comment`, in that order.

## Time units

Every timeline may carry `timeUnit="beats"` or `timeUnit="seconds"`; nested timelines inherit
it, and `beats` is the default. `Clip` is the exception that makes the format useful for audio:

- `time` and `duration` on a `Clip` are in the parent timeline's unit.
- `contentTimeUnit` says what `playStart`, `playStop`, `loopStart`, `loopEnd` and the content's
  own timeline use.
- `fadeTimeUnit` says what `fadeInTime` and `fadeOutTime` use.

Suhina stores positions in beats, so the reader converts a timeline in seconds with the tempo
map at that point of the song (the start tempo, its changes and the arrangement's tempo
automation), and the writer always writes beats.

## Transport

```xml
<Transport>
  <Tempo max="666" min="20" unit="bpm" value="149" id="id0" name="Tempo"/>
  <TimeSignature denominator="4" numerator="4" id="id1"/>
</Transport>
```

`Tempo` is a real parameter in bpm; `TimeSignature` is a time-signature parameter. Changes
over the song are automation in the arrangement (see below), not more elements here.

## Structure: tracks and channels

`Structure` holds `Track` and `Channel` elements. A `Track` is a node in the tree; a `Channel`
is its mixer strip. The two are separate, which is the format's central idea:

```xml
<Track name="Bass" contentType="notes" id="id2" color="#a2eabf">
  <Channel role="regular" destination="id15" audioChannels="2" solo="false" id="id3">
    <Devices>…</Devices>
    <Mute value="false" id="id6" name="Mute"/>
    <Pan max="1" min="0" unit="normalized" value="0.5" id="id5" name="Pan"/>
    <Sends>
      <Send destination="id20" type="post">
        <Volume unit="linear" value="0.2" id="id7" name="Volume"/>
      </Send>
    </Sends>
    <Volume max="2" min="0" unit="linear" value="0.66" id="id4" name="Volume"/>
  </Channel>
  <Track>…nested child tracks…</Track>
</Track>
```

- `contentType` is a list: `audio`, `automation`, `notes`, `video`, `markers` or `tracks`.
- Tracks nest: a child `Track` inside a `Track` is inside that group or folder.
- `Channel.role` is `regular`, `master`, `effect`, `submix` or `vca`.
- `Channel.destination` names the channel this one plays into by id. The main channel has
  `role="master"` and no destination.
- `Volume` is a real parameter (`linear` in practice); `Pan` is normalized 0 … 1 with 0.5 as
  center; `Mute` and `Enabled` are bool parameters with a `value` attribute.
- `Send` has `destination`, `type="pre"` or `type="post"`, and `Volume`, `Enable` and `Pan`
  children. A send without `type` is post-fader.
- `audioChannels` is 1 for mono, 2 for stereo; it is informational.

Every element that can be referenced (`Track`, `Channel`, `Clip`, `Send`, …) may have an `id`;
strings such as `id2` or UUIDs are both common. Ids are only meaningful inside one file.

## Clips and timelines

A `Clip` places a timeline on the arrangement or in a launcher slot:

```xml
<Clip time="0" duration="8" playStart="0" loopStart="0" loopEnd="8"
      fadeTimeUnit="beats" fadeInTime="0" fadeOutTime="0" name="Drums">
  <Notes timeUnit="beats">
    <Note time="0" duration="0.25" channel="0" key="36" vel="0.8" rel="0.5"/>
  </Notes>
</Clip>
```

Clip attributes:

- `time`, `duration` — on the parent timeline.
- `contentTimeUnit`, `playStart`, `playStop`, `loopStart`, `loopEnd` — inside the content.
- `fadeTimeUnit`, `fadeInTime`, `fadeOutTime` — fades in beats or seconds. A negative
  `fadeInTime` on an audio clip makes it start earlier (a crossfade); Suhina does not model
  that.
- `enable` — `true` by default.
- `reference` — the id of another content timeline; the clip then plays that content instead of
  an inline child. A clip has either inline content or `reference`, never both.
- `name`, `color` (`#rrggbb`), `comment`.

A clip's content is one of `Notes`, `Clips`, `Warps`, `Audio`, `Video`, `Lanes`, `Points`,
`Markers` or `ClipSlot`. The common cases:

- `Notes` — a timeline of `Note` (`time`, `duration`, `key`, `channel` 0 … 15, `vel` and `rel`
  0 … 1).
- `Warps` — an audio file mapped onto musical time:

  ```xml
  <Warps contentTimeUnit="seconds" timeUnit="beats">
    <Audio duration="4.657" channels="2" sampleRate="44100">
      <File path="audio/Drums.wav"/>
    </Audio>
    <Warp time="0" contentTime="0"/>
    <Warp time="8" contentTime="4.657"/>
  </Warps>
  ```

  The nested `Audio` keeps the file's own length in seconds; the `Warp` points map beats
  (`time`) to seconds (`contentTime`) and are linearly interpolated between. At least two are
  needed. `Audio.algorithm` names the vendor's stretch algorithm.
- `Clips` — a nested timeline of clips. Audio exports commonly write a clip whose content is a
  timeline of one audio clip (the file's events); several nested clips are not one region and
  are not mapped whole.

A `Notes` timeline nested in a clip is local to the clip. A timeline with a `track` attribute
is local to that track and can carry content for several tracks (a shared pattern).

## Arrangement

```xml
<Arrangement id="id19">
  <Lanes timeUnit="beats">
    <Lanes track="id2">
      <Clips>
        <Clip time="0" duration="8">…</Clip>
      </Clips>
    </Lanes>
    …
  </Lanes>
  <Markers timeUnit="beats">
    <Marker time="32" name="Chorus"/>
  </Markers>
  <TempoAutomation>
    <Target parameter="id0"/>
    <RealPoint time="16" value="140" interpolation="linear"/>
  </TempoAutomation>
  <TimeSignatureAutomation>
    <Target parameter="id1"/>
    <TimeSignaturePoint time="64" numerator="3" denominator="4"/>
  </TimeSignatureAutomation>
</Arrangement>
```

`Lanes` holds parallel timelines, each optionally scoped to a track by `track`. The usual
arrangement is one `Lanes` per track containing `Clips`. `Markers` holds cue markers (a time
and a name, optional color and comment).

Automation is a `Points` timeline:

```xml
<Points timeUnit="beats" unit="linear">
  <Target parameter="id4"/>
  <RealPoint time="0" value="1" interpolation="hold"/>
  <RealPoint time="16" value="0.5" interpolation="linear"/>
</Points>
```

`Target.parameter` references a parameter element's `id` — a channel's `Volume`, `Pan` or
`Mute`, or a parameter inside a device — and `Target.expression` selects a note expression
instead. `RealPoint` has `value` and `interpolation` (`hold` or `linear`, `hold` by default)
for the segment starting at that point; `BoolPoint`, `EnumPoint`, `IntegerPoint` and
`TimeSignaturePoint` carry their value in attributes. `unit` says what the points mean
(`linear`, `normalized`, `percent`, `decibel`, `hertz`, `semitones`, `seconds`, `beats`,
`bpm`).

Tempo automation defines the beats-to-seconds conversion itself: the reader takes it as the
tempo map, and the writer derives it from Suhina's tempo map.

## Scenes

```xml
<Scenes>
  <Scene name="Intro" id="scene-1">
    <Lanes>
      <ClipSlot track="id2" hasStop="true">
        <Clip time="0" duration="8">…</Clip>
      </ClipSlot>
      <ClipSlot track="id9" hasStop="false"/>
    </Lanes>
  </Scene>
</Scenes>
```

A `Scene` holds `ClipSlot` elements, each scoped to a track by `track`; a slot holds at most
one `Clip`. `hasStop` marks an empty slot whose stop button stops the track when the scene
launches. Scenes have no tempo or time signature of their own.

## Devices and plug-ins

`Channel` holds devices in order under `Devices`. The kinds are `Vst2Plugin`, `Vst3Plugin`,
`ClapPlugin`, `AuPlugin`, `BuiltinDevice`, `Equalizer`, `Compressor`, `NoiseGate` and `Limiter`.

```xml
<Vst3Plugin deviceName="Serum" deviceVendor="Xfer Records"
            deviceID="56534558667350736572756D20320000" deviceRole="instrument" loaded="true" id="id7" name="Serum">
  <Parameters>
    <RealParameter parameterID="1" value="0.5" unit="normalized" id="p1" name="Cutoff"/>
  </Parameters>
  <Enabled value="true" id="id8" name="On/Off"/>
  <State path="plugins/serum.vstpreset"/>
</Vst3Plugin>
```

- `deviceID` is the plug-in's identifier in its own standard: decimal for VST2, the VST3
  class id as 32 hex digits without dashes for VST3, the text id for CLAP. Real files (Bitwig)
  and Cubase's plug-in cache use the FUID text without dashes; the reader also accepts the
  canonical UUID form.
- `deviceRole` is `instrument`, `noteFX`, `audioFX` or `analyzer`; `loaded` is informational.
- `State` is a file inside the container, in the plug-in's preset container: VST2 in FXB or
  FXP, VST3 in `.vstpreset`, CLAP in `.clap-preset`. A VST3 `.vstpreset` is Steinberg's
  layout: a 48-byte header ending in the offset of a `List` chunk, and that chunk's entries
  locating the component (`Comp`) and controller (`Cont`) states. Other layouts are not a
  `.vstpreset` and are rejected.
- `deviceRole` comes from the model. A project imported before the model kept the role may
  not say an instrument is one; the session asks the installed plug-ins before writing, so
  the role is still `instrument`.
- `Parameters` holds the parameters that automation names; `parameterID` is the plug-in's own
  parameter id (VST2 index, VST3 `ParamID`). The note in the schema says built-in parameters
  live in their own elements (`Equalizer` bands, `Compressor.Threshold`, …) and must not
  repeat in `Parameters`.
- `Equalizer`, `Compressor`, `NoiseGate` and `Limiter` are generic built-in devices with
  named real or bool parameters: an EQ has `Band` elements (`type`, `order`, `Freq`, `Gain`,
  `Q`, `Enabled`) and `InputGain`/`OutputGain`.

## What this crate does

- Reads a 1.0 file from disk, from any ZIP reader in the tests, and writes one.
- Caps what one file adds: the container is read only to 8 GiB, at most 10 000 entries are
  parsed, `project.xml` to 512 MiB, each extracted media file to 2 GiB, all extracted media to
  8 GiB, and the plug-in state one import keeps to 2 GiB. The declared entry count is checked
  from the ZIP end record before the central directory is parsed. The launcher's dense grid is
  capped at 1 000 000 slots before it is allocated. These are work and read bounds; the model
  built from the file has its own caps (tracks, notes, automation points), so the limits are
  not a promise that importing a hostile file cannot exhaust memory.
- Extracts embedded media into a cache folder under the system's temporary directory, keyed by
  the file's path, size and modification time, so opening the same file again reuses it; each
  entry is extracted under a folder of its own (names that differ only by letter case keep
  separate files on a case-insensitive filesystem), and a link in the cache is not written
  through. Each copy is staged beside its cache path and renamed into place only when it is
  complete, so a failed import never truncates or removes a file an earlier import returned.
  The importer returns the exact files it extracted (`Import::media`), and the session vouches
  for those paths beyond the project folder, so `suhina-cli` and the MCP server read the audio
  too (`docs/spec/missing-files.md` › Project file boundaries). A native save collects those
  files into `Samples/Collected` beside the saved project, so it never points at the temporary
  cache.
- Writes audio and plug-in state into the container, so a written `.dawproject` is a single
  file. Audio that cannot be found or is not trusted is written as an external reference and
  reported; a file at or over the reader's 2 GiB per-file limit is not embedded, because the
  copy would open with silence. The writer keeps plug-in state within the 2 GiB a reader
  retains, counts every entry (XML, metadata, state and audio) against the 8 GiB and
  10 000-entry limits before writing, checks the finished archive's size before it replaces the
  destination, and writes through a staging file of its own.
- Writes the arrangement and the launcher's scenes. A host without a session view, such as
  Cubase, reads the arrangement and ignores the scenes.
- Writes the `metadata.xml` an imported file carried back as it was; a project that never had
  one gets an empty `<MetaData/>`, as the model has no title, artist or other library fields.
