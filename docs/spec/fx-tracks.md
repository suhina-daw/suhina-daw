---
description: FX tracks (returns) and buses in the track list - one order that every view shows, moving and grouping them as any track, what a group does to where they play, and the FX tracks kept at the views' edge
read_when: FX track, FX channel, return track place, move return, group returns, returns in a folder, group buses, track order, FX tracks at end, fx_tracks_at_end, docked returns
type: spec
status: current
last_verified: 2026-12-25
covers:
  - crates/session/tests/buses.rs
  - crates/ui/src/interaction/nesting.rs
  - crates/ui/tests/window/fx_tracks.rs
---

# FX tracks and their place

Own design (#1928). An **FX track** is what the project and its commands call a return: a track with
no clips that plays what other tracks send it ([sends and returns](sends-and-returns.md)). A
[bus](buses.md) also sums other tracks' outputs. What an imported project has as a return track or an
effect channel is an FX track here.

This replaces the rule that returns stay out of groups and folders (#1595), and the fixed order of
tracks, buses and returns.

## One order

The project has one list of tracks. The mixer, the Arrangement and the Launcher show it in the same
order, with the same groups, folders and folding, so a track moved or grouped in one of them is so in
all three at once.

- An FX track or a bus is dragged, put in a folder, grouped (Ctrl+G, the menu, a drop on a group's
  header), copied, cut and pasted as any track is.
- Kept in a folder it plays as before: a folder only gathers tracks in view.
- A new track goes before the FX tracks and buses the list ends with, or right after the track it was
  added from; a new bus after the last bus of those; a new FX track at the end.

## In a group

A group is a folder with a bus of its own, so what is put in it plays into it. For an FX track or a
bus:

- It plays into the group, and out of the group again into Main, as other tracks do.
- **An output it was given stays.** One that plays into another bus or group goes on doing so in and
  out of a group.
- **It never feeds itself.** One the group already sends to keeps its output when it is put in that
  group: it stands there and plays past it. A send from a group to something that plays into the
  group is refused, as every loop is.
- **Tracks and the bus they play into, grouped together,** keep their routes: the tracks play into
  the bus and the bus into the group.
- Tracks that all play into one bus and are grouped without it: the group plays into that bus.

## At the edge

FX tracks that are in no group or folder, with no other track after them, stay in sight: fixed
columns beside the scenes in the Launcher, and fixed rows along the bottom of the Arrangement. Only FX
tracks go among the fixed ones.

One dragged among the other tracks scrolls with them and stays there, also as the last of them: it is
dropped on the far side of the last track, or in the empty space after it. The project keeps this
(`track.moveTo` with `atEdge` false, or a target that is not at the edge). It is fixed again when it
is dropped beside a fixed one or on Main, or in the mixer's empty space after the last strip. A new
track goes after the FX tracks put right after the other tracks.

**Settings › Arrangement › FX tracks at end** (`fx_tracks_at_end`, `fixed` or `scroll`) lets all of
them scroll with the others instead. The mixer scrolls every strip but Main's.

## In a file

The tracks are saved in their order. A project file from before version 32 may hold returns among the
other tracks, where no view showed them: they are read after the others.
