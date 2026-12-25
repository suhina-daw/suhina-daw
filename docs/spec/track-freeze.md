---
description: Freezing a track - its device chain before the fader rendered offline to a cached file outside the project and played instead of the devices, whose plug-ins are unloaded; unfreezing, what the project records, the cache, a missing or stale cache, what stays live, and the commands
read_when: freeze, frozen track, unfreeze, track.freeze, track.unfreeze, freeze cache, CPU load, plug-in load, unload plug-ins, render a track, frozen
type: spec
status: planned
last_verified: 2026-12-08
covers:
  - crates/session/tests/freeze.rs
  - crates/engine/src/freeze.rs
  - crates/engine/src/freeze_tests.rs
  - crates/engine/src/frozen.rs
  - crates/engine/src/frozen_tests.rs
  - crates/session/src/freeze.rs
  - crates/session/src/freeze_tests.rs
  - crates/session/src/freeze_cache.rs
  - crates/session/src/freeze_lock.rs
  - crates/session/src/freeze_render.rs
  - crates/session/src/freeze_cache_tests.rs
---

# Track freeze

A track whose part is finished still costs its plug-ins' processing every block. **Freezing** a
track renders what its devices make into a file once and plays that file instead, so its
plug-ins can be unloaded; **unfreezing** loads them again with their saved states. The track
stays as it is: its clips and devices are kept, only set aside, so a freeze is undone without
loss. It is not a bounce (ADR 0016 item 12), which makes a new clip. Issue
[#1738](https://github.com/suhina-daw/suhina-daw/issues/1738).

## What is frozen

- **A track with a channel**: an audio or MIDI track, its instrument and effects included. A
  group, a return, Main and a folder are not frozen, as Studio mode renders only leaf tracks
  ahead ([ADR 0038](../decisions/0038-rendering-on-several-cores.md) › 6).
- **The chain before the fader**: the track's clips through its devices, with the automation of
  its device parameters. Volume, pan, mute, solo, the crossfader assign and the send levels stay
  live and keep their automation, since they come after the cut
  ([ADR 0038](../decisions/0038-rendering-on-several-cores.md) › 6 cuts at the same place).
- **The arrangement**, from the project's start to its end plus the tail (below). Launcher clips
  on a frozen track are not rendered and do not launch (The lock, below; open question 1).

## The render

The freeze renders with the offline path the export uses (AGENTS.md rule 4;
[export.md](export.md) › Sources), with the node's output taken **before its fader** instead of
after it: no second render path. The render

- runs on a thread of its own, one track at a time, so playback goes on while it renders, and
  reports its progress (`project.tracks` › `freeze`). Unfreezing the track, or undoing the freeze,
  cancels it and leaves no file behind;
- runs the track's plug-ins as an export does, in hosts of their own, with the states the project
  holds. Freezing takes the running plug-ins' states into the project first, so what their editors
  changed is in the render;
- is refused, with a notice, when a plug-in of the chain is not installed, does not start, does not
  take its state or misses a block, since the file would keep that after it is put right. The track
  plays live then, and is tried again once what it renders changes or it is frozen anew;
- renders the track **alone**: a copy of the project (`freeze_project`) holding only the track,
  its channel, the tracks its devices' keys listen to (`docs/spec/sidechain.md`) and what plays
  into those, all into a neutral main channel without devices, so no other track's latency moves
  the file. The copy keeps the LFO mappings whose devices are on its kept channels, so mapped
  parameters render as they do live and a mapping edit makes the key stale. The chain's own latency
  is cut from the start, as an export cuts it, so the file's first frame is the project's first and
  playing it adds no latency;
- leaves out the launcher, names, colors, markers, take lanes, sends and the loop region, which
  are not heard in the arrangement's render of the track;
- goes past the project's end until the output stays below −96 dBFS for 2 s, at most 30 s, so a
  reverb or delay tail is kept;
- is written block by block to a file staged beside its place and moved there whole, so a freeze
  holds in memory one block and the silence of the tail so far (about 2 s), however long the
  track is; a render longer than a WAV file holds (4 GB) is refused;
- is written as 32-bit float WAV at the engine's sample rate, so for devices whose output
  depends only on their input and state the frozen file is the live chain's output bit for bit.

While it renders, the track plays live. When the file is complete, a new graph has a player of the
file in place of the chain ([ADR 0005](../decisions/0005-edits-while-playing.md)) and the plug-ins
are unloaded (below).

## The player

The track's chain runs no devices. Where they would run, the file at the play position goes into
the chain's buffer, over whatever played into the track (its feeders' sound is in the file). All
that comes after is the code of any chain: fader, pan, mute and their lanes, crossfader, sends,
compensation delay, cue, meters.

