---
description: The layout of Suhina's own project file (.suhina), field by field, with what a reader accepts
read_when: .suhina layout, markers in the file, project file fields, clip id, lane id, scene id, next_id, file without ids, writing a project file by hand or from an agent, format version, version history, newer file refused, base64 state, muted note, note flags, velocity range, note expression curves, clip scale, default_scale, scale root and mode, hidden plug-in parameters
type: spec
status: current
last_verified: 2026-12-31
covers:
  - crates/project-file/src/lib.rs
  - crates/model/src/ids.rs
---

# The .suhina project file

Suhina's own project file ([ADR 0010](../decisions/0010-project-files.md)), version 37 (the last
row of *Versions* below; `VERSION` in `crates/project-file/src/lib.rs`). It is
UTF-8 JSON, written pretty-printed. Its parts mirror the project model
([ADR 0001](../decisions/0001-daw-neutral-model.md)); this lists them and what a reader accepts.

```json
{
  "format": "suhina",
  "version": 37,
  "project": {
    "transport": { "tempo_bpm": 120.0, "time_signature": [4, 4] },
    "tracks": [ … ], "channels": [ … ], "contents": [ … ],
    "arrangement": { "lanes": [ … ], "markers": [ … ], "takes": [ … ] },
    "launcher": { "scenes": [ … ], "columns": [ … ] },
    "next_id": 12
  }
}
```

## Rules

- `format` is `"suhina"` and `version` a whole number from 1 to the newest the reader knows (the
  last row of *Versions*). Anything else is refused, and the message names the format the file gave or the newest version
  the reader knows. A writer always writes the newest version (*Versions* below). Files saved
  before 2026-10-13 named another format and are not read
  ([ADR 0010](../decisions/0010-project-files.md) decision 12).
- Ids are whole numbers that fit 32 bits. Numbers are finite (a writer writes 0 for one that is
  not). A list or an optional field may be left out or `null`.
