---
description: How DAWproject elements map onto the Suhina model on import and export, including tempo automation, pan units, shared content and what is left out
read_when: DAWproject import, DAWproject export, model mapping, tempo automation, pan normalized, clip content, shared clips, device state, VST3 vstpreset, what DAWproject leaves out
type: spec
status: draft
last_verified: 2026-12-21
covers:
  - crates/dawproject/src/lib.rs
  - crates/dawproject/src/read.rs
  - crates/dawproject/src/write.rs
  - crates/dawproject/src/state.rs
  - crates/session/src/lib.rs
  - crates/session/src/commands/project.rs
---

# DAWproject model mapping

How each DAWproject 1.0 element becomes part of the Suhina model, and how a Suhina project is
written back. The container and the element catalog are in
[`dawproject-format.md`](dawproject-format.md); the model is in
[ADR 0001](../decisions/0001-daw-neutral-model.md).

## Project and transport

| DAWproject | Suhina |
|---|---|
| `Project` | `Project`; `version` must be `1.0`, or `0.1`, which some programs write for the same format |
| `Application` | nothing (the writer writes `name="Suhina"`, the crate's version) |
| `metadata.xml` | kept verbatim in `Project::extensions` (`format="dawproject"`, `key="metadata.xml"`); the writer writes it back |
| `Transport.Tempo` | `Transport::tempo_bpm` (bpm) |
| `Transport.TimeSignature` | `Transport::time_signature` |
| `Arrangement.TempoAutomation` | `Transport::tempo_changes` (see below) |
| `Arrangement.TimeSignatureAutomation` | `Transport::time_signature_changes` |
| `Arrangement.Markers` | `Arrangement::markers` (beat and name; a color has no model field) |
| — | the loop region and its on switch have no DAWproject element; the writer leaves them out and says so |
| — | swing, the crossfader and controller mappings have no DAWproject element |

### Tempo automation

DAWproject point `interpolation` describes the segment that starts at the point. Suhina's
`TempoPoint` describes the segment that ends at it: `ramp` is true when the tempo glides from
the point before to this point's bpm.

- A point at time 0 or before sets the start tempo.
- For each later point, `ramp` is true when the point before it has `interpolation="linear"`.
- The last point's `interpolation` makes no difference to the tempo after it; the writer writes
  `hold` there.
- Two points on one beat: a `hold` point replaces the tempo at once; a `linear` point before a
  `hold` point is a glide that arrives and then jumps, which Suhina keeps as two changes.

Time-signature points are in beats; Suhina counts changes in bars. The reader asks the meter
built from the changes read so far, and a point that is not on a bar line is moved to the next
bar with a warning. The writer writes each change at its bar's first beat.

## Structure

| DAWproject | Suhina |
|---|---|
| `Track` | `Track`, one per element, with a stable `TrackId` in document order |
| `Track` nested in `Track` | `Track::parent`; the inner track is in the outer group |
| `contentType` includes `notes` / `audio` | `Track::content` |
| `contentType` includes `tracks` with no `Channel` | `Track::folder` (a presentation folder) |
| `Track.color`, `name` | `Track::color`, `Track::name` |
| `Track.loaded="false"` | imported loaded; DAWproject has no disabled track in the model, warned |
| `Channel` in a `Track` | `Channel`; `Track::channel` names it |
| a bare `Channel` in `Structure` | a `Channel` with a track of its own (a return or bus) |
| `Channel.role` `regular` / `effect` / `submix` | `ChannelRole::Regular` / `Effect` / `Submix` |
| `Channel.role="master"` | the project's one `ChannelRole::Master`; it has no track |
| `Channel.role="vca"` | `Regular`, warned |
| `Channel.destination` | `Channel::output`; absent or the master means the main output (`None`) |
| `Channel.Volume` | `Channel::volume` (linear gain) |
| `Channel.Pan` | `Channel::pan` (-1 … 1) |
| `Channel.Mute` | `Channel::mute` |
| `Channel.solo` | `Channel::solo`; on an `effect` channel only in a file Suhina wrote, as other programs mark so one that stays heard while tracks are soloed, which every FX track does |
| `Send` | `Send` in list order; `type="pre"` is `pre_fader` |
| — | `Channel::cue` is not written |

Parameter units are honored on read:

- `unit="linear"` is the value.
- `unit="decibel"` is `10^(value/20)`.
- `unit="normalized"` is `min + value × (max − min)`, with `0 … 1` when the range is absent.
- `percent` is divided by 100 first; other units are used as they are with a warning.

A normalized pan (`min="0" max="1"`, center 0.5) becomes `2 × value − 1`; a pan declared
`min="-1" max="1"` is used as it is. The writer always writes pan normalized 0 … 1 and volume
linear.

A `Send` whose `Enable` is `false` has no Suhina counterpart (the model has no disabled send);
it is left out with a warning and its XML is kept in the project's extensions, not turned into
a live route. `Channel.audioChannels` is informational and ignored.

## Clips, contents and lanes

| DAWproject | Suhina |
|---|---|
| `Clip` on a `Clips` timeline | `Clip` on an `ArrangementLane` |
| `Clip` in a `ClipSlot` | `Clip` in a `LauncherColumn` slot |
| inline `Notes`/`Warps`/`Audio` content | one `ClipContent` in `Project::contents` |
| `Clip.reference` | the same `ContentId` as the referenced content (a linked copy) |
| a `Notes`/`Warps` element with `track` | a `ContentLane::target` naming that track (a shared pattern) |
| `Clip.time`, `duration` | `Clip::start`, `length` (beats) |
| `playStart` | `Clip::offset` |
| `loopStart`/`loopEnd` | `Clip::loop_range` when the end is after the start |
| `playStop` | nothing of its own; `duration` and the loop shape the clip |
| `enable="false"` | `Clip::enabled = false` |
| `fadeInTime`/`fadeOutTime` (beats) | `Clip::fade_in`, `fade_out`; a negative crossfade fade is clipped to 0, warned |
| `Clip.color`, `name` | `Clip::color`; the content's `name` |
| `contentTimeUnit` | converted to beats by the tempo map at the clip's start |

Nested `Clips` inside a clip are the format's way of storing an audio clip's event timeline.
When the nested timeline holds one audio region it is used as the content; several nested
clips, or a nested timeline whose regions differ, are not one Suhina content, so the first is
used and the rest are warned about. Note expression timelines inside a `Note`, `Video` content,
and `Points` content have no Suhina counterpart and are warned about; their XML is kept in the
content's `Extensions` (a whole unsupported clip under the `clip` key, an unsupported lane under
`content-lane`), and the content has no playable lanes.