- **Only a current file plays.** Beside each file the engine keeps the freeze project it was
  rendered from, and every graph that is built compares it with the project's own. An edit that
  changes what the track renders plays it live from that edit's graph on, and no knob, fader or
  envelope message takes the graph's place then. A file on disk that changed, or the setting for
  tones, takes the file out at the next look at the keys.
- **Position.** The file's first frame is the project's, and the player adds no latency. A start, a
  jump and a loop's wrap play the file from there at once, so a note or a tail that began earlier is
  heard from its middle, where a live instrument would start the note again or not at all. What a
  stop, a jump or a wrap cuts off fades out over 5 ms: the devices' own tail is not heard after a
  stop, since they do not run.
- **A new graph while playing** goes on in the file where the old one was. One that changes from
  the live chain to the file fills the delays after the player with what the file held just before,
  so there is no gap.
- **The launcher.** None of the track's clips launches. A scene leaves the track as it is, its stop
  buttons too, so the file plays on. A track frozen while a launched clip plays goes back to its
  arrangement. The track's audio input is not monitored.
- **Sidechains.** A key that listens to the track after its devices or after its fader hears the
  file. One that listens **before its devices** needs the track's clips, which the file does not
  hold, so the track stays live for as long as a track that plays live listens there.
- **Memory.** The file is decoded whole, off the audio thread: 4 bytes a sample and channel, about
  23 MB a minute at 48 kHz, less its silent stretches, which take none. Reading it from disk as it
  plays would need no memory for the length; it is left for when large projects need it.

## The lock

What is in the file cannot be changed while the track is frozen. The commands refuse it, so the
window, the CLI and MCP are held to the same.

- **Locked**: the track's devices with their values, states, order and automation; its clips in the
  arrangement and the launcher with their notes, audio and envelopes; its takes. The error names the
  track: *track "Bass" is frozen: unfreeze it to change its clips*.
- An edit that reaches the track by another way is refused as a whole: time inserted or deleted
  across all tracks, a scene deleted that holds one of its clips, a linked clip on another track, a
  clip moved onto the track.
- **Not locked**: what comes after the file (fader, pan, mute, solo, sends, crossfader, output and
  their lanes), names of the track and its clips, colors, the track's place and group, LFO mapping
  edits (which make the file stale, including the base value a new plug-in mapping records), and
  deleting or duplicating the track. A scene without a clip of the track can be inserted, moved and
  deleted.
- **The whole project's edits** go through and the track is rendered again: the tempo, the swing,
  time signatures, and files found again or collected. So does an edit on another track that plays
  into this one or that one of its devices listens to.
- Undo and redo are not held by the lock: a step back over a tempo edit changes it back, and a step
  back over the freeze unfreezes.
- Launching one of its clips, arming it and opening a plug-in's editor are refused, and editors that
  are open when it is frozen are closed, also while the file still renders. A track whose take has
  not ended cannot be frozen.

## The plug-ins

- The host processes of the track's plug-ins stop once the engine has let go of them, after its
  graph with the player took over, so no sound is cut off.
- The state each had when it stopped is kept for when it starts again, also when the freeze is
  undone. A save holds the states in the project, the ones the file was rendered with.