- Binary data (`state`, extension `data`) is standard base64.
- Arrangement lanes, clips (on the arrangement and in slots) and scenes have an `id`, a whole
  number from 1 to 4294967294, that stays the same when the object is moved or edited
  ([ADR 0025](../decisions/0025-object-identity.md)). The three kinds take their ids from one
  counter, the project's `next_id`: no two of them share a value, and a value once used is never
  given again, not even the id of an object that was deleted. Two objects with the same `id` are
  refused, whether of one kind or of two (a clip with a lane's id), as are `id` 0, the largest
  32-bit value and anything that is not such a number.
- An object without an `id` (a file written before ids, or an object added by hand) gets one when
  the file is read: the next values of the counter, in document order — each arrangement lane and
  then its clips, lane by lane; then the scenes; then the slots' clips, column by column. The same
  file therefore always reads with the same ids. A `next_id` that is missing or not above every
  `id` in the file is moved past them; one beyond 32 bits is refused, and so is a file whose
  counter runs out before every object has an id. Writing ids always, so a reader never derives
  them, is the version after 3 ([ADR 0026](../decisions/0026-project-folder-and-package.md) › 10).
- Markers, automation points, tempo changes and notes have ids only while the project is open,
  and the file holds none: nothing refers to one of them across a save
  ([ADR 0025](../decisions/0025-object-identity.md) › Decided since). A reader gives them new
  ones and ignores an `id` a file has on one.
- `extensions` (on the project, a track, channel, device, content or clip) is a list of
  `{ "format", "key", "data" }`: what an importer kept from its format; it is left out when empty.
- The project must hold together as an imported one must: ids unique, every reference resolves,
  fades fit their clip. A file that does not is refused, naming the first problems.
- Projects and backups are limited to 512 MiB of UTF-8 JSON, including base64 data and
  indentation. Both reading and writing enforce the limit. An oversized save leaves the
  previous file intact.

## Versions

The version rises with every change to what a file holds, additions included, and every file is
written as the newest ([ADR 0010](../decisions/0010-project-files.md) › Amendment: format
versions). A reader refuses a newer file, so an older Suhina never opens one and drops what it
does not know when it saves. Every older version is still read, with one exception: a start,
scene or change time signature with a denominator other than 1, 2, 4, 8 or 16 (/32, /64 and the
like) is refused in every version. None are known to exist and Suhina is pre-alpha, so nothing
reads them.

A change to what is written:

1. raises `VERSION` in `crates/project-file/src/lib.rs`;
2. adds `crates/project-file/tests/versions/v<N>.suhina` (`SUHINA_BLESS=1 cargo test -p
   suhina-project-file` writes it; the file of a version that shipped is never rewritten) and
   gives the new field a value in the test's `every_feature` project;
3. reads the earlier versions as before, and adds a row here.

Before 1.0 the number may rise often. A file saved by a pull request's test build is disposable.

| Version | What it added | Pull request |
|---|---|---|
| 1 | The project as JSON ([ADR 0010](../decisions/0010-project-files.md)); ids, markers, automation, follow actions, launch settings, cue and launch mappings came later without a rise | #212 and earlier |
| 2 | Device groups, written only when a project held one ([device groups](device-groups.md) › Project file) | #147 |
| 3 | Written by every file: the first version that rises with every change | #893 |
| 4 | An automation point's `curve` as two control points, `[x1, y1, x2, y2]`, each from -0.5 to 1.5 (a split's halves lie outside 0 to 1); a bend from earlier versions reads as the mirrored curve; take lanes, `arrangement.takes` ([recording](recording.md#take-lanes)) | #914, #916 |
| 5 | Versioned sampler source corrections in the `suhina/sample_edits` device extension ([sampler](sampler.md#source-correction-storage)) | Issue #1026 |
| 6 | A device's `id`, from the project's object counter ([ADR 0025](../decisions/0025-object-identity.md)); an earlier file's devices get theirs in document order | #763 › 1 |
| 7 | A macro mapping's `device` is the target device's `id`, not its path in the group; an earlier file's path is read as the device at that place | #763 › 1 |
| 8 | A launch mapping's `scene` counts from 0, as the commands do, where earlier versions counted from 1 | #763 › 1 |
| 9 | The project's `controller_mappings`, in place of the launcher's `mappings`; an earlier file's launch mappings are read into it ([MIDI mapping › Launch keys](midi-mapping.md#launch-keys)) | #1162 |
| 10 | An audio clip's own `audio` state (gain, gain envelope, transpose, warp, warp markers, tempo source) on the clip, the region keeping the file only; an earlier file's region state is read into every clip of its content ([ADR 0035](../decisions/0035-clip-gain-envelope.md)) | #1190 |
| 11 | The project's `lane_layouts`: how each channel's automation lanes are laid out in the Arrangement view ([automation](automation.md#in-the-arrangement-view)) | #1322 |
| 12 | Swing: the project's `transport.swing` and a clip's `swing` `{ amount, own }` ([swing](swing.md) › Project file); an earlier file has none, every clip following a project swing of 0 | #1221 |
| 13 | A note's `velocity_range`, -127 to 127, written only when it is not 0 ([ADR 0037](../decisions/0037-rolled-note-values.md)); an earlier file's notes have none | #1282 |
| 14 | A content's `linked`, for linked copies ([arrangement editing](arrangement-editing.md) › Linked copies); the `cosine` fade shape; a device's `inputs`, its key ([sidechain](sidechain.md)). An earlier file has none of them: its contents are not linked and its devices read no key | #1446 |
| 15 | A track's `folder` and a device's `instrument`, written only when true (#1416): a presentation folder, and a device that is an instrument whatever its plug-in is now. A file before it said them with the `suhina/folder` (data `[1]`), `suhina/instrument` and `suhina/missing-instrument` extensions; they are read into the fields and dropped | #1446 |
| 16 | The stretch modes' settings: a clip audio's `warp_settings` `{ slice, tail, envelope, grain, scatter }` (`formants` from version 35) ([clip panel](clip-panel.md) › Warp mode settings); an earlier file has none, every clip at the defaults | — |
| 17 | The mixer's `crossfader` and a track's `crossfade_assign` ([crossfader](crossfader.md)); an earlier file is centered with every track off | #1678 |
| 18 | The project's `collapsed_devices`: the devices folded to a strip in their chain ([device chains](device-chains.md) › Folding a device); an earlier file has none, every device open | #1082 |
| 19 | The built-in EQ's cut slopes: a band's `a<n>Slope`, and its types Low Cut, Low Shelf, Bell, Notch, High Shelf, High Cut, Tilt Shelf, Flat Tilt; an earlier file's EQ types (Low Cut 48 and 12, High Cut 12 and 48 among them) and their lanes move onto these and the cuts' Slope ([EQ](eq.md) › Projects saved before the cut slopes) | #1745 |
| 20 | A track's `frozen`, written only when true ([track freeze](track-freeze.md)); an earlier file's tracks are not frozen | #1771 |
| 21 | A track's `midi_output` ([MIDI output](midi-output.md)); an earlier file sends no track's notes anywhere else | #1775 |
| 22 | The Audio Unit device kind: a device's `kind` may be `{ "type": "au", "id": "aufx/lpas/appl" }` ([ADR 0041](../decisions/0041-audio-unit-hosting.md)); an earlier file has none | #1806 |
| 23 | The AUv3 device kind: a device's `kind` may be `{ "type": "au3", "id": "au3:aufx/lpas/appl" }`; an earlier file has none | #1806 |
| 24 | The Faust device kind: a device's `kind` may be `{ "type": "faust", "path": "/home/me/faust/gain.dsp" }` (ADR 0043, #1850); an earlier file has none | — |
| 25 | A note's `expression`: its pitch, pressure and timbre curves ([MPE](mpe.md#note-curves-and-editing)) and the LFOs it keeps ([MPE](mpe.md#lfos)), written only on a note that has one; an earlier file's notes have none | #928 |
| 26 | A built-in device's controller-dial map in the `suhina/parameter_map` device extension, version 2: the current map and named saved configurations (up to 32, names 1 to 64 UTF-8 bytes), each and the active name stored with little-endian `u16` counts and length-prefixed UTF-8 ids/names; version 1 reads as a current map with no saved configurations ([Subtractive](subtractive.md) › Panel); an earlier file has no map | #1878 |
| 27 | A device group's `drum_kit`: 128 pads in eight banks, each a branch with `key_low`, `key_high`, `velocity_low`, `velocity_high`, `choke`, optional `out_note` and `sends`, left out at their defaults; the kit's shared effect `returns` ([drum kit](drum-kit.md)); an earlier file's groups are not kits and play every key and velocity with pass-through notes and no sends | #392, #1894, #1896, #1898 |
| 28 | A clip's `ara` names the clip host it plays through by its device `id` (ADR 0033 › Amendment: several ARA plug-ins on a track); an earlier file's `true` plays through its channel's first clip host and is written back as `true` | #1723 |
| 29 | A plug-in device's `hidden_params` and `knob_params`: the parameter ids its generated panel leaves out, and those it draws as knobs instead of sliders, each written only when it has some ([plug-in hosting](plugin-hosting.md) › Choosing the parameters a panel shows); a file without them hides none and draws every continuous parameter as a slider | #1802 |
| 31 | The project's `modulations`: LFO modulation mappings, each naming the LFO device id, the target device id on the same channel (built-in, `.sd` graph or hosted plug-in), the slot (1 to 8), the parameter id (a plug-in parameter id in decimal for hosted plug-ins), its 0..1 range, and optionally `"bipolar": false` for a unipolar mapping (omitted for the default bipolar rule) ([LFO](lfo.md)); an earlier file has no LFO mappings | #1930 |
| 32 | The project's `panel_pages`: the page each device's panel was left on, for the devices not on their first page | #1656 |
| 33 | The bowed-string devices' articulation and harmonic fields hold the compact choices: old Auto/Detache/Martele/Spiccato/Tremolo/Retake values and old natural/artificial harmonic choices move onto Arco/Martele/Spiccato/Tremolo and the Harmonic toggle, and their automation lanes with them; a device group macro mapping to one of them gains `"legacy_controls": true` and stays on the old choice scale ([Violin](violin.md) › Parameters, [device groups](device-groups.md) › Macros); an earlier file's values map through the old choice each one played | — |
| 34 | A VST2 effect can keep the selected build's input count alongside its id. Earlier devices keep their original lookup order ([plug-in hosting](plugin-hosting.md) › Finding the replacement) | #1816 |
| 35 | High quality's `formants` in a clip's `warp_settings`, percent 0–100: at 0 the formants move with the pitch as before, at 100 a transposed clip keeps them ([clip panel](clip-panel.md) › Warp mode settings). New clips default to 100; a file before this version reads 0, so it sounds as it did | #1739 |
| 36 | A device added from a preset keeps its own name in the `suhina/presetOf` device extension, for the header's "Preset of …" hover text; an earlier file has no marker | — |
| 37 | An audio content's found chord notes: the `suhina/note_edits` content extension ([chord notes](audio-chord-notes.md) › What is kept); an earlier file has none | #1862 |

## Parts

| Part | Fields |
|---|---|
| `transport` | `tempo_bpm` (1–999, default 120); `swing` (0 to 1, version 11 on, left out at 0; [swing](swing.md)); `time_signature` `[numerator, denominator]`, the numerator 1–255 and the denominator 1, 2, 4, 8 or 16 (default `[4, 4]`); `loop` (optional, left out without a loop region): `{ "start", "end", "enabled" }`, beats with `start` from 0 and `end` after it, `enabled` true or false (default false) ([loop region](arrangement-editing.md#loop-region)); `tempo_changes` `[{ beat, bpm, ramp }]` (beat after 0 and at most 120 000, bpm 1–999, `ramp` default false) and `time_signature_changes` `[{ bar, time_signature }]` (bar from 1, counted from 0; numerator 1–99, denominator 1, 2, 4, 8 or 16), each at most 10 000 and left out when empty ([tempo map](tempo-map.md); its *Ranges* compares these with what the commands set)) |
| track | `id`; `name`; `color` `"#RRGGBB"` or `null`; `notes`, `audio` (what it plays); `channel` (its mixer channel) and `parent` (its group) or `null`; `crossfade_assign` `"a"` or `"b"`, left out when `off` (from version 17; [crossfader](crossfader.md)); `midi_input` `{ port, channel, monitor }`, the MIDI it hears ([ADR 0017](../decisions/0017-inputs-and-latency.md)): `port` `"all"` (the default), `"none"` or `{ "name" }`, `channel` 1–16 or `null` for every one, `monitor` `"auto"` (heard while armed, the default, also when `monitor` is missing as in files written before it), `"in"` (always) or `"off"` (never; an armed track still records); left out when it is every port and channel, monitored automatically; `midi_output` `{ to, channel }`, where its notes also go ([MIDI output](midi-output.md)): `to` `"none"`, `{ "port": name }` or `{ "track": id }` (never a track whose output leads back to it), `channel` 1–16 or `null` for every one; left out when it is none (from version 21); `audio_input` `{ channels, monitor }`, what it hears of the audio input device: `channels` `[]`, `[n]` or `[n, n + 1]` (from 1, at most 256), `monitor` `"auto"` (while armed, the default), `"in"` or `"off"`; left out when it is no input and auto; `folder` (`true`, written only when set, from version 15): a presentation folder, a track without a `channel` that only gathers its tracks in view ([arrangement editing](arrangement-editing.md) › Groups inside groups); `frozen` (`true`, written only when set, from version 20): its chain before the fader plays from a cached render ([track freeze](track-freeze.md)) |
| channel | `id`; `name`; `role` `regular`, `master`, `effect` (a return) or `submix`; `volume` (linear, not negative, default 1), `pan` (−1 to 1); `mute`, `solo`; `cue` (also heard on the cue output; written only when true, [spec](cue-output.md)); `output` (a channel, `null` for the audio output); `sends` `[{ target, level, pre_fader }]`; `devices`; `automation` (lanes of `volume`, `pan`, `mute`, as a device's; left out when the channel has none) |
| device | `id` (from version 6: the project's object counter, ADR 0025; an earlier file's devices get theirs in document order); `name`; `kind` `{ "type": "builtin", "id" }`, `sd`, `clap`, `vst3` (32 hex digits), `vst2` (a whole-number `id` and, from version 34, optional `kind.inputs` of 1 for mono or 2 for stereo), `au` (a component triple, `type/subtype/manufacturer`), `au3` (an `au3:type/subtype/manufacturer` triple), `faust` (`{ "type": "faust", "path" }`), `foreign` `{ format, id }` or `group` `{ branches, macros }` (below); a `type` the reader does not know is refused with "this project uses a device a newer Suhina knows", never dropped; `enabled` (default true); `state` (base64: plug-in state or embedded UTF-8 .sd graph); `params` `[{ id, value }]` (a built-in effect or instrument's, or an .sd device's, by the parameter's stable id; a plug-in's by its parameter id in decimal, in the plug-in's own range, set over its `state`); `automation` `[{ param, points: [{ beat, value, curve }], enabled }]` (left out when the device has none; points in beat order, two at one beat a jump; `curve` `[x1, y1, x2, y2]`, the two control points of the segment to the next point (each from -0.5 to 1.5: 0 to 1 but for the halves of a split, which can lie outside), left out for a straight line, one bend from -1 to 1 before version 4; `enabled` left out when true; see [automation.md](automation.md)). A VST3 controller's state is the extension `Vst3ControllerState`; `clip_host` (`true`, written only when set): the channel's ARA plug-in its clips play through, always its first device (#990); `instrument` (`true`, written only when set, from version 15): an instrument whatever its plug-in is now, a hosted device's role while its plug-in is missing or a `foreign` placeholder that takes notes and plays silence ([device chains](device-chains.md)); `inputs` (from version 14, written only when the device has a key): `[{ port, source: { channel, tap }, gain }]`, its sidechain ([sidechain](sidechain.md) › Project file): `port` the device's port (`"key"`, or a plug-in's own name for its input), `channel` the source channel's id, `tap` `preFx`, `postFx` (default) or `postFader`, `gain` linear 0 to 15.85 (default 1); an unknown `tap` is refused by name; `hidden_params` (from version 29, written only when the device hides some): the plug-in parameters its generated panel leaves out, whole numbers in order, each once, at most 65 536; the reader sorts any order and drops duplicates; an id its plug-in no longer has is kept, unused; `knob_params` (from version 29, written only when the device has some): the plug-in parameters its generated panel draws as a knob rather than a slider, the same shape and limit ([plug-in hosting](plugin-hosting.md) › Choosing the parameters a panel shows); from version 36 a device's extensions may include `suhina/presetOf`, its own name (UTF-8, at most 1024 bytes) before it was added from a preset, for the header's "Preset of …" hover text |
| device group | the `kind` of a device group ([spec](device-groups.md)): `branches` (1 to 16, or exactly 128 for a drum kit), each `{ name, volume, pan, mute, solo, devices }` (`volume` linear, not negative, default 1; `pan` −1 to 1, default 0; `mute`, `solo` default false; `key_low`, `key_high` 0–127, `velocity_low`, `velocity_high` 1–127, `choke` 0–16 and `out_note` 0–127, from version 27 and left out at 0–127, 1–127, 0 and pass-through; `sends` a list of 0–1 post-fader send levels, written when any is not 0 ([drum kit](drum-kit.md)); `devices` as a channel's, groups inside nested at most four deep, at most 512 devices on a channel counting every depth; `extensions`); `drum_kit` `true` on a kit, written only then and exactly 128 branch pads (one for every MIDI key); `returns` only on a kit when non-empty, at most four entries `{ name, volume, mute, devices }` (linear non-negative volume, default 1; `mute` default false; effect devices only); `macros`, exactly eight, each `{ name, mappings }`, a mapping `{ device, param, min, max }` with `device` the `id` of a device inside the group at any depth (from version 7; before, a path of whole numbers relative to the group: branch, index, then again for each nested group, with a drum kit's return branch being `128 + return_index`; a version 7 file still writes the path for a device that has no id yet, and every version reads it), `param` a parameter id, `min` and `max` 0 to 1 (default 0 and 1), and from version 33 optionally `legacy_controls: true` on a mapping to a bowed-string device's `articulation` or `harmonic` whose travel stays on the old choice scale ([device groups](device-groups.md) › Macros); no parameter mapped twice. The group's `mix`, `gain` and `macro.1` … `macro.8` are its device's `params` |
| content | `id`; `name`; `length` (beats); `lanes`, each `{ target, notes }` or `{ target, audio }` (`target` a track for a shared pattern, else `null`); `scale` (written only when the content has one, missing or `null` means none; a scale below); `linked` (`true` when its clips are linked copies, written only then; missing means not linked, any value but a boolean is an error; [arrangement editing](arrangement-editing.md) › Linked copies) |
| scale | `{ "root", "mode" }`: `root` a whole number 0 (C) to 11 (B); `mode` `major`, `minor`, `harmonicMinor`, `melodicMinor`, `dorian`, `phrygian`, `lydian`, `mixolydian`, `locrian`, `majorPentatonic`, `minorPentatonic` or `blues`. A root outside 0 to 11, a mode not in this list or a scale that is not such an object is an error naming where it is, as other bad values are ([ADR 0001](../decisions/0001-daw-neutral-model.md) › Amendment: clip scales) |
| `next_id` | in `project`: the next id a lane, clip or scene gets; left out while nothing has an id |
| `default_scale` | in `project`, beside `transport`: the scale new MIDI clips take, written only when the project has one; missing or `null` means none |
| `crossfader` | in `project`: the mixer's crossfader, 0 at A and 1 at B, left out when centered at 0.5 (from version 17; [crossfader](crossfader.md)) |
| note | `time`, `duration` (beats); `key` 0–127; `velocity`, `release_velocity` 0–1; `channel` 0–15; `muted` (written only when the note is muted, missing means it plays; [ADR 0001](../decisions/0001-daw-neutral-model.md) › Amendment: muted notes); `velocity_range` -127 to 127 (from version 13, written only when it is not 0; how far above or below its velocity the note may play, rolled each time it starts: [ADR 0037](../decisions/0037-rolled-note-values.md)); `expression` (from version 25, written only when the note has a curve or keeps an LFO): `{ "pitch", "pressure", "timbre", "lfos" }`, each curve a list of `[offset, value]` points (or `[offset, value, curvature]`, -1 to 1, for a curved segment), a curve left out when it has none; `lfos`, left out when there are none, at most 16 objects `{ kind, from, to, wave, shape, period, shift, amount, attack, decay, seed }` with `lead` and `tail` when a cut took some of it off ([MPE](mpe.md#lfos)), each checked against the note and its ranges. Offsets are beats from the note's start, 0 to its `duration`, strictly increasing (a repeated offset is refused); pitch values are semitones from -256 to 256, pressure and timbre 0 to 1. A curve holds at most 4,096 points and the notes of one content at most 262,144 together; a file over either limit is refused. The reader checks each list's length in the parsed document (whose size the file's 512 MiB cap bounds) before it converts or stores any of that curve's points ([ADR 0039](../decisions/0039-per-note-expression.md) › 6) |
| audio | `file` (relative to the project file, `/` between folders); `absolute_file`; `sample_rate`, `channels`, `duration_seconds` (if known); before version 10 also the state its clips play it with (`warped`, `stretch`, `warp_markers`, `gain`, `transpose`; see clip audio), read into each clip of the content; `stream`: which audio track of a file with several plays (a Stems file: 0 the master, 1 and up the stems; missing or `null` for an ordinary file) |
| arrangement | `lanes`; `markers` `[{ beat, name }]`: named positions on the timeline, `beat` a number from 0 on; read in any order and kept in beat order; left out when there are none ([arrangement editing](arrangement-editing.md#markers)); `takes` `[{ track, name, clips, color? }]`: the take lanes, recorded passes kept under their tracks in the order recorded, their clips written as a lane's are but without ids, `color` (`"#RRGGBB"`) the take's own color, left out while it takes the palette's; left out when there are none ([recording](recording.md#take-lanes)) |
| arrangement lane | `id`; `name`; `track` or `null`; `clips` |
| clip | `swing` `{ amount, own }` (version 11 on: the clip's own swing, 0 to 1, and whether it plays it instead of the project's; left out at its start; [swing](swing.md)); `id`; `content`; `start`, `length`, `offset` (beats); `loop` `[start, end]` or `null`; `enabled`; `fade_in`, `fade_out` (beats); `fade_in_shape`, `fade_out_shape` (`linear`, `equal_power`, `fast`, `slow` or `s_curve`; default `linear`) and `fade_in_curve`, `fade_out_curve` (−1 to 1, default 0), see [arrangement-editing](arrangement-editing.md#fades); `follow` (written only when it differs from the default, missing means off) `{ enabled, time, linked, a, b, chance_a, chance_b }`: time in beats (more than 0, at most 100000), actions `nothing`, `stop`, `again`, `previous`, `next`, `first`, `last`, `any`, `other` or `jump N` (N a scene, from 1), chances 0–100, see [clip-launching](clip-launching.md#follow-actions); `launch` `{mode, legato, quantization}`, written only when it differs from the defaults (`trigger`, `false`, `global`), each key optional, see [clip-launching](clip-launching.md#launch-settings); `ara` (`true`, written only when set): the clip plays through its channel's clip host (#990); `audio` (written only when it differs from the starting state: a clip audio, below); `ara` (written only when set): the ARA plug-in the clip plays through, the device `id` of its channel's clip host (version 28), or `true` (from #990) for the channel's first clip host |
| clip audio | an audio clip's own state, version 10 on ([clip panel](clip-panel.md)): `gain` (linear, 0 to +24 dB, default 1); `gain_envelope` `[{ beat, db, curve? }]` (content beats; dB from the gain, −70 to +24; `curve` the segment to the next point as an automation point's, `[x1, y1, x2, y2]` or a bend, left out when straight; at most 10 000; left out when empty); `transpose` (semitones, cents as hundredths; default 0); `warped` (default false); `stretch` `repitch`, `rhythmic`, `tonal`, `texture`, `smooth` or `high_quality` (default `smooth`); `warp_markers` `[{ time, audio_time }]` (content beats and file seconds); `tempo_source` `metadata`, `name`, `detected` or `manual` (left out when not known); `warp_settings` (version 16 on) `{ slice, tail, envelope, grain, scatter }`, the stretch modes' settings ([clip panel](clip-panel.md) › Warp mode settings): `slice` `transients`, `1/4`, `1/8`, `1/16` or `1/32`, `tail` `off`, `loop` or `back-and-forth`, `envelope` and `scatter` percent (0 to 100), `grain` milliseconds (10 to 400); from version 35 `formants` is High quality's percent (0 to 100). Each field left out is its default (`transients`, `loop`, 100, 60, 25, 100); files before version 35 read `formants` as 0. The writer omits the object when all settings have their defaults. A number outside its range is written clamped into it (one that is not a number at its default), as the engine plays it, so a project built in code saves to a file that reads back. A `tempo_source` not in this list, a `warp_settings` name not in its list or a number outside its range, or a point without a `beat` or a `db`, is an error naming where it is |
| scene | `id`; `name`; `tempo_bpm` or `null`; `time_signature` `[numerator, denominator]` (left out when the scene has none; the numerator a whole number from 1 to 255, the denominator 1, 2, 4, 8 or 16) |
| launcher column | `track`; `slots` `[{ clip, has_stop }]`, one per scene. Columns are in the project tracks' order; a file whose columns are in another order opens with them in track order |
| controller mapping | in the project's `controller_mappings` (from version 9), left out when empty: `source` (`key:<name>` or `note:<channel 1-16>:<note 0-127>`) and `target`, `{ "command", "track", "scene" }`: `clip.launch` with `track` and `scene`, `scene.launch` with `scene`, or `track.stop` with `track`, the scene from 0. A source appears once. The track and scene need not exist: a mapping whose target is gone is kept. A mapping that does not read refuses the file, as every part does. See [MIDI mapping › Launch keys](midi-mapping.md#launch-keys) |
| collapsed devices | the project's `collapsed_devices` (from version 18), left out when empty: the ids of the devices folded to a strip in their chain, whole numbers in order, each once (at most 65 536). An id whose device is gone is kept, unused. Anything but a whole number refuses the file, naming its place |
| lane layout | in the project's `lane_layouts` (from version 11), left out when empty: per channel `{ channel, lanes, groups }`. `lanes` lists the lanes mounted under the track's top lane, top to bottom, each `{ device?, param }`: `device` is the device's id (left out for the channel's own `volume`, `pan` or `mute`) and `param` the parameter's id as its automation lane names it. `groups` lists groups of those lanes, each `{ name, lanes, folded?, device? }`: its lanes are in `lanes` and in no other group, `folded` (default false) and `device`, the device a group was made for. At most 1024 lanes and 256 groups a channel, a name of 1 to 128 characters, no lane twice. A lane whose device or channel is gone is kept. A layout that does not read refuses the file |
| panel page | in the project's `panel_pages` (from version 32), left out when empty: `{ device, page }`, the device by its id and the page its panel shows (`#page`, [custom panels](sdk-custom-ui.md) › Compact and expanded panels), 1 to 15; a device at most once. View state: changed by `device.showPage` outside the undo history, never part of the sound. A page whose device is gone is kept, unused. A page out of range or a device twice refuses the file |
| launch mapping | before version 9, in the launcher's `mappings`: `source`, `target` (`slot`, `scene` or `stop`), `track` (slot, stop) and `scene` (slot, scene; from 0 from version 8, from 1 before). Read into `controller_mappings` (`slot` → `clip.launch`, `scene` → `scene.launch`, `stop` → `track.stop`) and never written; a version 9 file's launcher `mappings` is not read |
| modulations | in the project's `modulations` (from version 31), left out when empty: `source` (an LFO device id), `target` (the device id on the same channel), `slot` 1 to 8, `param` (the target's parameter id, plug-in ids in decimal), `min` and `max` 0 to 1, and `bipolar` (default true; `false` is written for unipolar mappings). `source` and `target` must be nonzero top-level devices on one channel, the source an LFO and the target a built-in, `.sd` or hosted plug-in; one mapping per source slot and target parameter, at most 1024 mappings and at most 64 on one channel. A malformed mapping refuses the file; see [LFO](lfo.md) |

## Audio paths

A project saved to another folder gets each audio path written relative to its new file (with
`..` where needed, on the same drive) and the file's absolute path; opening it looks for the
relative path first, then the absolute one, and reads it only within the
[project file boundaries](missing-files.md#project-file-boundaries)
([ADR 0011](../decisions/0011-preview-and-added-audio.md) › 11). The audio is not copied.