A content's length is the largest of its notes' ends, its loop end, its `playStop` and its
clip's duration; media in seconds are converted at the start tempo.

## Audio

| DAWproject | Suhina |
|---|---|
| `Audio.File.path` (embedded) | `AudioRegion::file`, the extracted file's absolute path, so a same-named file beside the package is never read instead |
| `external="true"` | `AudioRegion::absolute_file` is the path joined to the `.dawproject`'s folder (an absolute one as it is), decided from the name alone: the reader never looks at the disk. The session finds the file with its trust (`suhina_media::locate`); one outside what Project file boundaries allows stays missing |
| `external="false"` | extracted to the media cache; `absolute_file` points there, and the session trusts that exact file |
| `Audio.sampleRate`, `channels`, `duration` (seconds) | `AudioRegion::sample_rate`, `channels`, `duration_seconds` |
| `Warps` points | `ClipAudio::warp_markers` (beat and seconds) |
| `Warps` present | `ClipAudio::warped = true`; plain `Audio` in seconds is `warped = false` and keeps no markers |
| `Audio.algorithm` | `ClipAudio::stretch` when it names a known algorithm (`stretch`, `repitch`, …); otherwise `Smooth`, warned |
| — | gain, transpose and the gain envelope have no DAWproject element; the writer warns |

The reader takes the first `Audio` in a `Warps`; extra `Audio` or `Video` children are warned
about.

## Devices

| DAWproject | Suhina |
|---|---|
| `Vst2Plugin.deviceID` (decimal) | `DeviceKind::Vst2 { id }` |
| `Vst3Plugin.deviceID` (UUID) | `DeviceKind::Vst3 { id }` as 32 upper-case hex digits |
| `ClapPlugin.deviceID` (text) | `DeviceKind::Clap { id }` |
| `AuPlugin` | `DeviceKind::Foreign { format: "dawproject", id: "AuPlugin" }`, warned; the writer writes no `AuPlugin` yet, so a `DeviceKind::Au` or `DeviceKind::Au3` device is left out and warned about |
| `BuiltinDevice`, `Equalizer`, `Compressor`, `NoiseGate`, `Limiter` | `DeviceKind::Foreign` with the element's name, raw XML kept in `Extensions` until each gets a mapping |
| `deviceRole="instrument"` | `Device::instrument = true` |
| `deviceName` / `name` | `Device::name` (the `name` attribute wins, so a renamed device keeps its name) |
| `Enabled.value` | `Device::enabled` |
| `Parameters` | `Device::params`, by `parameterID` |
| `State` | `Device::state` in its standard container (VST2 FXB, VST3 component state) |
| `pluginVersion`, `deviceVendor`, `loaded` | not in the model; kept in `Extensions` when they matter |

