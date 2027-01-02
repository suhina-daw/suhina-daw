---
description: The Live Set (.als) format as observed: container, tracks, clips, notes, a clip's scale, audio, warp markers, devices and MIDI effects, automation envelopes, locators
read_when: reading .als, importer, XML element, warp mode, WarpMode, automation envelope, plug-in automation, FloatEvent, CurveControl, MIDI effects, MidiChord, MidiArpeggiator, clip scale, ScaleInformation, warp markers, locators, arrangement markers, time signature, tempo envelope, tempo changes, devices, plug-in state, Utility, StereoGain, device parameters, muted note, deactivated note, IsEnabled, velocity range, VelocityDeviation, per-note expression, MPE, PerNoteEventStore, pitch bend per note
type: spec
status: current
last_verified: 2027-01-02
covers:
  - crates/als/src/lib.rs
  - crates/als/src/devices.rs
  - crates/als/src/automation.rs
  - crates/als/src/scale.rs
  - crates/als/src/expression.rs
  - crates/plugins/src/vst2.rs
  - crates/als/tests/synthetic.rs
  - crates/als/tests/corpus.rs
  - crates/als/tests/automation.rs
  - crates/als/tests/corpus_automation.rs
  - crates/als/tests/corpus_velocity.rs
---

# Live Set (`.als`) format

What we have learned about the Live Set format, from Live Sets we authored ourselves (see
[`als-corpus.md`](als-corpus.md)). Written in our own words; no Ableton code or documentation text.

- **Observed with:** Live 12.4.6 (`Creator="Ableton Live 12.4.6"`, `MinorVersion="12.0_12402"`,
  `MajorVersion="5"`), Windows.
- **Corpus:** series 1, files `00`–`20` (MIDI clips, scenes, mixer); series 2, files `30`–`35` (audio clips); series 3, files `40`–`44` (devices, plug-ins); series 4, files `50`–`62` (time signatures, clip markers, deactivation, groups, unwarped audio); series 6, files `110`–`135` (Utility); series 7, files `300`–`314` (automation, saved with Live 12.1); series 13, files `900`–`925` (warp modes and their settings, Live 12.1).
- Every statement marked **(hypothesis)** still needs a corpus file that proves it.

## Container

A `.als` file is gzip-compressed UTF-8 XML. The root element is `<Ableton>` with the version
attributes above; its only relevant child is `<LiveSet>`.

Most scalar values are stored as an element with a `Value` attribute, for example
`<Name Value="Test" />`. Automatable parameters are an element with a `<Manual Value="…"/>` child
(the current value when there is no automation) plus automation and MIDI-mapping data.

Many elements carry an `Id` attribute. Ids are unique only among siblings of the same kind and
are **not stable**: Live renumbers some of them on every save (see *Noise*), and moving an
arrangement clip gives it a new id. Never use them to identify an object across saves.

## Time

All musical times are in **beats** (quarter notes), as decimal numbers. Note `Time="1"` is beat 2
of bar 1; `Duration="1"` is a quarter note. Bars are not stored; at 4/4, bar 3 starts at beat 8.

Default automation values use the time `-63072000` as a "before everything" marker.

## Transport

| What | Where (under `LiveSet/MainTrack/DeviceChain/Mixer`) | Encoding |
|---|---|---|
| Tempo | `Tempo/Manual@Value` | BPM as a decimal number |
| Time signature | the default event of the time-signature automation envelope (below) | An integer code: `99 × log2(denominator) + numerator − 1`. Observed: 3/4 = `200`, 4/4 = `201`, 6/8 = `302`, 7/8 = `303`. |

Each parameter's current value also lives in the default event (`Time="-63072000"`) of its
automation envelope. The envelope is found through ids: the parameter's `AutomationTarget@Id`
equals `MainTrack/AutomationEnvelopes/Envelopes/AutomationEnvelope/EnvelopeTarget/PointeeId@Value`.
For the tempo, `Manual` and the default event change together (a `FloatEvent`). For the time
signature only the default event changes (an `EnumEvent`); `TimeSignature/Manual` stayed `201`
through files `50`–`53`. **Read the envelope first and fall back to `Manual`.**

### Tempo and time-signature changes