- Opening a project starts no plug-ins for a frozen track whose file is in the cache. One whose file
  is missing starts them and plays live while it renders. A mapping or parameter-list request for
  a resting plug-in with no cached listing after reopen starts a short background listing probe
  and asks for a retry instead of starting the track's host on the window thread.

## What the project records

The project records only that the track is frozen: a `frozen` flag on the track, in the
document's next format version ([ADR 0010](../decisions/0010-project-files.md) › 3). The render
is derived data and never lives in the project or beside its samples
([ADR 0026](../decisions/0026-project-folder-and-package.md) › 5).

## The cache

- The file is `<settings>/freeze/<key>.wav`, beside the other derived caches. `<settings>` is the
  folder the file library (`browser.json`) is kept in, Suhina's data folder, so a project the
  window, the CLI or the MCP server opens finds the files any of them rendered.
- `<key>` is a SHA-256 hash of the cache's version,
  the sample rate, whether a track with no instrument plays tones, the project the freeze renders
  as it is saved (above: the track and its channel with their
  devices, states and device lanes, the clips and contents on its lanes, the transport with its
  tempo map and time signatures) and each file the render reads by its name, size and
  modification time (by its hash once the manifest of
  [ADR 0026](../decisions/0026-project-folder-and-package.md) › 2 holds one): the clips' audio,
  a sampler's sample, and the amp model or impulse response a device loads, inside device groups
  too. The same track in
  the same state finds the same file again; an edit on another track, a rename or the track's
  own fader does not change it. A later version of Suhina that saves
  it differently finds no file and renders again.
- A frozen track whose file is **missing** (another computer, a cleared cache) or whose key has
  **changed** (a tempo edit, another sample rate) loads its plug-ins, plays live, and renders
  again in the background, as a fresh freeze does. Opening a project never waits for a render.
  The keys are taken once the project has stopped changing from one frame to the next, so a drag
  starts no render on its way.
- An audio file counts as it was when Suhina first took a key with it: it is decoded once, so a
  change on disk while the project is open is neither heard nor in the key until it is opened again.
- A file that cannot be read whole is rendered again.
- **The cleanup** keeps the files within *Space for frozen tracks* (Settings › Projects and backups;
  5 GB by default, about 70 three-minute tracks at 48 kHz). The files that were not read or
  written for the longest go first, never one a frozen track of an open project plays, also when
  those alone take more. The app does it when it starts, after a file was written and when the
  setting changes (a custom number counts once it is typed or its drag has ended), once it is known which files the open projects use. With *No limit*, and in the
  CLI and the MCP server without the app, nothing is removed. A file that went is rendered again
  when it is needed. Unfinished files of a Suhina that was ended go after a day; other files in the
  folder are left alone.

## A frozen track in the app

- **Freeze** or **Unfreeze** is in the track's right-click menu. In the arrangement, on one of
  several selected tracks, it takes every selected one that can be frozen and is in the same state,
  as one undo step (**Freeze selected tracks**).
- The track's header has a mark in both views: a snowflake once its file plays, a ring that fills
  while it renders, an exclamation mark when it could not be rendered. Its hover text says which,
  how far, and why not.
- Each of its clips is under a veil, in the arrangement and in the launcher.
- Its devices are under a veil that takes every click and drag, with *Bass is frozen* and an
  **Unfreeze** button on it. A chain without devices has none.
- What the lock refuses asks *Unfreeze the track?* **Unfreeze** unfreezes the track and makes the
  change, as two undo steps; **Cancel** and Escape keep it frozen. A drag is asked about once it is
  let go, and is not made again: the value refused was one of many.
- Fader, pan, mute, solo, sends and the crossfader assign work as on any track.
- A theme styles the mark and the veils as the element `frozen`.

## Unfreezing

Unfreezing loads the plug-ins with the states the project holds (the states saved when it was
frozen, unchanged since), and the track plays live again once they are loaded; until then the
frozen file goes on playing. The file stays in the cache, so freezing the same state again is
instant. An edit of the track in that time plays it live at once, with the plug-ins that run
already.

