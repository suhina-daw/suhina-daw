---
description: A drum kit in Suhina: 128 pads in eight banks, each a device chain with a note, a velocity range and a choke group, the commands, the scrollable panel and the project file
read_when: drum kit, drum pad, pad note, choke group, drum sampler, pad grid, bank, device.addDrumKit, pad.setNote, pad.setChoke, pad.loadSample, pad.clear, pad.move, pad.copy
type: spec
status: draft
last_verified: 2026-12-12
covers:
  - crates/model/src/groups.rs
  - crates/project-file/src/lib.rs
  - crates/engine/src/group.rs
  - crates/session/src/device_groups.rs
  - crates/session/src/commands/pad.rs
  - crates/session/src/group_presets.rs
  - crates/automation/src/confine.rs
  - crates/automation/src/server.rs
  - crates/ui/src/detail/detail_view/group_panel.rs
  - crates/ui/src/app/drops.rs
---

# Drum kit

A drum kit is a device group ([device groups](device-groups.md)) with 128 **pads**: eight banks
of sixteen, one for each MIDI key from 0 to 127. From the outside it is one instrument on a track,
shown as a four-by-four grid that scrolls through the banks. Inside, a pad is a branch: a device
chain with a Sampler by default, any instrument or effect after it, its own level, pan, mute and
solo, the MIDI key and velocity range it plays, and a choke group.