A tempo or time-signature change over the song is more events in the same envelope, after the
default event: `FloatEvent` (tempo) or `EnumEvent` (time-signature code), each with `Time` in
beats and `Value`, as every envelope ([Automation](#automation)). Corpus file
[`311-tempo.als`](als-corpus.md#arrangement-automation-300315) confirms it for the tempo: points
at 1.1.1 `120` and 3.1.1 `140` are `Time="0" Value="120"` and `Time="8" Value="140"` in BPM. In
its bounce, beats land within 10 ms of a tempo that moves straight in BPM over the beats, but
7–9 ms later, more so further into the ramp **(open: how Live steps a tempo ramp)**. Two
events on one time are a jump, as in every envelope. A time-signature change over the song is
still a **hypothesis** (no corpus file yet). Suhina reads them into the [tempo map](tempo-map.md):

| Events | Becomes |
|---|---|
| A tempo breakpoint at or before beat 0 | the start tempo |
| A later tempo breakpoint | a tempo change at its time: a ramp from the breakpoint before it, a step when there is none (only the default event) or it shares its time |
| A jump after a glide (two breakpoints on one time) | both: the ramp arrives, then the tempo steps |
| A time-signature breakpoint at or before beat 0 | the start signature |
| A later one on a bar line (counted through the signatures before it) | a signature change from that bar |
| One inside a bar, a tempo outside 1–999, a code that is not a signature, a time that is not a number | left out, with a warning |

At most 100 000 events are read from one envelope.

## Tracks

`LiveSet/Tracks` lists the tracks in display order. Element names give the kind: `MidiTrack`,
`AudioTrack`, `ReturnTrack` and `GroupTrack`. The main output is the
separate `LiveSet/MainTrack`.

Per track:

| What | Where | Notes |
|---|---|---|
| Name | `Name/EffectiveName@Value` | Default names look like `1-MIDI`, `3-Audio`, `A-Reverb`. |
| Color | `Color@Value` | Index into Live's color palette. |
| Group | `TrackGroupId@Value` | `-1` when not in a group; otherwise the group track's `Id`. Grouping two tracks (file `60`) inserted a `GroupTrack` before them and renumbered the default names (`3-Audio` became `4-Audio`). A `GroupTrack` has a `TrackGroupId` too, so a group inside a group names the outer group's `Id`; the reader takes any depth (the synthetic tests write such sets by hand from this; no corpus file holds one yet). A track whose groups contain each other, or that sits deeper than Suhina nests groups (16 levels), is moved to the top level and plays to the main output, with a warning. |
| Mixer | `DeviceChain/Mixer` | see below |
| Output | `DeviceChain/AudioOutputRouting/Target@Value` | `AudioOut/Main` routes to the main output; `AudioOut/GroupTrack` to the track's group. |
| MIDI input | not read yet | An imported track hears every MIDI port and channel when armed ([ADR 0017](../decisions/0017-inputs-and-latency.md)); where a Live Set keeps a track's input is still to be observed. |
| Session clips | `DeviceChain/MainSequencer/ClipSlotList/ClipSlot` | One slot per scene, in scene order. Return tracks have no slots. |
| Arrangement clips | `DeviceChain/MainSequencer/ClipTimeable/ArrangerAutomation/Events` | `MidiClip` (and `AudioClip`) elements. |

### Mixer

Under `DeviceChain/Mixer`, values in `…/Manual@Value`:

| What | Element | Encoding |
|---|---|---|
| Volume | `Volume` | Linear gain. `1` = 0 dB; `0.5011872053` = −6 dB. |
| Pan | `Pan` | `-1` … `1`; Live's "50L" is `-1` (full left). |
| Track on/off ("mute") | `Speaker` | `true` = playing, `false` = muted. |
| Sends | `Sends/TrackSendHolder[n]/Send` | Linear gain. One holder per return track, in return-track order. "−∞" in the UI is stored as `0.0003162277571` (−70 dB). |

Each of these has an `AutomationTarget` beside its `Manual`, and can have an envelope
([Automation](#automation)). The main track's `Volume` works the same way (file `310`); its `Pan`
and `Speaker` are read the same way **(hypothesis)**.

## Scenes

`LiveSet/Scenes/Scene`, in display order. A new scene inserted in the middle gets the next free
`Id` but takes its place in the list, so **order comes from the list, not the ids**.

Per scene: `Name@Value`, `Tempo@Value` with `IsTempoEnabled@Value` (the tempo applies only when
enabled), and the same pair for time signature.

## MIDI clips

The same `MidiClip` element is used in session slots
(`ClipSlot/ClipSlot/Value/MidiClip`) and on the arrangement.

| What | Where | Notes |
|---|---|---|
| Arrangement position | `@Time` | Beats. Session clips have `Time="0"`. |
| Extent | `CurrentStart@Value`, `CurrentEnd@Value` | Arrangement clips: positions on the arrangement (`8` … `12` for a one-bar clip at bar 3). Session clips: positions in the clip's content (`0` … `4`). |
| Loop on/off | `Loop/LoopOn@Value` | |
| Loop region | `Loop/LoopStart@Value`, `Loop/LoopEnd@Value` | In content beats. Setting the clip length to 2 bars changed `LoopEnd` (and `CurrentEnd`) from 4 to 8. |
| Start marker | loop on: `LoopStart + StartRelative`; loop off: `LoopStart` | Beats. See *Markers* below. |
| End marker (loop off) | `Loop/LoopEnd@Value` | Not `OutMarker`, whose meaning is still unknown. |
| Name, color | `Name@Value`, `Color@Value` | |
| Deactivated clip | `Disabled@Value` | `true` after selecting the clip and pressing `0` (file `58`). |

### Markers

Observed on a session clip with a 2-bar loop (files `54`–`57`), in beats:

| Edit | `LoopStart` | `LoopEnd` | `StartRelative` | `LoopOn` | `HiddenLoopStart`/`End` |
|---|---|---|---|---|---|
| before | 0 | 8 | 0 | true | 0 / 4 |
| Start → 1.2.1 | 0 | 8 | **1** | true | |
| Loop Position → 1.3.1 | **2** | **10** | **7** | true | |
| Loop off | **9** | 10 | **0** | **false** | **2 / 10** |
| End → 3.4.1 | 9 | **11** | 0 | false | 2 / 10 |

- With the loop on, the start marker is `LoopStart + StartRelative`. Moving the loop kept its
  length and moved the start marker by the same distance (to 3.2.1 = beat 9), so it stayed inside.
- Turning the loop off rewrote the fields: `LoopStart` became the start marker and `LoopEnd` the
  end marker, and the loop region moved to `HiddenLoopStart`/`HiddenLoopEnd` so it can return.
- For a session clip, `CurrentStart`/`CurrentEnd` follow: `CurrentEnd − CurrentStart` was the
  played length (8 with the loop on, then 1, then 2).

### Notes

Notes are grouped by key: `Notes/KeyTracks/KeyTrack`, each with `MidiKey@Value` (MIDI note
number) and its notes in `Notes/MidiNoteEvent`:

| Attribute | Meaning |
|---|---|
| `Time` | Start in content beats |
| `Duration` | Length in beats |
| `Velocity` | 0–127, **a decimal**: dragging gave `64.251297` |
| `OffVelocity` | Release velocity, 0–127 |
| `VelocityDeviation` | The note's velocity range, a whole number −127 … 127; `0` = none (series 14) |
| `NoteId` | Per-clip note id |
| `IsEnabled` | Present as `false` on a deactivated note (file `59`); absent otherwise |

A note with `IsEnabled="false"` is read as a **muted** note (`Note::muted`): it is kept, with its
time, length, key and velocity, and the importer does not play it
([ADR 0001](../decisions/0001-daw-neutral-model.md) › Amendment: muted notes). Before this the
importer dropped such notes, so a deactivated note in a set came in as a hole in the clip. File
`59` is the corpus file for it; a Suhina project saved with muted notes writes `"muted": true` on
those notes ([project files](../decisions/0010-project-files.md)).

**Velocity range** (corpus series 14, files 1000–1008): Live's note panel field *Velocity Range*
is stored as `VelocityDeviation`. A note without a range holds `0`; a range typed as −40 is
`-40` and reaches below the note's velocity, +20 is `20` and reaches above, and the field takes
−127 and 127 unclamped while `Velocity` stays as it was. What a note plays, recorded on a second
track: with velocity 100 and −40, sixteen notes came in at 60.56 … 96.65; with +20, at
101.25 … 119.03. The played velocities are decimals spread over the range, not whole steps.
Where the range reaches past the lowest velocity (velocity 20, −40) the notes came in at
1.64 … 19.64 and none at 1: Live seems to shrink the range to what can be played
(1 … 20) rather than clamp, which would put about half of them at 1. The top end was not
recorded.

The importer reads `VelocityDeviation` into `Note::velocity_range` one to one, rounded to a
whole step and kept within −127 … 127; a missing or unreadable value is `0` (no range). Suhina
rolls the range in whole steps and clamps the played velocity to 1 … 127
([ADR 0037](../decisions/0037-rolled-note-values.md)), so a note whose range reaches past the edge
plays the edge more often than in Live; the importer keeps the stored range as it is.

Live names MIDI note 60 "C3" (so 64 is E3, 67 is G3). Notes drawn without changing anything got
velocity 100 in one clip and 98 in another.

### Per-note expression

Observed in a Live 12 set saved by a user (not yet in our own corpus), with per-note pitch bends
drawn in the clip. Beside `KeyTracks`, the clip's `Notes` holds
`PerNoteEventStore/EventLists/PerNoteEventList`, one list per note and controller:

| What | Where | Notes |
|---|---|---|
| Note | `PerNoteEventList@NoteId` | The `NoteId` of a `MidiNoteEvent` in the same clip |
| Controller | `PerNoteEventList@CC` | `-2` pitch (observed); `-1` pressure and `74` slide **(hypothesis)** |
| Points | `Events/PerNoteEvent@TimeOffset`, `@Value` | `TimeOffset` in beats from the note's start |

- **Pitch** values are 170.65625 per semitone: 170.65625, 341.3125, 682.625, 1194.59375 and
  2047.875 for 1, 2, 4, 7 and 12 semitones; 8191.5 (the 14-bit half range) is 48. Negative
  values bend down. Two notes whose lists ended at 682.625 each glided onto a deactivated note
  4 semitones above it, which confirms the unit.
- Clips without per-note expression (in that set, clips without notes) store an empty
  `PerNoteEventStore/EventLists`.
- **Pressure and slide** are read as 0 … 127 until a corpus file shows them **(hypothesis)**.

The importer turns the lists into the note's curves (`Note::expression`, [ADR
0039](../decisions/0039-per-note-expression.md) › 6): pitch in semitones (value ÷ 170.65625),
pressure and timbre 0 … 1 (value ÷ 127), each clamped into its range. Offsets are clamped into the
note and sorted; of points at one offset the last in the file stays; points that are not numbers,
lists for a `NoteId` the clip lacks, other `CC` values and a second list for the same note and
controller are left out with a warning. A curve keeps its first 4,096 points and a clip at most
262,144 over all its curves (the model's limits); the rest is left out with a warning. The curves
are relative to the note, so the clip's loop and start markers do not touch them.

### Scale

A clip's scale, which MIDI effects with Use Current Scale on follow (see *MIDI effects* below,
and Pitch in [`pitch.md`](pitch.md)), is stored in the clip. The same elements also sit at the top of
`LiveSet`, for the set's own scale **(hypothesis: the one new clips take)**.

| What | Where | Encoding |
|---|---|---|
| Scale on | `IsInKey@Value` (in the clip); `InKey@Value` (in `LiveSet`) | `true`/`false`: the clip's Scale Mode switch |
| Root | `ScaleInformation/Root@Value` | 0 – 11, the semitones up from C |
| Scale | `ScaleInformation/Name@Value` | the scale's position in the clip's Scale Name list, from 0 |

Not from the corpus: from the set Live saved for the MIDI effect measurements
(`populate-midi-12.4.6.als`, a clip in C Major: `true`, `0`, `0`), and from sets generated with
other scales whose recordings Live played as those scales (Pitch, Chord, Random, Scale and
Arpeggiator with Use Current Scale on; every output note fell inside the scale written). Those
confirm Root `0` C, `2` D and `9` A, and Name `0` Major, `1` Minor, `2` Dorian and `11` Minor
Pentatonic. **(Hypothesis:)** the rest of the Name list is the Scale device's list of scales
(`MidiScale`'s `InternalScale`) without its first entry, the user's own grid, so Name n is
`InternalScale` n + 1. Not observed yet: whether a clip with Scale Mode off keeps its root and
scale, and the scale of an audio clip (possible since Live 12.1).

The importer reads a MIDI clip's scale into its content's scale
([ADR 0001](../decisions/0001-daw-neutral-model.md) › Amendment: clip scales;
`crates/als/src/scale.rs`), so MIDI effects that follow the scale, such as Pitch, follow it in
Suhina too. Twelve of Live's scales have a Suhina mode: Name `0` Major, `1` Minor, `2` Dorian,
`3` Mixolydian, `4` Lydian, `5` Phrygian, `6` Locrian, `10` Minor Blues (Suhina's Blues, the
same six notes), `11` Minor Pentatonic, `12` Major Pentatonic, `13` Harmonic Minor and `17`
Melodic Minor; those past `2` and `11` rest on the hypothesis above. A clip with Scale Mode off,
or without `IsInKey` (sets from before Live 12), has no scale. A clip with Scale Mode on comes in
without a scale, with a warning, when its scale has no Suhina mode (Whole Tone and the 22 others),
or when Root or Name is missing, not a whole number, or out of range (Root past 11, Name past
34). The set's own scale (`InKey`) is not read yet.

## Audio clips

Corpus: series 2, files `30`–`35` (one 4-second, 48 kHz WAV rendered by Suhina).

`AudioClip` shares `Time`, `CurrentStart`/`CurrentEnd`, `Loop`, `Name`, `Color` and `Disabled`
with `MidiClip`. Session audio clips sit in clip slots like MIDI clips, but **arrangement audio
clips are under `DeviceChain/MainSequencer/Sample/ArrangerAutomation/Events`**, not under
`ClipTimeable` as on MIDI tracks.

| What | Where | Notes |
|---|---|---|
| File | `SampleRef/FileRef/RelativePath@Value` | Relative to the Live Set's folder (`../loopwerk-demo.wav`). |
| File, absolute | `SampleRef/FileRef/Path@Value` | The full path on the machine that saved the set. **Personal data**: strip before sharing a corpus. |
| File size, checksum | `FileRef/OriginalFileSize`, `FileRef/OriginalCrc` | |
| Length | `SampleRef/DefaultDuration@Value` | In sample frames (`192000`). |
| Sample rate | `SampleRef/DefaultSampleRate@Value` | `48000` |
| Warp on/off | `IsWarped@Value` | |
| Warp mode | `WarpMode@Value` | A code per mode, and each mode's settings beside it: [Warp modes](#warp-modes). |
| Warp markers | `WarpMarkers/WarpMarker@SecTime`, `@BeatTime` | Pairs of (seconds in the file, beats in the clip). |
| Clip gain | `SampleVolume@Value` | Linear, `1` = 0 dB; −6 dB is `0.5011872053` (file `36`). Live's top, +24 dB, is written `15.8489332`, a hair over 10^(24/20) = 15.848931924…; the importer reads anything over +24 dB as +24 dB. |
| Transpose | `PitchCoarse@Value`, `PitchFine@Value` | Semitones, and cents **(fine: hypothesis)**. |

The file and its rate and length become the content's audio region; the warp switch, mode, markers,
gain and transpose become the clip's own audio state (`Clip::audio`, [ADR 0035](../decisions/0035-clip-gain-envelope.md)),
as each `AudioClip` carries its own.

**Warp markers.** A newly added file got markers at (0 s, beat 0) and (4 s, beat 8): Live assumed
120 bpm. Each list ends with one more marker 1/32 beat after the last real one
((4.015625 s, beat 8.03125)); it sets the playback rate after the last marker. Adding a marker on
beat 2 and dragging it right replaced the list with (0, 0), (0.500146 s, beat 1.125) and its
1/32-beat follower.

**Unwarped clips.** With warp off, the clip's loop fields are in **seconds**. Turning warp off
in file `31` changed `LoopEnd` from `8` (beats) to `4`; in file `61`, after a warp marker had been
moved, it became `3.9376458177`, which is beat 8 converted through the warp markers (0.500146 s at
beat 1.125, then 0.5 s per beat). Moving the start to 1 s (file `62`) set `LoopStart` to `1`. The
warp markers are kept in `SavedWarpMarkersForStretched` while warp is off. With warp off the loop
switch is unavailable in Live.
`OutMarker` and `CurrentEnd` did not change.

### Warp modes

From [corpus series 13](als-corpus.md#series-13-warp-modes) (files `900`–`925`, Live 12.1). Each
file changed one setting of one clip in Clip View; the diff showed one field.

| Code | Live shows | Suhina (`StretchMode`, ADR 0003) |
|---|---|---|
| `0` | Beats | `Rhythmic` |
| `1` | Tones | `Tonal` |
| `2` | Texture | `Texture` |
| `3` | Re-Pitch | `Repitch` |
| `4` | Complex (files `30`, `61`, `901`) | `Smooth` |
| `6` | Complex Pro | `HighQuality` (ADR 0003's amendment of 2026-11-16: full mixes) |

Live 12.1's menu offers these six; code `5` was never seen. Any other code keeps Smooth, with a
warning that names the clip and the code. A new clip takes the mode chosen in Live's preferences
(Complex in this corpus; Beats is Live's factory setting).

Every `AudioClip` stores the settings of all modes, whatever its mode, next to `WarpMode`:

| Field | Live shows | Range seen | Default | Suhina (`WarpSettings`) |
|---|---|---|---|---|
| `TransientResolution` | Beats › Preserve | `0`–`6`: the menu's position: 1 Bar, 1/2 Bar, 1/4 Bar, 1/8 Bar, 1/16 Bar, 1/32 Bar, Transients (files `907`, `908`) | `6` | `slice`: `2`–`5` are 1/4–1/32, `6` transients. `0` and `1` (1 Bar, 1/2 Bar) have no slice of that length in Suhina: 1/4, with a warning |
| `TransientLoopMode` | Beats › loop icon | `0` off, `1` loop forward, `2` back and forth (`909`, `910`) | `2` | `tail`: off, loop, back and forth |
| `TransientEnvelope` | Beats › Envelope | `0`–`100`, as shown (`911`) | `100` | `envelope`, percent |
| `GranularityTones` | Tones › Grain Size | `12`–`100`, as shown (`912`) | `30` | `grain`, ms **(hypothesis)** |
| `GranularityTexture` | Texture › Grain Size | `2`–`263`, as shown (`913`) | `65` | `grain`, ms |
| `FluctuationTexture` | Texture › Flux | `0`–`100`, as shown (`913`) | `25` | `scatter`, percent |
| `ComplexProFormants` | Complex Pro › Formants | as shown | `100` | `formants`, percent (0 to 100) |
| `ComplexProEnvelope` | Complex Pro › Envelope | as shown | `128` | none |

Live shows no unit for Grain Size and Flux. Bounces of a click train stretched 2× (one click a
second, files `920`–`925`) measured them: in Texture with Flux 0, each click comes back once per
half grain, 32.5 ms apart at Grain Size 65 and 100 ms apart at 200: grains of that many
milliseconds, a new one every half grain, as Suhina's grain stretch
(`crates/stretch/src/grains.rs`) builds them. Flux 100 at Grain Size 200 spread the repeats by
about one grain each way, as Suhina's scatter at 100 % moves a grain's start by up to one grain
either way; the points between are taken as linear **(hypothesis)**. Tones' repeats were uneven
(30 and 60 ms apart at 30 and 100), as grains lined up with the sound's pitch are, so they did not
measure its Grain Size: it is taken as milliseconds like Texture's **(hypothesis)**.

The importer reads the settings of the clip's own mode only, so a clip keeps Suhina's defaults for
the others; a Tones clip's grain comes from `GranularityTones`, a Texture clip's from
`GranularityTexture`. Each number is held within Suhina's range (`WarpSettings::held`). A Complex
Pro clip's `ComplexProFormants` fills High quality's **Formants**. Suhina ignores Envelope and
warns when it differs from 128.

Adding the first clip to an empty track renamed the track after the clip (`4-Audio` →
`4-loopwerk-demo`), stored in `Name/EffectiveName` and `Name/MemorizedFirstClipName`.

## Locators

The named positions on the arrangement's timeline (locators) import as arrangement markers
([arrangement editing](arrangement-editing.md#markers)). Live's published Live Object Model
documentation describes a locator (`CuePoint`) as a name and a time in beats. Where the set
stores them is a **hypothesis** until [corpus series 11](als-corpus.md#series-11-locators)
proves it:

| What | Where | Notes |
|---|---|---|
| The locators | `LiveSet/Locators/Locators/Locator`, one per locator | **(hypothesis)** Order not relied on: the importer sorts by time. |
| Position | `Time@Value` | Beats from the start of the arrangement, as everywhere else **(hypothesis)**. |
| Name | `Name@Value` | Any text, may be empty **(hypothesis)**. |

The importer reads only these two values. A locator without a `Time`, or with a negative one, is
skipped with a warning. A set without `Locators` has no markers.

## Arrangement loop

The arrangement's loop region imports as the transport's loop region ([arrangement
editing](arrangement-editing.md#loop-region)). Live's published Live Object Model documentation
describes the song's loop as on or off, a start and a length, in beats. Where the set stores them
is a **hypothesis** until [corpus series 12](als-corpus.md#series-12-arrangement-loop) proves it:

| What | Where | Notes |
|---|---|---|
| On or off | `LiveSet/Transport/LoopOn@Value` | `true` or `false` **(hypothesis)**. Missing: off. |
| Start | `LiveSet/Transport/LoopStart@Value` | Beats from the start of the arrangement **(hypothesis)**. |
| Length | `LiveSet/Transport/LoopLength@Value` | Beats; the loop end is `LoopStart + LoopLength` **(hypothesis)**. |

The importer reads only these three values, and only when the set has a `Transport`. A region
with a start or length missing or not a number, a negative start or a length of 0 or less is
skipped with a warning; the set then has no loop region.

## Devices

Corpus: series 3, files `40`–`44` (Simpler, EQ Eight, and two third-party plug-ins, an effect and an
instrument, as VST2 and VST3; the plug-in files stay local, see below).

A track's device chain is `DeviceChain/DeviceChain/Devices`, devices in chain order. The main
track has the same structure. Adding an instrument to a track named after its first clip renamed
it after the device (`1-MIDI` → `1-Simpler`, later after the plug-in).

Every device has `On/Manual@Value` (the device on/off switch; turning EQ Eight off changed it
from `true` to `false`) and `UserName@Value` (empty unless renamed).

**Live's own devices** are elements named after the device type: `OriginalSimpler`, `Eq8`,
`Reverb`, `Delay`. Their parameters are nested elements with the usual `Manual` values; band 3
gain of EQ Eight is `Bands.2/ParameterA/Gain/Manual` (+3 dB stored as `3`). `LastPresetRef`
points at the default preset the device was loaded from. The importer keeps them as
placeholders, except the ones that have a Suhina counterpart: those become Suhina devices
with their parameters mapped (`crates/als/src/devices.rs`: the Utility, below, Simpler and a one-sample Sampler (below), racks as device groups (below), the
Delay and Reverb, whose element tables are in [`delay.md`](delay.md) › Import and
[`reverb.md`](reverb.md) › Import, the Saturator, in [`saturator.md`](saturator.md) › Import, Roar, in [`lion.md`](lion.md) › Import, EQ Eight, `Eq8`, in [`eq.md`](eq.md) › Import, the Drum Enhancer, `DrumBuss`, in [`drum-enhancer.md`](drum-enhancer.md) › Import, the Glue Compressor, `GlueCompressor`, in [`bus-compressor.md`](bus-compressor.md) › Import, and the MIDI effect Pitch, `MidiPitcher`, whose element
table is in [`pitch.md`](pitch.md) › Import). A MIDI track's MIDI effects come first in its
`Devices`, before the instrument.

**Plug-ins** are `PluginDevice` elements whose `PluginDesc` holds one of:

| | `VstPluginInfo` (VST2) | `Vst3PluginInfo` (VST3) |
|---|---|---|
| Name | `PlugName@Value` | `Name@Value` |
| Identity | `UniqueId@Value`: the 32-bit plug-in id as a decimal | `Uid/Fields.0`…`Fields.3`: the 16-byte class id as four signed 32-bit decimals |
| State | `Preset/VstPreset/Buffer`: hex text | `Preset/Vst3Preset/ProcessorState` and `ControllerState`: hex text |
| Location | `Path@Value`: absolute path of the `.dll` on the saving machine (**personal data**) | none |
| Other | `Version`, `NumberOfParameters`, `Category`, window position | `DeviceType` (`1` for an instrument, `2` for an effect; confirmed by series 7, `330` and `334`), window position |
| Parameters | `ParameterList`: 128 `PluginFloatParameter` slots ([Automation › Plug-in parameters](#plug-in-parameters)) | the same |

The importer keeps a VST3 `ProcessorState` as the device's state and `ControllerState` in the
`Vst3ControllerState` extension. A VST2 `Path` is kept in the `VstPath` extension, so it is
saved with the project (`.suhina` writes extensions) and goes with it when the project is shared.
A plug-in of another kind (Audio Unit, CLAP) is skipped with a warning.

The VST3 `Uid` fields, each written as eight hex digits and joined, give the class id in the
canonical text form the VST3 scanner and `moduleinfo.json` use: checked against the scanned
catalog for 21 different VST3 plug-ins across 169 Live Sets, all equal.

Plug-in state is the plug-in vendor's own format. Suhina keeps it verbatim and hands it back
to the plug-in. For VST2, `VstPreset` also says how the `Buffer` is laid out, and the importer
wraps it in the standard VST2 bank (an `.fxb` file's contents, `crates/plugins/src/vst2.rs`), which
is what the model keeps and what a VST3 version of the plug-in reads. The bank's layout follows
the VST3 SDK's `vst2persistence.h` (MIT, linked from ADR 0006), not the VST2 SDK:

| `VstPreset` child | Meaning |
|---|---|
| `Type` | `1178747752` (`FBCh`): `Buffer` is the plug-in's own chunk. `1182286443` (`FxBk`): `Buffer` is `ProgramCount` programs, each a 28-byte name and `ParameterCount` 32-bit floats |
| `ProgramCount`, `ParameterCount`, `ProgramNumber` | programs, parameters, the current program |
| `PluginVersion` | the plug-in's version number |
| `ByteOrder` | `2`: the floats of an `FxBk` buffer are little-endian (the only value seen; `1` is read as big-endian, a **hypothesis**) |
| `UniqueId` | the plug-in id again |

Checked on a real project's 14 VST2 plug-ins: every `FxBk` buffer is exactly
`ProgramCount × (28 + 4 × ParameterCount)` bytes. State the importer cannot wrap (another `Type`, a buffer of
the wrong length, an unknown `ByteOrder`, missing counts, more than 65 536 programs or
parameters) is kept unread in the `VstPresetBuffer` extension with a warning; a missing
`ByteOrder` is read as `2`. **Never commit a corpus file that contains a commercial plug-in's state.**

### Utility (`StereoGain`)

Corpus: series 6, files `110`–`135`, and two extra files at 50M and 50S. Those files were saved as a chain, each from the previous
one, not from the default, so a neighbour diff shows the step; `128` has both phase switches on.

Live's Utility is the element `StereoGain`. Parameters that can be automated hold their value in
`<Name>/Manual@Value` next to an `AutomationTarget`; the two plain elements hold it in `@Value`.

| Element | Stored | Observed | Suhina `utility` |
|---|---|---|---|
| `Gain` | linear gain | -12 dB → `0.2511886358`, +6 dB → `1.99526238`, -inf → `0`, fully up → `56.2341309` (+35 dB) | `gain` = 20·log10 of it, dB; `0` → the minimum (silence) |
| `Balance` | -1 … 1 | the knob shows 50L … 50R; typing `50L` stored `-1`, typing `100R` stopped at `1` | `balance`, the same number |
| `StereoWidth` | fraction | 0 % → `0`, 200 % → `1.99999988`, fully up → `4` (400 %) | `width`, the same number |
| `MidSideBalanceOn` | `@Value` true/false | the Width knob's Mid/Side Mode (right-click menu, not on the panel). Turning it on reset `StereoWidth` to `1` | when true: `width` = 1 and `midSide` from `MidSideBalance` |
| `MidSideBalance` | 0 … 2, linear in what the knob shows | on switching the mode on, the knob shows `0` and stores `1`; 100M `0`, 50M `0.5`, 50S `1.5`, 100S `2` | `midSide` = value − 1 (−1 only mid, +1 only side), only when `MidSideBalanceOn` is true |
| `Mono` | true/false | | `mono` |
| `BassMono` | true/false | | `bassMono` |
| `BassMonoFrequency` | Hz | 50 … 500, default 120 | `bassMonoFrequency` |
| `BassMonoAudition` | `@Value` true/false | the headphones button by the frequency; not automatable | `bassMonoListen` |
| `PhaseInvertL`, `PhaseInvertR` | true/false | `Ø L`, `Ø R`, independent | `invertLeft`, `invertRight` |
| `ChannelMode` | 0 … 3 | `0` Left, `1` Stereo (default), `2` Right, `3` Swap | `channel`: Stereo 0, Left 1, Right 2, Swap 3 (a different order) |
| `DcFilter` | true/false | | `dcFilter` |
| `Mute` | true/false | | `mute` |
| `On` | true/false | the device switch, as on every device | the model's `Device::enabled` |
| `LegacyGain`, `LegacyMode` | `0`, `false` | unchanged in every file | not mapped **(hypothesis: older sets stored gain here)** |

Still open: how Mid/Side between the ends scales mid and side in the sound (the stored value is
linear in the display; Suhina keeps one at full and turns the other down linearly), and
whether Width and Mid/Side sound like Suhina's at the same settings. Both need bounces of
`118` and of the 50M and 50S files (`120-utility-midside-mid-50M.als`, `…-50S.als`).

### Simpler and Sampler (`OriginalSimpler`, `MultiSampler`)

Observed in two sets the user made in Live 12: a Simpler in Slice mode on a 93-second loop
(`SameProjectWhat.als`) and a Sampler with one sample on a vocal track (`UK Garage 1#3.als`,
track `31-0 Lead Vocals`). Neither is committed (they hold the user's own audio). Simpler and
Sampler store the same structure; `Globals/IsSimpler@Value` tells them apart.

The samples are `Player/MultiSampleMap/SampleParts/MultiSamplePart` elements, one per zone; a
Simpler has one. Their values are plain `@Value`s. The rest of the device are automatable values
in `<path>/Manual@Value`. A Sampler with more than one zone stays a placeholder with a warning
(several samples wait for the sampler's zones, #739). Everything else becomes Suhina's `sampler`
(`crates/als/src/devices.rs`), named after the Live device unless the user renamed it.

| Element (under the part) | Observed | Suhina `sampler` |
|---|---|---|
| `SampleRef/FileRef/RelativePath`, `Path` | relative to the set, and absolute | the sample file and its absolute path, found as audio clips' files are |
| `SampleRef/DefaultDuration`, `DefaultSampleRate` | frames, Hz | to turn frames and seconds into fractions of the file |
| `SampleStart`, `SampleEnd` | frames, the end inclusive: a 0.2 s region `6398104` … `6407909` of an 11 452 800-frame file | the region `start` … `end`, with Simpler's start and length below |
| `RootKey` | `73` on the vocal, `60` on the loop | `root` |
| `Detune` | cents | added to `cents` |
| `Volume` | linear: `1.58489585` (+4 dB) | added to `gain` in dB |
| `Panorama` | -1 … 1 | added to `pan` |
| `KeyRange/Min`, `Max`; `VelocityRange/Min`, `Max` | 0 … 127; 1 … 127 | `key_low`, `key_high`; `velocity_low`, `velocity_high` as fractions of 127 |
| `SampleWarpProperties/IsWarped`, `WarpMode` | `false`; `4` | `warp`; the mode by the clips' codes ([Warp modes](#warp-modes)) into `warp_mode`, whose choices are in `StretchMode`'s order; an unknown code keeps the default with a warning. The modes' settings are not read: the sampler has none |
| `SlicingStyle` | `0` | `slice_by`: Transient, Beat, Region, Manual in the same order **(hypothesis beyond 0)** |
| `SlicingThreshold` | `100` with Sensitivity at 100 % | `sensitivity` = value / 100 |
| `SlicingRegions` | `8` | `slice_regions` |
| `SlicingBeatGrid` | `4` | not mapped yet (warning when slicing by Beat) |
| `ManualSlicePoints/SlicePoint@TimeInSeconds` | seconds in the file | Manual slicing's boundaries, as fractions of the file |
| `SlicePoints/SlicePoint` | every onset Live found (440 on the loop, each with `Rank` and `NormalizedEnergy`) | not read: Suhina finds its own |

| Element (under the device) | Observed | Suhina `sampler` |
|---|---|---|
| `Globals/PlaybackMode@Value` | `2` with Slice shown; `0` on the Sampler | `0` Classic: `playback` Gate, or Loop with `LoopOn`; `1` One-Shot: `playback` One shot (Gate with `SustainMode` 1); `2` Slicing: `mode` Slice |
| `Player/LoopModulators/SampleStart`, `SampleLength` | fractions of the region: `0`, `1` | moves `start` and `end` within the region |
| `Player/LoopModulators/LoopOn`, `LoopLength` | `false`, `1` | `loop_start` = `end` less `LoopLength` of the played length, `loop_end` = `end` |
| `Player/Reverse` | true/false | `reverse` |
| `Pitch/TransposeKey`, `TransposeFine` | semitones, cents | `pitch`, `cents` |
| `VolumeAndPan/Volume` | dB: `-12` | `gain` (with the zone's volume), -60 … 12; a zone at zero is -60, the sampler's silence |
| `VolumeAndPan/Panorama` | -1 … 1 | `pan` (with the zone's) |
| `VolumeAndPan/VolumeVelScale` | `0.35` on the Simpler, `0` on the Sampler | `velocity` |
| `VolumeAndPan/Envelope/AttackTime`, `DecayTime`, `ReleaseTime`; `SustainLevel` | ms: `0.1`, `600`, `50`; `1` | `attack`, `decay`, `release` in seconds; `sustain` |
| `VolumeAndPan/OneShotEnvelope/FadeInTime`, `FadeOutTime`; `SustainMode` | ms: `0.1`; `0` with Trigger lit | One-Shot's `fade_in`, `fade_out` in ms; `SustainMode` 0 Trigger, 1 Gate: Slicing's `slice_release` Play to end or Release on key up |
| `SimplerSlicing/PlaybackMode@Value` | `0` with Mono shown | `slice_overlap`: Mono, Poly, Through **(hypothesis beyond 0)** |
| `Filter/IsOn`; `Filter/Slot/Value/SimplerFilter/Type` | `true`; `0` | off: `filter` Off. Type 0 Low-pass, 1 High-pass, 2 Band-pass, 3 Notch become `filter` 1 … 4 **(hypothesis beyond 0)**; 4 Morph a low-pass with a warning. A low-pass at 20 kHz or above with no envelope is no filter: `filter` Off |
| `SimplerFilter/Freq`, `Res`, `Slope` | Hz: `22000`; `0`, `0.09`; `true` | `cutoff` (20 … 20 000); `resonance` = 0.707 · 14.14^Res (no resonance at 0, about 10 at 1); `filter_slope` 24 dB when true |
| `SimplerFilter/Envelope/IsOn`, `Amount`, the times and sustain | semitones, ms | `filter_env` = Amount / 12 octaves; `filter_attack`, `filter_decay`, `filter_sustain`, `filter_release` |
| `Pitch/Envelope/IsOn`; `…/SimplerPitchEnvelope/Amount`, `AttackTime`, `DecayTime` | `true`, `0`, ms | when on: `pitch_env` semitones, `pitch_attack`, `pitch_decay` |
| `Lfo/IsOn` | `true` on an untouched Simpler, with every amount below at `0` | the LFO is read when it is on and an amount is above 0 or automated; otherwise it does nothing and is left out without a warning |
| `Pitch/PitchLfoAmount` | `0` … `1`; its semitones are not measured | not mapped yet (warning when above 0) |
| `SimplerFilter/ModByLfo` | `0` … `24` | `lfo_filter` = value / 12 octaves, semitones as the envelope's `Amount` **(hypothesis)**; a low-pass it moves is kept as a filter |
| `VolumeAndPan/VolumeLfoAmount`, `PanoramaLfoAmount` | `0` … `1` | `lfo_volume`, `lfo_pan` **(hypothesis: the same depth)** |
| `Lfo/Slot/Value/SimplerLfo/Type` | `0` … `5` | `lfo_shape`: Sine, Square, Triangle, Saw down, Saw up, Random, read off the automation lane and the menu in Live 12.4.7 |
| `SimplerLfo/RateType`, `Frequency` | `0` Hz, `1` synced; `0.01` … `30` Hz | `lfo_rate_mode`; `lfo_rate`, at most 20 Hz (warning above) |
| `SimplerLfo/BeatRate` | `0` … `21`, `4` untouched | `lfo_rate_mode` and `lfo_division`, shortest first: 1/64, 1/48, 1/32, 1/24, 1/16, 1/12, 1/8, 1/6, 3/16, 1/4, 5/16, 1/3, 3/8, 1/2, 3/4, then 1, 1.5, 2, 3, 4, 6, 8 bars. `0` … `20` were read off the automation lane in Live 12.4.7, `21` continues the list **(hypothesis)**; 6 and 8 bars are 4 bars, the sampler's longest, with a warning |
| `SimplerLfo/Attack`, `FrequencyKeyScale`, `Retrigger` | ms: `0.1` … `20000`; `0` … `1`; `true` | not mapped yet (warning when the attack is above 1 ms, the scale above 0, the LFO retriggered): Suhina's LFO runs free, one for all voices |
| `SimplerLfo/Offset` | `0` … `360` | not read: it is where a retriggered LFO starts |
| `AuxLfos.0/IsOn`, `AuxLfos.1/IsOn` | `false` on the Simpler | not mapped yet (warning when on) |
| `Globals/NumVoices@Value` | `5` with 6 voices shown | an index into 1, 2, 3, 4, 5, 6, 8, 10, 12, 14, 16, 20, 24, 32: `poly`; one voice is `voice_mode` Mono **(hypothesis beyond 5)** |
| `Globals/RetriggerMode@Value` | `true` | `retrigger` |
| `Globals/PortamentoMode`, `PortamentoTime` | `0`; ms | above 0: `glide` in seconds |

Still open: Slicing's first note (Suhina uses the part's `RootKey`; whether Live starts slices at
another key needs a set with a MIDI clip playing them), the Beat grid's values, the LFO's pitch
amount and the hypotheses in its rows,
and which of the stored onsets Live plays at a sensitivity (on the loop, at 100 % Live drew about
50 of its 440).

### Audio Effect Rack and Instrument Rack (`AudioEffectGroupDevice`, `InstrumentGroupDevice`)

Observed in the user's own 196 Live 12 sets (none committed): 419 Audio Effect Racks (270 with
one chain, 97 with two, the rest more), 87 Instrument Racks and 168 Drum Racks. A rack becomes a
Suhina device group ([device groups](device-groups.md)), each chain a branch; a Drum Rack maps
onto a drum kit ([drum kit](drum-kit.md)) once #101 maps its chains. Every one of the 194 sets that open imports, with
506 groups among them.

A rack's chains are `Branches/AudioEffectBranch` (effect rack) or `Branches/InstrumentBranch`;
a chain's devices are `DeviceChain/AudioToAudioDeviceChain/Devices` or
`DeviceChain/MidiToAudioDeviceChain/Devices`, read like a track's chain (plug-ins with their
state, Simpler, Reverb, racks inside racks).

| Element | Observed | Suhina |
|---|---|---|
| `On/Manual` | true/false | the group's `enabled` |
| `UserName` | empty unless renamed | the group's name; empty: "Audio Effect Rack" or "Instrument Rack" |
| chain `Name/UserName`, `Name/EffectiveName` | the effective name lists the chain's devices: `FabFilter Saturn 2 \| OTT \| Auto-Tune Pro \| …` | the branch's name (the user's name first); neither: `Chain N` |
| chain `MixerDevice/Volume/Manual` | linear gain, as a track's: `1` (3 644 chains), `0.5011872053` (−6 dB), `0.2511886358` (−12 dB); range `0.000316` … `1.995` | the branch's `volume`; a negative value keeps unity |
| chain `MixerDevice/Panorama/Manual` | -1 … 1: `-0.390625`, `0.390625` | the branch's `pan`, clamped |
| chain `MixerDevice/Speaker/Manual` | `false` on a muted chain | the branch's `mute` = not `Speaker` |
| chain `IsSoloed@Value` | `true` on a soloed chain | the branch's `solo` |
| chain `ZoneSettings/KeyRange`, `VelocityRange` (Instrument Rack) | `0` … `127`, `1` … `127` in the sets seen | the branch's `key_low`, `key_high`, `velocity_low` and `velocity_high` ([drum kit](drum-kit.md)); the mapping is #101's |
| `MacroControls.0` … `.15/Manual` | 0 … 127: `71`, `63.5` | the first eight are `macro.1` … `macro.8` = value / 127; a later one moved or named gives a warning |
| `MacroDisplayNames.0` … `.15@Value` | `Macro 1` … by default, `PUNCH`, `BODY` | the first eight macros' names |

Limits, each with a warning: more than 16 chains keeps the first 16, a rack nested deeper than
four groups is a placeholder, and a channel keeps its first 512 devices counted at every depth.

Still open: where Live stores which parameters a macro moves. The macro elements hold only their
value, range and automation target, and no element in the sets names a macro by index except a
plug-in's `PowerMacroControlIndex` (the device switch, `-1` when unmapped), so the mappings are
not imported. A set with one macro mapped to one known parameter would show it. Also open: the
chain selector (`BranchSelectorRange`, `0` … `0` in every chain seen).

### MIDI effects

Not from the corpus series but from three measurements of Live 12.4.6 kept in the device-specs
repository (`measurements/`):

- **A parameter dump.** Every MIDI effect was loaded fresh, and each parameter's name, range,
  default and choices were read through Live's API (`dump-midi-12.4.6.json`).
- **The set Live saved from it** (`populate-midi-12.4.6.als`): one MIDI track per device. It
  gives the element names and every stored element of a fresh device.
- **A calibration set.** A generated set holds one track per parameter element, with only that
  element's stored value changed from the default. Live opened it, and the API reported which
  parameter moved and to what (`als-map-12.4.6.json`). Every parameter element of the eight
  devices matched exactly one API parameter, with no element and no parameter left over.

The device is an element in the track's `Devices`, before the instrument, as on every device:
`On/Manual@Value` is the device switch and `UserName@Value` the name the user gave it.
Every parameter is stored in `<Element>/Manual@Value`. Unless the table says otherwise, the
stored number is the one the API shows: a choice (marked *index*) is stored as its position in
the list, from 0, and a switch as `true`/`false`. A stored number with a fraction is cut towards
zero when Live loads it, for every parameter in whole steps (−51.2 semitones reads as −51, a
Lowest of 88.9 as 88).

| Device | Element | Parameter elements and the ranges stored | Stored differently from the API |
|---|---|---|---|
| Arpeggiator | `MidiArpeggiator` | `Mode` (Style, index 0 – 17), `PatternOffset` (−8 – 8), `RepeatCount` (0 – 16, 0 = endless), `SyncState`, `SyncedRate` (index 0 – 13), `Groove` (index 0 – 3), `FreeRate`, `Gate` (% 1 – 200), `Retrigger` (index 0 – 2), `RetriggerInterval` (index 0 – 14), `Hold`, `TransposeMode` (index 0 – 35, 0 = Chromatic), `TransposeKey` (0 – 11 from C), `TransposeSteps` (0 – 8), `TransposeDistance` (semitones −24 – 24), `VelocitySwitch`, `RetriggerVelocity`, `VelocityDecay`, `VelocityTarget` (0 – 127), `UseCurrentScale` | `FreeRate` and `VelocityDecay` in milliseconds as displayed; the API takes 0 – 1 along a curve |
| CC Control | `MidiCcControl` | `ModWheel` (0 – 127), `PitchBend` (−64 – 64), `Pressure` (0 – 127), `CustomBoolValue`, `CustomFloatValues.0` … `.11` (0 – 127) | none. Also stored: each custom control's name (`CustomBoolName`, `CustomFloatNames.n`) and the controller it sends (`CustomBoolTarget`, `CustomFloatTargets.n`); whether a target is the CC number or a position in the list is not known yet |
| Chord | `MidiChord` | per note n = 1 … 6: `Shiftn` (semitones −36 – 36), `ShiftScaleDegreesn` (−36 – 36), `Velocityn` (a factor 0.01 – 2), `Chancen` (0 – 1); then `Strum`, `StrumTension` and `StrumCrescendo` (% −100 – 100), `UseCurrentScale` | `Strum` in milliseconds (−400 – 400) = sign(x)·x² of the API's −20 – 20. Also stored: the two right-click options, `PlayDuplicateNotesWhenStrumming` and `SendPerNoteEventsToGeneratedNotes` |
| Note Length | `MidiNoteLength` | `Mode` (Trigger Source, a switch), `Latch`, `SyncState`, `SyncedLength` (index 0 – 9), `TimeLength`, `Gate` (% 1 – 200), `Balance` (Release Velocity, % 0 – 100), `DecayTime`, `DecayKeyScale` (−1 – 1) | `TimeLength` and `DecayTime` in milliseconds (10 – 60000); the API takes 0 – 1 along a curve |
| Pitch | `MidiPitcher` | see [`pitch.md`](pitch.md) › Import | none |
| Random | `MidiRandom` | `Chance` (0 – 1), `Choices` (1 – 24), `Scale` (Interval, 1 – 24), `Sign` (index 0 – 2), `Alternate` (Mode: `false` random, `true` alternate), `UseCurrentScale` | none |
| Scale | `MidiScale` | `Base` (0 – 11 from C), `InternalScale` (index 0 – 35, 0 = the user's own grid), `UseCurrentScale`, `Transpose` (semitones −36 – 36), `Fold`, `Lowest` (0 – 127), `Range` (0 – 128), `Mapping.0` … `.11` (−1 – 12, the grid) | none |
| Velocity | `MidiVelocity` | `Drive` (−1 – 1), `Compand` (−1 – 1), `Random` (0 – 64), `Mode` (index 0 – 2), `Operation` (index 0 – 2), `MaxOut` (Out Hi, 0 – 127), `MinOut` (Out Low, 0 – 127), `Range` (0 – 127), `Lowest` (0 – 127) | none |

Several devices also store view positions that are not part of the device (`…ScrollPos…`,
`…RelativePosition`), and Arpeggiator stores four `…CompatibilityMode` switches, all `false` in
a fresh device **(hypothesis: `true` in sets from older versions, to keep their behaviour)**.
Sets saved before Live 12 are not observed: Arpeggiator's transposition and Random's mode were
stored differently then.

Only Pitch has a Suhina device; the importer maps it and keeps the other seven as placeholders
([device import](device-import.md)), which pass notes on unchanged. Not observed yet: the MIDI
Effect Rack, and a Max MIDI effect (series 8, file `406`).

## Automation

Corpus: series 7, files `300`–`314` ([arrangement automation](als-corpus.md#arrangement-automation-300315)),
saved with **Live 12.1** on Windows, each with a bounce of the first four bars; a contributor's own
Live 12.1 project (25 envelopes on 12 tracks, not committed) for rack macros; files `330`–`339`
([plug-in and sampler automation](als-corpus.md#plug-in-and-sampler-automation-330339)) for
plug-in parameters (a VST3 and a VST2 effect, a VST3 instrument), Simpler and Sampler. The
bounces were compared with the previous file's, in level per channel every quarter second.

### Envelopes

A track's envelopes are `AutomationEnvelopes/Envelopes/AutomationEnvelope`, on the track element
itself (`AudioTrack`, `MidiTrack`, `ReturnTrack`, `GroupTrack`, `MainTrack`), not under its
`DeviceChain`. Each envelope names its parameter by id:
`EnvelopeTarget/PointeeId@Value` equals the `AutomationTarget@Id` beside that parameter's
`Manual`, wherever the parameter is: the track's mixer, a device in its chain, a rack's macros.
The main track's tempo and time signature are found the same way ([Transport](#transport)).
Return and group tracks are read like an audio track **(hypothesis: no corpus file automates
one yet)**.

| Edit | What the file holds |
|---|---|
| First points on a parameter (`301`, `304`) | a new `AutomationEnvelope` for it |
| More points (`302`) | more events in it |
| Clearing the lane (`314`) | the whole `AutomationEnvelope` removed, not left empty |
| Removing the tempo's points (`312`) | only the default event left: the main track's tempo and time signature always keep their envelope |

### Events

An envelope's points are the children of `Automation/Events`, in time order; for two on one time,
the file's order is the order they play in. Each has `Time` (beats) and `Value`; the `Id`s are
not in order and not stable (a moved or curved point gets a new one). The first is the
**default event** at `Time="-63072000"`: it held the first point's value in every file. The
element names the kind of parameter:

| Element | Parameters (corpus) | `Value` |
|---|---|---|
| `FloatEvent` | volume, pan, send, Utility's gain, tempo, plug-in parameters, Simpler's and Sampler's volume | a number, in the parameter's own stored unit (as its `Manual`) |
| `BoolEvent` | the track's `Speaker`, Utility's `Mono` | `true` / `false` |
| `EnumEvent` | Utility's `ChannelMode`, the time signature | the choice's index, as its `Manual` |

**A jump is two events on one time**: the value before, then the value after (`305`, `308`,
`309`). The lane's editor makes such pairs for a switch or a choice; Live wrote them in the order
they were placed. A point placed off the grid keeps an exact fraction of a beat
(`Time="7.991973131035631"`, from a stray drag): times are not rounded.

### Curves

A `FloatEvent` can carry `CurveControl1X`, `CurveControl1Y`, `CurveControl2X` and
`CurveControl2Y`. They belong to the event that **starts** the segment (`303`: bending the line
between 1.1.1 and 3.1.1 changed only the event at 1.1.1). Without them the segment is straight.

`303` holds (0.1015625, 0.6953125) and (0.3046875, 0.8984375): multiples of 1/128, and the second
is the first's mirror (1 − y1, 1 − x1), as Suhina's own bend makes them (`Curve::bend`,
[automation.md](automation.md)). Read as a cubic Bezier from (0, 0) to (1, 1) in (share of the
segment's time, share of the way in the fader's position), the curve matches the bounce within
0.01 of the way at all 16 quarter seconds of the segment. So these four numbers are
`automation::Curve`'s x1, y1, x2, y2, unchanged.

### How a lane plays (from the bounces)

- **Volume** moves evenly along the volume fader, not in decibels: from −12 dB to the bottom
  (`302`) the bounce is −14.7, −20.9, −33.1 and −52.6 dB at 1/8, 3/8, 5/8 and 7/8 of the
  segment, where Suhina's fader law gives −14.7, −20.9, −33.5 and −54.0 ([automation.md](automation.md)
  › The volume fader). Between 0 and −12 dB the law is even in decibels, and so is the bounce
  (`301`, `310`).
- **The bottom** of a volume or send lane is stored as `0.0003162277571` (−70 dB) and plays as
  silence (`302`). Suhina's fader law places such a level at the bottom, but a lane holding it
  after its last point plays it at −70 dB, so the importer writes the bottom as `0`.
- **Pan** moves evenly in its value, −1 to 1 (`304`). The bounce matches a constant-power law,
  left √2·cos((p + 1)·π/4) and right √2·sin((p + 1)·π/4), unity in the middle, within 0.05 dB.
- **Utility's gain** moved evenly in decibels from 0 to −12 dB (`307`).
- **Switches and choices** step at the event (`305`, `308`, `309`). Turning the track off and on
  has a short ramp, about 1.5 ms off and 0.3 ms on, and silences the track's sends too (`306`).
- **The default event** gives the value before the first point, and the last point's value holds
  after it.

### Plug-in parameters

A `PluginDevice`'s parameters are `ParameterList/PluginFloatParameter` elements, **128 slots**
whatever the plug-in has (`330`, `332`, `334`). Each holds:

| Element | Meaning |
|---|---|
| `ParameterName@Value` | the plug-in's name for it; VST2 names are cut short ("InvertRightChanne(Basic", `332`), so a name is not an identity |
| `ParameterId@Value` | **the plug-in's own parameter id**: VST3's parameter id (kHs Gain's Gain `1`, its mode `414`; Vital's Oscillator 1 Level `50797`), VST2's parameter index (MUtility's Volume `0`, Gain `1`, Panorama `2` …); `-1` for an unused slot |
| `VisualIndex@Value` | the slot's place in the device's list; `1073741823` for an unused slot |
| `ParameterValue/Manual@Value` | the value, in the unit below; an unused slot holds `0.1234567687` |
| `ParameterValue/MidiControllerRange/Min`, `Max` | the range of `Manual` and of the events |
| `ParameterValue/AutomationTarget@Id` | the id an envelope names, as for every other parameter |
| `LastInternalRange/First`, `Last` | `0` and `1` in every file seen |

The envelope is found as every other one ([Envelopes](#envelopes)): `FloatEvent`s on the
parameter's `AutomationTarget`. Its `Value`s are in the unit of `Manual`, which differs by format:

| Format | Stored value | Corpus |
|---|---|---|
| VST3 | the plug-in's **plain** value, in `MidiControllerRange` | kHs Gain: linear gain `0.0316227749`–`31.622776` (±30 dB), points `1` → `0.2511886358` (0 → −12 dB, `331`); Vital: `0`–`1`, points `0.7071067691` → `0.5` (`335`) |
| VST2 | the **normalized** value, `0`–`1` | MUtility's Gain: `0.5` → `0.1000000015` (`333`) |

What Live shows on a point is the plug-in's own text for the value, not the stored number: Vital's
points read "0.50" and "0.25" while the file holds 0.7071 and 0.5 (Vital shows the square).

**Between points the value moves evenly in the normalized 0–1 value**, not in the stored one:
kHs Gain's bounce falls evenly in decibels, −0.75 dB every quarter second (`331`), which its
normalized scale is and its linear gain is not; Vital's falls as the square of a value moving
evenly (`335`, −2.9 dB halfway, −6.02 dB at the end); MUtility's evenly in decibels (`333`). For a
VST2 parameter and a VST3 parameter whose range is `0`–`1` the two are the same. The plug-in's
own state (`ProcessorState`) also changes when a point moves the value it was saved with (`331`).

Simpler's and Sampler's parameters are stored like Live's other devices: their `Volume` (in
`VolumeAndPan` in `OriginalSimpler`, in `MultiSampler`) holds decibels, `Manual` `-12`,
`MidiControllerRange` `-36`–`36`, and the envelope's events `-12` → `-24` (`337`, `339`). Both
bounces fall evenly in decibels.

Not seen yet: a curved segment on a plug-in parameter, a plug-in parameter with steps, an
instrument plug-in as VST2, CLAP (Live 12.1 does not load it), and whether a parameter Live
did not list (beyond the 128 slots) can be automated at all.

### A fader moved over its automation

Moving a fader by hand over its automation (`312`) greys the lane and lights Re-Enable
Automation, and the bounce follows the fader. The file keeps none of it: the fader's value goes
into `Manual` (`0.7079458237`, −3 dB) and the envelope is unchanged. Opened again, the lane plays
(seen twice), and clicking Re-Enable Automation (`313`) changed nothing in the file. **A
parameter with an envelope plays the envelope; its `Manual` counts only when the envelope is
cleared** (`314`: the bounce takes the −3 dB).

### Suhina

The importer reads envelopes into lanes ([automation.md](automation.md)), every lane enabled. A
parameter's `Manual` stays its value as today, which is the value a lane turned off keeps.

| Envelope target | Lane | Values |
|---|---|---|
| Mixer `Volume` (any track, the main track) | the channel's `volume` | linear gain, as is, up to +6 dB; the bottom (−70 dB or less) as `0`, silence; a negative one left out |
| Mixer `Pan` | `pan` | as is |
| Mixer `Speaker` | `mute` | `false` → 1, `true` → 0; a step |
| A parameter of a mapped effect or MIDI effect (the [Devices](#devices) tables: Utility, Reverb, Delay, Saturator, Roar, Drum Enhancer, Glue Compressor, EQ Eight, EQ Three, Multiband Dynamics, Pitch) | that device's lane for the Suhina parameter | each point converted as the parameter's `Manual` is (Utility's `Gain` to dB, `ChannelMode`'s index to Suhina's order) |
| A rack's `MacroControls.0` … `.7` | the device group's `macro.1` … `macro.8` | value / 127, as the macros' values |
| A parameter of Simpler or a one-sample Sampler (the [Simpler and Sampler](#simpler-and-sampler-originalsimpler-multisampler) table) | the sampler's lane for the Suhina parameter | each point converted as the parameter's `Manual` is (`Volume` with the zone's volume added). Only `Volume` was observed automated |
| A VST2 plug-in's parameter | the plug-in device's lane named by its `ParameterId` | as is, held to 0–1 |
| A VST3 plug-in's parameter whose `MidiControllerRange` is `0`–`1` | the same | as is, held to 0–1 |
| Tempo, time signature | the [tempo map](tempo-map.md) | as above |

Curves become the point's `automation::Curve` as they are; a point without them is straight.
The default event is left out when other events follow (the lane holds its first point's value
before it anyway); an envelope with only the default event gives no lane.

Not read, each named in one warning per track: a send's envelope (Suhina has no send lanes yet),
a device's `On` (no lane for a device's switch), a parameter of a device kept as a placeholder
or not mapped, a parameter of Simpler or Sampler that moves several of the sampler's at once (the
loop switch) or is not mapped, two of their parameters that act on each other (below), a rack chain's volume, pan or switch, a macro after the eighth, and
these parameters of a plug-in, by the names the file has for the plug-in and the parameter:

- **a VST3 parameter in another range than `0`–`1`.** Its points are the plug-in's plain value, and
  Suhina's lanes hold the normalized one. How the two relate is the plug-in's own
  (`IEditController::plainParamToNormalized`), not in the file: kHs Gain's linear gain is even in
  decibels, and nothing beside its range says so. A guess would play wrong values, so there is no
  lane until the plug-in itself can be asked. In a contributor's own projects (copies counted, not
  committed) 122 of 218 automated plug-in parameters are of this kind, most of them by one maker;
- one with no `ParameterId` (`-1`), and a second slot with an id that already has a lane;
- one after the first 65,536 of a device that have a lane: the session reads the marks of that many
  (below), and a lane without its mark could play on the wrong plug-in's parameter.

A plug-in device with such lanes keeps their parameters' ids and names (extension `als`
`ParameterIds`, a line of id, tab, name, tab and a mark of the lane imported each: its
`AutomationLane::fingerprint` in hex, from its points' beats, values and curves;
a straight segment counts as `Curve::STRAIGHT`, which a saved project reads back), since the ids
are that plug-in's. When another one stands in for it (a VST3 version of a VST2 plug-in,
[ADR 0006](../decisions/0006-plug-in-hosting.md) decision 8), an imported lane is played on it
only if it lists a parameter of the same id and name (letters and digits, in any case; a name of
eight characters or more, spaces and punctuation counted, may be cut off). The others are kept,
not sent, and named in a notice (`unmatched_parameters` in `crates/session/src/rack/catalog.rs`).
What is held back is the imported lane, not the parameter: the parameter's set value plays in
its place, a value set by hand is sent, and a lane drawn or edited in Suhina no longer has the
mark, so it plays. An undo that brings the imported lane back brings its mark back with it. The
lists are compared again each time the plug-in lists its parameters (as it starts, and later for
its generated panel), so a plug-in that lists them only later plays the lanes it matches from
then on, and the notice follows the result, naming only lanes that are still the ones imported; an
offline render compares them with the list the plug-in gives once it has started, and asks once
more when that is empty. Inserting empty time (`range.insertTime`) moves the imported lanes with
the song and renews their marks, so they stay held. A line without a mark (a project saved before
it was kept) holds back any lane of its parameter. A device with more than 65,536 such lines (a project saved by
an import that had no limit, or edited by hand) is not checked past them: all its lanes wait while
another plug-in stands in, and the notice says so. MUtility's VST3 version lists its
Volume and Gain under the VST2 one's indices, `0` and `1`, and names.

Simpler's and Sampler's filter is read as a filter while its switch, type, frequency, resonance,
slope, envelope amount or LFO amount is automated, where an open or switched-off one is otherwise no
filter at all. Its LFO is read while one of its amounts is automated, where one with every amount at
zero is otherwise left out.

Each point of a Simpler or Sampler lane is converted with the device's other values as stored. That
is right only while two automated parameters act apart, so two that act on each other get no lanes
and are named in the warning: two that move one of the sampler's parameters (the filter's switch and
its type both set `filter`), or one that changes what the other converts to (the region's
`SampleStart` and `SampleLength` together make its `end`; the switch of the filter's envelope, the
glide or the loop takes away what its amount, time or length sets). The importer finds such pairs by
reading the device with both at test values and comparing that with each alone
(`devices::interacting`). To bound this pairwise work, it checks at most 32 automated parameters on
one sample player (about a second on a desktop, at 2 ms a pair). The count is the sample player's automation targets that have both a `Manual`
value and a non-empty envelope; it includes targets the sampler mapping does not read. At 32 or
fewer, pairs are still probed. Above 32, pair probing is skipped and every one of those lanes stays
in the import warning.

An event whose `Time` or `Value`
is not a number, or of another kind, is left out with a warning; a curve whose numbers are not
all there or lie outside what `automation::Curve` keeps is straight. At most 100 000 events are
read from one envelope, 1 000 000 from all of one track's envelopes together (the rest are left
out with a warning), and 65 536 points kept in one lane.

Each point of a device's lane goes through the same reading as the device's own value
(`devices::automated` reads the device again with that one stored value in place), so a lane and
its device's value never disagree. Which Suhina parameter an envelope drives is found the same way,
with fixed test values rather than the envelope's own (a constant envelope at a limit converts
alike), and a parameter that drives none of the device's parameters (Utility's Mid/Side value
while its mode is off) is named in the warning. A point the device cannot read warns as the
same stored value would (Utility's `ChannelMode` at 99 plays as stereo), once for the track
however many points hold it.

One stored value can drive two parameters: EQ Eight's filter type is a band's Type and, for a cut,
its Slope ([eq.md](eq.md) › Import). The Type gets the lane. Where the envelope's cuts are all of
one steepness, the Slope needs none: it is the band's already, or is set to it when the band is no
cut by itself. Otherwise the Slope gets a lane of its own, with a point for each cut (file 315).
A Simpler or Sampler value that drives several of the sampler's parameters gets no lane instead
(above).

Still open: clip envelopes (series 7, `320`–`323`), a MIDI clip's controller envelopes, an
automated group or return track, and an automated main pan or mute.

## Noise: ignore when importing or diffing

These change without any musical edit:

- `LiveSet/NoteAlgorithms`: state of the MIDI tools; renumbered on every save.
- Everything named `ViewState*`, `SequencerNavigator`, `ScrollerTimePreserver`, `TimeSelection`,
  `ClientSize`, `ScrollerPos`, `CurrentZoom`, `HighlightedTrackIndex`, `Selected*`,
  `IsContentSelectedInDocument`, `LastSelected*`: view and selection state.
- `ColorSequenceIndex`, `AutoColorPicker*/NextColorIndex`: automatic color assignment.
- `TakeId` on clips.
- `Transport/CurrentTime`: the play position.
- `NamedRemoteableKeyMidi@Id`: renumbered when a set is opened again (`313`).
- `Recorder/TakeCounter`, `AutomationMode` (the arrangement's automation arm): counters and
  transport state.

## Open questions (next corpus files)

- Note probability; MIDI CC and pitch-bend envelopes.
- Audio clip fades: where a set stores an arrangement clip's fade-in and fade-out, their unit
  and curve. The model has them (`Clip::fade_in`, `Clip::fade_out`, in beats, and their shapes
  and curves `Clip::fade_in_curve`, `Clip::fade_out_curve`); the importer leaves them at 0
  (linear, unbent) until [corpus series 9](als-corpus.md#series-9-audio-fades) shows the format.
- Return tracks added or removed; sends routed pre-fader; track output to another track.
- Time-signature changes over time: the reading above is a hypothesis until a corpus file
  records one. How Live steps a tempo ramp (`311` lands 7–9 ms later than a smooth one).
- Automation still open: see [Automation](#automation) › Suhina.
- CLAP plug-ins, Audio Units, racks.
- Max for Live devices: how the set refers to the `.amxd` file, what Collect All and Save does
  with it, where parameter values are stored ([corpus series 8](als-corpus.md#series-8-max-devices)).
- Locators: where they are stored and what else a locator carries ([corpus series 11](als-corpus.md#series-11-locators)).
- The arrangement loop: where the set stores it and in which unit ([corpus series 12](als-corpus.md#series-12-arrangement-loop)).
- Sets saved by older Live versions.