## Commands

| Command | Params | Does |
|---|---|---|
| `track.freeze` | `track`: a track id or name, or `tracks`: a list of them | Renders the track and freezes it; refused for a group, return, Main or folder, and for an armed track |
| `track.unfreeze` | `track`: a track id or name, or `tracks`: a list of them | Loads the track's devices again and plays it live |

Several tracks are one undo step, and none is frozen when one of them cannot be.
Both are undoable: undoing a freeze unfreezes, undoing an unfreeze freezes again from the cache.
The CLI and MCP dispatch the same commands (AGENTS.md rule 6).

## Exports

An offline render (`project.export`, `suhina-cli render`, MCP's `project_render`) plays a frozen
track's file in place of its clips and devices, and starts none of its plug-ins: it sounds as what
is heard, and needs neither the time nor the plug-ins.

- The file is the one in memory or the one in the cache under the key of what is rendered, at the
  render's sample rate. Without one (an export at another sample rate than the output's, a tempo
  changed a moment ago, a file that cannot be read) the track renders live, as if it were not
  frozen. An export makes no file for the cache.
- A render that plays the tones of a track without an instrument takes a file rendered without
  them, and the other way round, only when every track with notes in it has an instrument.
- A launcher scene rendered alone and a script of clip launches play every track live; a script
  launches no clip of a frozen track, as the lock refuses it.

## Tests

- A frozen track renders the same as the live chain, bit for bit, for built-in devices, and with
  a test plug-in's hosts unloaded.
- Unfreeze restores the devices and their states exactly; undo and redo cover freeze and
  unfreeze.
- Each kind of edit of a frozen track's clips and devices is refused, changes nothing and makes no
  undo step, and goes through once it is unfrozen.
- Save and reopen keep the track frozen; a missing file and a changed key render again.
- The fader, pan, mute and send levels of a frozen track still change its output.
- All by rendering a fixed number of frames offline, never by waiting (AGENTS.md rule 7).

## Not yet

Built so far: the render, its cache, the `frozen` flag in the project (version 20),
`track.freeze` / `track.unfreeze`, which set and clear the flag with undo and refuse what cannot be
frozen, the player, unloading the plug-ins, the lock, what the app shows, exports and the cleanup. The files are rendered
for the project that plays, in the app and wherever else it has an audio output and a settings
folder. An audio file changed on disk after the project was opened and before its
track was first frozen is rendered as it was decoded, under the changed file's key. A plug-in's own version is
not in the key: after an update that sounds different with the same state, the old file plays until
the track is unfrozen and changed.

## Open questions

1. **Launcher clips.** Rendering each launcher clip of the track to a file of its own would let
   a frozen track launch clips too. Proposed for later: this spec freezes the arrangement only.
2. **Cache size.** Settled: a limit with a setting (› The cache).
3. **Studio mode.** Settled in [#1771](https://github.com/suhina-daw/suhina-daw/pull/1771):
   freeze does not wait for [#1509](https://github.com/suhina-daw/suhina-daw/issues/1509). The
   player is a node of its own at the cut before the fader
   ([ADR 0038](../decisions/0038-rendering-on-several-cores.md) › 6), a source of the track's
   output there that the mixer reads at the play position, and nothing in it takes itself for the
   only thing that can stand in for a chain. Once #1509 lands, a frozen track can become a chain
   rendered ahead whose queue never runs dry, so that the two share one mechanism.

## Sources

Suhina's own design, from its decisions: [ADR 0038](../decisions/0038-rendering-on-several-cores.md)
(the cut before the fader), [ADR 0026](../decisions/0026-project-folder-and-package.md)
› 5 (derived data outside the project), [ADR 0005](../decisions/0005-edits-while-playing.md) (a new
graph while playing), [ADR 0010](../decisions/0010-project-files.md) (format versions) and
[export.md](export.md) › Sources (the node render). No other program was observed for it; the
render's behaviour is measured with Suhina's own offline renders (`crates/engine/src/freeze_tests.rs`).
