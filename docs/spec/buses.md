---
description: Buses - tracks of their own that sum what other tracks play into them, through outputs and sends, without the tracks moving into a group; how one is added, routed to, shown, soloed, copied and deleted, and how it is saved
read_when: bus, buses, bus track, submix, summing, route to bus, route to new bus, bus.add, track.setOutput, output routing, drum bus, shared processing, empty bus
type: spec
status: current
last_verified: 2026-12-24
covers:
  - crates/session/src/buses.rs
  - crates/session/src/commands/bus.rs
  - crates/session/tests/buses.rs
  - crates/ui/src/interaction/outputs.rs
  - crates/ui/tests/window/buses.rs
---

# Buses

Own design (#1928). The mixer panel that shows buses under the timeline is in
[the Arrangement view's mixer](arrangement-mixer.md).

A **bus** is a track that holds no clips and plays the sum of what other tracks play into it. It has
a name, a color, devices, volume, pan, mute, solo, cue, sends, an output and automation lanes. The
tracks that feed it stay where they are in the track list, in whatever group or folder they are in.

## Bus, group or return

All three sum tracks. They differ in how a track gets there:

| | Fed by | The tracks that feed it | Goes away |
|---|---|---|---|
| **Group** | Tracks inside it; also outputs and sends from elsewhere | Sit inside it in the track list and fold with it | By itself, when its last track leaves |
| **Bus** | Any track's output or send | Stay in their places | Only when it is deleted |
| **Return** | Sends | Stay in their places, and also play into their own output | Only when it is deleted |

A bus is therefore not a group without tracks: a group is removed when its last track is moved out
([arrangement editing](arrangement-editing.md) › Audio group nesting), and an empty bus has to
stay. A bus is marked as one in the project, and nothing can be put inside it.

## Adding a bus

- **Insert bus** in the track menu, beside *Insert return track*, in the empty space after the
  tracks, and in the mixer's empty space, adds an empty bus that plays into Main.
- **Route to new bus** in a track's menu adds a bus and routes the track to it, or every selected
  track when this one is among them. It is one undo step. The tracks keep their places, their
  groups, their sends and their volumes.
- With no name given, the first bus is *Bus*, then *Bus 2*, *Bus 3* and so on, the lowest number
  that is free.
- The new bus is selected, so its devices show in the detail area.
- A bus counts toward the project's most tracks, as every track does.

A bus made by *Route to new bus* plays into Main, also when the tracks were inside a group. Sound
that went through that group's devices then no longer does, so when every track routed played into
the same group or bus, the new bus plays into that one instead, and its processing stays in the path.
A track that already plays into another of the tracks named, such as one inside a group that is named
too, keeps its output: it reaches the bus through that one.

## Routing into a bus

- **Output.** Every output list (the strip's, the header's, the I/O section's) names Main, then the
  groups, then the buses, under a heading each. A pick on one of several selected tracks routes them
  all, one undo step.
- **Send.** Every bus is a send destination from the moment it exists, after the returns, so the
  first send into it can be made in the window. A send into a bus follows the rules for one into a
  return ([sends and returns](sends-and-returns.md)).
- **What may play into a bus:** tracks, groups, returns and other buses. Main may not.
- **Where a bus may play:** Main, a group or another bus.
- **No loops.** An output is refused when the target already plays into the track, through outputs
  **and sends** together, with a message that names the two. The lists show such a target grayed,
  with the reason in its tooltip. It is the check sends use, for every target and not only for buses.

A bus is not dragged into: dropping a track on it does not route the track. The drop places the
track beside it, or is refused where the order below does not allow it.

## Where buses stand

The track order is always tracks (with their groups and folders), then buses, then returns, then
Main. `project.tracks` lists them in that order.

- Buses are reordered among themselves by dragging, and never leave their section. A bus cannot be
  put in a group or a folder; it plays into a group through its output.
- A track added, pasted or duplicated with no place given goes after the last ordinary track, before
  the first bus.
- **Launcher view:** after the tracks, a gap, then buses, then returns. A bus column has no clip
  slots and no stop button, as a return's.
- **Arrangement view:** bus rows are the last rows of the scrolling track list, not fixed along the
  bottom like returns, so a project with many buses keeps its room for the timeline. Their lanes
  show automation and take no clips.
- **Hide buses** and **Show buses**, beside *Hide returns* in the header column's top corner, take
  the bus rows out of the Arrangement view. It is kept as a setting (Settings › Arrangement ›
  Returns and buses › Bus tracks). A hidden bus plays, and still shows in the mixer. The button
  shows only while the project has a bus.

## What a bus plays

A bus sums the outputs and sends that go into it, once, runs its devices over the sum, applies its
volume and pan, and plays into its output. It is the path a group's sum takes, so a bus and a group
with the same tracks, devices and values render the same samples.

- **Latency** is compensated on every path as for groups and returns: a lookahead device on a bus
  delays the tracks that do not pass through it by as much.
- **Mute** silences the bus and what reaches the output through it. A track that also sends to a
  return is still heard through the return.
- **Solo** follows the routing both ways, as for groups: soloing a track keeps the buses it plays
  into heard, and soloing a bus keeps the tracks heard that feed it through an output or a send
  above silence.
- **Crossfader:** a bus's own A/B assign governs what plays through it
  ([crossfader](crossfader.md) › The assign).
- **Sidechain:** a device can read a bus as its key, and a device on a bus can read a track, with
  the same loop rule as elsewhere ([key inputs](sidechain.md)).
- **Devices:** effects only. An instrument or a MIDI effect dropped on a bus is refused with a
  message, since a bus has no notes.
- A bus cannot be armed or frozen, and has no audio or MIDI input and no MIDI output.
- **Export** can render a bus as a source: everything that plays into it through its own devices,
  and nothing after it ([export](export.md) › Sources).

## Deleting and copying

- **Deleting a bus** sends each track that played into it on to where the bus played, and removes
  the sends into it and the keys that read it. No track is left silent or routed to a missing
  channel. Undo brings back the bus, its devices and every route.
- It asks nothing first, as removing a return does not: the user named the bus, and undo restores
  everything. The question *Remove group processing?* is for a group that would vanish as a side
  effect.
- Several buses deleted together are one undo step; a track follows its route past every deleted bus.
- **Duplicating a bus** copies its devices, values, sends and output. The tracks keep playing into
  the original, so the copy starts silent.
- **Copying tracks with their bus:** the copies of the tracks play into the copy of the bus. A track
  copied without its bus keeps playing into the original in the same project, and into Main in
  another.

## Commands

| Command | Parameters | Does |
|---|---|---|
| `bus.add` | `name` (optional), `tracks` (optional) | Adds a bus after the last bus, and routes `tracks` to it. Answers with its `track` id and `name` |
| `track.setOutput` | `track` or `tracks`, `to` | As today, and `to` may name a bus; `tracks` routes several as one undo step |
| `track.setSend`, `track.setSendMode`, `track.setMixerValues` | as today | `return` may name a bus |
| `track.moveTo`, `track.move` | as today | Move a bus among the buses; any other place is an error |
| `track.delete`, `track.cut`, `track.copy`, `track.paste`, `track.duplicate`, `track.rename`, `track.setColor` | as today | Work on a bus as above |

Each edit is one undo step, and the CLI, MCP and the window run the same commands. `project.tracks`
gives a bus the role `bus`. `track.group`, `track.folder`, `track.setGroup`, `track.setArm`,
`track.freeze` and the clip commands refuse a bus with a message that says it is one. There is no
`bus.remove` or `bus.rename`: the track commands do both.

## In the project file

A track has `bus`, written only when true, in a new version of the
[`.suhina` format](suhina-format.md). Its channel has the role `submix`, as a group's.

- A file is refused as damaged when a bus has no channel, a channel of another role, a parent, a
  track inside it, or clips.
- An older file has no buses and opens and sounds as before. A group it holds without tracks stays a
  group.
- **DAWproject:** a `submix` channel whose track has no tracks inside is read as a bus, and a bus is
  written as one, so it survives a round trip.
- **Other imports** keep making groups as they do now.

## Not yet

- Turning a group into a bus, or a bus into a group.
- Buses inside folders.
- Reading shared mixer inserts of an imported `.flp` as buses instead of groups.
- A bus as the source of a recording (#987).
- A bus's own output pair on the audio device.

## Checks

- **Engine, offline:** a bus fed by outputs from tracks in different groups equals a group with the
  same tracks, sample for sample; a track that reaches a bus through its output and a send is summed
  once per path; a bus into a bus into a group; a lookahead device on a bus keeps an impulse on
  another track aligned; solo and mute both ways.
- **Session:** each command with its undo and redo; every refusal above, loops through outputs, sends
  and both; deletion of a chain of buses; copies inside a project and into another one.
- **Files:** a round trip; an older version; each damaged case; a DAWproject round trip.
- **Window:** *Insert bus*, *Route to new bus* on a selection, a grayed target and its reason, the
  first send into an empty bus, *Hide buses*.