For a VST3 `.vstpreset`, the `Comp` chunk becomes `Device::state` and the `Cont` chunk is kept
in `Device::extensions` (`format="dawproject"`, `key="Vst3ControllerState"`), as the `.als`
reader keeps the controller state. The writer builds the `.vstpreset` back from the two. A VST2
state that is an FXP single program is converted to the FXB bank the model stores; a state in
an unknown container is kept verbatim and warned about. A CLAP `.clap-preset` is kept verbatim.

A plug-in parameter is written normalized for VST2 and VST3 (its `value` over `min` … `max`,
or its normalized value) and in its declared unit for CLAP. Automation points on a plug-in
parameter become a `Points` timeline whose `Target.parameter` names the parameter element's
id; the writer writes such an element for every automated parameter.

## Automation

| DAWproject | Suhina |
|---|---|
| `Points` targeting a channel `Volume`/`Pan`/`Mute` | `Channel::automation` lane named `volume`/`pan`/`mute` |
| `Points` targeting a device parameter | `Device::automation` lane named by the parameter id |
| `RealPoint` | `AutomationPoint` with a straight `Curve`; `interpolation="hold"` is a step written as two points on one beat, which the model has no single-point step for |
| `BoolPoint` targeting mute | value 1 or 0 |
| `EnumPoint`/`IntegerPoint` | rounded value in the parameter's range, warned when it is not integral |
| `Target.expression` | no counterpart; warned |

Suhina curves have two Bézier handles; DAWproject has `hold` and `linear` only. The writer
writes `linear` for every straight curve; a bent curve is written straight and warned about,
so re-importing a written file gives the same points but not the same bend.

## Scenes and launcher

| DAWproject | Suhina |
|---|---|
| `Scenes.Scene` (in order) | `Launcher::scenes` |
| `Scene.name`, `color` | `Scene::name` (the model has no scene color) |
| `ClipSlot.track` + nested `Clip` | the slot in that track's `LauncherColumn` |
| `ClipSlot.hasStop` | `Slot::has_stop` |
| — | scene tempo and time signature have no DAWproject element; the writer leaves them out and warns |

## Writing

The writer produces one self-contained file:

- `project.xml` and `metadata.xml` at the container root.
- Audio files embedded under `audio/`, plug-in state under `state/`, both named by a counter
  and the source file's name. Audio is read from the project's folder (relative paths) or from
  `absolute_file`; a file that cannot be found is written as an external reference with a
  warning.
- Ids as `id0`, `id1`, … in document order.
- The model's master channel as a `Track` named `Main` with a `Channel` of `role="master"`;
  other channels under their tracks, and channels without a track as bare `Channel` under
  `Structure`.
- Content written once and then referenced by id when several clips play it, except a looped
  notes clip, which gets its own; Suhina's `linked` flag has no DAWproject attribute and is
  implied by sharing. Audio clips sharing a content but keeping their own warp markers or
  stretch mode (per-clip in Suhina) each get a content element of their own; only clips whose
  serialized warp data matches share one, and the embedded audio file stays shared.
- A looped notes clip is written **unrolled** when its offset is within its loop and the
  unrolled notes stay within the writer's caps (1 000 000 notes, and the 100 000 passes
  playback performs): its notes repeat across the clip's length and it has no
  `loopStart`/`loopEnd`, including the partial first pass when the clip starts inside its loop.
  Cubase imports only a MIDI clip's content window and does not repeat MIDI loop points, so
  the looped form lost most of its notes there. A clip whose offset lies outside its loop, or
  whose unroll would be larger, keeps its loop points instead, which a host that ignores MIDI
  loop points does not repeat. Reading a written file back gives an unlooped clip with the
  same notes; the loop markers are not kept.
- The arrangement and the launcher's scenes are both written. A host without a session view,
  such as Cubase, reads the arrangement and ignores the scenes.
- A package without `Scenes` (from an arrangement-only writer) opens with the blank project's
  scenes and a launcher column for its tracks, as the other importer without scenes does. A clip
  with warp off is written as plain `Audio` in seconds, without the markers the model keeps but
  does not play.
- Every point and value at full `f64` precision.

Left out. The writer reports what it sees while writing: the loop region, scene tempo and time
signature, muted notes (the format cannot mute one), automation lanes the person turned off (a
`Points` timeline has no enabled attribute; writing its points would turn the lane back on), note
expressions, bent automation curves, missing or untrusted audio, a clip's gain, gain envelope
and transpose, device groups, Suhina's built-in devices and Audio Units. The rest are omitted
silently because the writer does not read them: swing, the crossfader, controller mappings, take
lanes, lane layouts, collapsed devices, MIDI and audio inputs, crossfade assignments, follow
actions and launch settings, ARA state, note velocity ranges and marker colors.