The design reuses the group engine, device paths, project storage and per-device sample binding
instead of adding a second sample engine. A pad can therefore hold a Sampler, another instrument
(a drum synth, an instrument plug-in) and its own effects, and an imported rack's chains have a
place to go ([#101](https://github.com/suhina-daw/suhina-daw/issues/101)). The issue that asked
for it is [#392](https://github.com/suhina-daw/suhina-daw/issues/392).

Nothing here comes from disassembling another product: the behaviour was observed in public
manuals and our own sets, and the shortcuts below are Suhina's own.

## Model

`DeviceGroup` gains `drum_kit: bool`. A drum kit's branches are its pads, exactly
`MAX_DRUM_PADS` (128) of them; an ordinary group keeps `MAX_BRANCHES` (16). A `Branch` gains:

| Field | Range | Default | Meaning |
|---|---|---|---|
| `key_low`, `key_high` | 0 … 127, low at most high | 0 and 127 | the MIDI keys the pad plays |
| `velocity_low`, `velocity_high` | 1 … 127, low at most high | 1 and 127 | the velocities it plays |
| `choke` | 0 … 16 | 0 | its choke group; 0 is off |

Pad `n` starts on key `n`, so the kit covers every MIDI key; `pad.setNote` moves one. Ordinary
groups keep the defaults, so every existing project sounds as it did. A drum kit is an instrument
even while all its pads are empty: it takes the track's notes, produces silence if nothing plays,
and a track can hold only one instrument (a drum kit included).

`Branch::pad(name, key)` makes a pad that plays exactly one key; `Branch::plays(key, velocity)`
says whether a note plays it. `Device::drum_kit(name, pads)` makes the device. A channel holds at
most `MAX_DEVICES` (512) devices counting every pad and every effect, so 128 pads and an effect on
each fit.

The project file writes `"drum_kit": true` on the group (version 26) and writes a branch's range
fields only when they differ from the defaults. Files before version 26 read with the defaults.

## Routing

Before a block runs, the group copies the notes to each branch:

- A pad hears a note-on only when its key and velocity ranges contain it. Every other event
  (`Off`, `AllNotesOff`, controllers, pitch bend, pressure, scale and channel) reaches every
  branch, so a note-off never hangs when ranges overlap or a pad's range changes while a note
  sounds.
- A note-on that a pad in choke group 1 … 16 plays puts an `AllNotesOff` at the same frame before
  it on every branch of that group, the playing pad included. The pad's own previous tail is
  cut, and a closed hi-hat cuts an open one. A pad not in a choke group is never cut.
- A MIDI channel marker travels with the event it belongs to, including the `AllNotesOff` a choke
  inserts and the note-on after it. A branch that filters out a note-on drops its marker too, so
  it cannot put the next event at the same frame on that channel.
- Note-ons can play several pads at once when their ranges overlap, so layered pads and wider
  zones work without a second rule.

The group is an instrument: it has no dry signal, its mix is fixed at 1, and it reports the
latency of its slowest pad like any group. A pad's volume and pan scale its output as a branch's
do; its mute and solo are the group's branch rules.

## Commands

Every edit is one undo step and is shared by the UI, CLI and MCP:

| Command | What it does |
|---|---|
| `device.addDrumKit {track, position?, name?}` | Adds a kit with 128 pads, one for each MIDI key from 0 up; each pad holds a Sampler whose root is the pad's note and which plays one-shot. The kit goes after the MIDI effects that lead the chain, as an instrument does; `position` puts it elsewhere (still subject to the chain rules). |
| `pad.setNote {track, device, pad, key}` | Makes the pad play exactly `key`. A Sampler first on the pad whose root was the old note follows it, so its sample keeps its pitch. |
| `pad.setChoke {track, device, pad, choke}` | Puts the pad in choke group 1 … 16, or takes it out with 0. |
| `pad.loadSample {track, device, pad, path}` | Loads a sample into the pad's Sampler in one undo step. An empty pad first gets a Sampler at the pad's note with one-shot playback; a pad whose first device is another instrument is refused. |
| `pad.clear {track, device, pad}` | Removes the pad's devices in one undo step; its note, ranges, choke group and level stay. |
| `pad.move {track, device, pad, to}` | Moves the pad's chain, name, level, pan, mute, solo, ranges and choke group to an empty pad in one undo step; the source becomes an empty pad at its own index and default note. |
| `pad.copy {track, device, pad, to}` | Copies the same pad settings and chain to an empty pad in one undo step, with new device ids; the source stays. |
| `branch.rename`, `branch.setVolume`, `branch.setPan`, `branch.setMute`, `branch.setSolo` | The pad's name, level, pan, mute and solo, as for a branch. |

`branch.add`, `branch.remove` and `branch.duplicate` are refused on a drum kit: it always has its
128 pads. `device.ungroup` is refused too, since the sum of 128 pads is not a serial chain. A kit
may be copied, moved and saved as any device group can.

`device.loadSample` takes a device path, so a pad's Sampler (`"0/37/0"` is the Sampler on pad 38)
loads a sample as a Sampler on the track does; the Sampler panel inside a group uses the same
path.

## Panel

A drum kit's panel in the device area is a four-column grid of 34 px pads inside the same 260 px
group panel. Four rows are visible at a time; a row of eight bank buttons jumps a bank, and the
wheel over the grid and its scroll bar move through the 128 pads. Each pad shows its number, its
note in the accent color, and its sound: the sample's file name, "Drop a sample" for a Sampler
with no source, "Empty" for a pad with no device, or another instrument's name; its `[selected]`
state follows the branch whose chain the detail area shows. Clicking a pad selects it, sounds it, and shows its chain after
the panel. The right-click menu mutes, solos and picks a choke group (Off or 1 … 16).

A sample dragged from the browser, the sample map or the operating system onto a pad:

- loads into a Sampler first on the pad through `pad.loadSample`, in one undo step, or
- onto an empty pad, adds a Sampler at the pad's first place and loads the sample into it in the
  same `pad.loadSample` command, still one undo step.
- A map drag can carry a selection: the samples fill the pads from the one dropped on, up to the
  end of the kit.

A pad whose first device is another instrument is left alone; its own instrument and effects are
edited in its chain. A drum kit inside another group is filled from the Sampler panel its pad
shows, because the pad drop addresses a kit on the track.

The panel keeps the group header (switch, name, Gain and remove). Mix is hidden for a drum kit
because an instrument group has no dry signal.

## Presets

A kit is saved as a **drum kit preset** from its panel (**Save as preset…**) or with
`device.savePreset {track, device, name}`. An MCP agent's read root covers the preset's
samples, Faust sources and file-backed device files (NAM models and cab IRs), as it covers the
preset file itself. The file is
`Presets/drum-kit/<name>.drum-kit.preset.suhina` in the library, in the group preset format
([device groups](device-groups.md) › Presets): `format` `"suhina-device-group"`, `version` 1, the
name, and the group's device as the project file writes it, with the source's ids forgotten. A
preset is capped at 16 MiB, checked when it is written and before it is read. The kit is written
as it is heard now: a running plug-in's editor changes are in the preset's state, while the open
project keeps the state it had.

`device.add {preset}` adds the kit to a track, and `track.add {preset}` makes a MIDI track with
it. The browser lists saved kits under **Instruments › Drum Kit**. The kit's pads, ranges, choke
groups, devices and effects travel in the preset; each pad's sample is written by the file it
plays from (an absolute path), not copied. A pad's sidechain key is not written: it names a
channel of the source project. Loading decodes those files; a missing one leaves its pad silent
and is named in the command's `missing` list by the path the pad stores, so
`project.relinkFiles` can find it later. A plug-in the machine does not have comes in with its state kept and is named in
`missing_plugins`. Ordinary device groups cannot be saved as presets yet.

## Limits and what is not built

- A pad's own sends to return tracks are a follow-up; a pad's output goes to its track, and the
  kit's Gain and the track mix it.
- The note and velocity ranges are commands and project data; the pad grid shows the key range,
  but neither range has an editor in the panel yet, and `pad.setNote` is the note command.
- Importing a Live Set's Drum Rack onto a kit is #101; this spec gives the device it maps onto.
- The kit's pads hold Samplers by default. The sampler zones (#739) are independent and not a
  dependency.
- A full kit is 128 branches, the most one group holds. The group copies every block into each
  pad's buffer and runs each pad's chain, empty or not, so a kit is the engine's largest group.

## Tests

- Model: a drum kit keeps 128 pads; the key, velocity and choke ranges are validated;
  `Branch::plays` covers the edges.
- Project file: a drum kit round-trips, the defaults are left out, a bad range refuses the file,
  and the version 26 file pins the shape.
- Engine: a note reaches only the pad whose range holds it; a pad plays only its velocities; two
  pads on one note layer; a choke group cuts the other pad and leaves the choking one playing; an
  ordinary group still layers every note; a choked note keeps its MIDI channel through the
  inserted all-notes-off and a filtered note's marker does not reach the next event; a quiet
  positive velocity is still a note; a choke and its note fit together or both are left out.
- Session: the add creates 128 silent Samplers with the right roots, undo takes it back;
  `pad.setNote` moves a Sampler's root; `pad.loadSample` fills an empty pad in one undo step and
  refuses another instrument; `pad.clear` removes the devices in one; `pad.move` and `pad.copy`
  carry the note, choke group and chain to an empty pad, with one undo step; a bad pad, key or
  choke group changes nothing; the kit refuses branches, ungrouping and a second instrument; a
  kit preset saves into the library and adds back to another project, samples and all, its
  missing samples named by the path the pad stores, its sidechain keys left out, its plug-in
  state saved as it is heard now, a relative sample resolved to the absolute file the engine
  plays, a non-file sample path named missing, and a NAM model resolved through the library;
  `track.add {device: "drum-kit"}` makes a MIDI track with the default kit, and `library.info`
  and search know the saved kit and the synthetic Drum Kit item.
- UI: the pad grid shows the first bank and scrolls by whole rows with the fractional wheel
  motion kept; a partially clipped pad is not a drop target; the selected pad's chain shows, and
  a sample dropped on a pad plans one `pad.loadSample` command, also on an empty pad (one undo
  step); a map selection fills consecutive pads with `pad.loadSample`; a kit preset's samples are
  handed to the drop worker only when the drop happens, not on every hover; a drop is cancelled
  when its kit or pad was replaced while the samples decoded; a pad's Sampler publishes its
  waveform at its nested path; a pad's audition velocity stays inside its range; the kit's menu
  offers **Save as preset…**, and the browser lists a saved kit under **Instruments › Drum Kit**,
  with the kit in search, quick-add and a drop on empty track space.
