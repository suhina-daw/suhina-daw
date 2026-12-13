---
description: Why every action is a command with an id, typed params and snapshot undo, shared by CLI, MCP and UI
read_when: adding a command, undo, redo, command registry, params, CommandSpec
type: decision
status: accepted
built: yes
last_verified: 2026-11-29
covers:
  - crates/session/src/commands.rs
  - crates/session/src/commands
  - crates/session/src/lib.rs
  - crates/session/src/projects.rs
  - crates/session/src/plugins.rs
  - crates/session/src/library.rs
  - crates/session/src/audio.rs
  - crates/session/src/devices.rs
---

# 0002: Every action is a command

- **Date:** 2026-10-11; amended 2026-10-11 to 2026-10-24 (transport, projects, plug-ins, the
  browser, audio, lists, devices, drags, policies), and written as one decision 2026-11-02 (#759)

## Context

Suhina is driven from several places: the CLI, an MCP server for agents, the window and MIDI
controllers. If each of them changed the project in its own way, they would drift apart, undo
would only work in some of them, and an agent could not do everything a person can.

[PhotoCraft](https://github.com/storytold/photocraft) (MIT/Apache-2.0) solves the same problem with a command registry: every menu item,
tool and dialog is a command with an id, a parameter description and a `run` function, and the
UI, CLI, control channel and MCP server all dispatch commands by id. We take the idea, not code.

## Decision

1. **A session and its commands.** The crate `suhina-session` holds a **session**: the open
   project, where it came from, and its undo history. Every change to a session goes through a
   **command**. Layers: `model` (L0) ← `als`, `engine` (L1) ← `session` (L2) ← CLI, MCP, UI.
2. **A command has a stable id** in `area.verb` form (`track.setPan`, `edit.undo`), a short label,
   a parameter description, a kind (below) and a `run` function. Each namespace's commands are in
   a module of their own, `crates/session/src/commands/<namespace>.rs`, with what runs them.
3. **Parameters and results are JSON**, which is what MCP and the CLI speak, and which keeps the
   registry independent of any one front end. Every command's parameters pass one check before it
   runs: no unknown key, every required one there, each of its declared type, with one form of
   error (`clip.move: start must be a number, not "x"`); commands read them through `Args`.
   Besides numbers, texts and booleans there are typed lists (`ParamType::Texts`, `Integers`,
   `Numbers`, `Notes`, `Clips`), and a parameter that names a place on disk has the type `Path`,
   which says what the command does there and by which the MCP server confines it.
4. **One edit, one undo step.** A command that changes the project records exactly one undo step.
   If it fails, or leaves a project that does not validate, the session is restored to how it was
   and the command returns an error; it never panics, whatever the parameters.
5. **Undo is a snapshot of the project** before the change. Projects are small (no audio data), so
   this is simple and always correct. If memory becomes a problem we switch to diffs without
   changing the command interface.
6. **Reading is a command too** (`project.info`, `project.tracks`), so agents discover the project
   the way they change it. `command.list` returns every command with its parameters; front ends
   build their help and the MCP tool list from it.
7. **Nine kinds of command.** `CommandSpec` is generic over what a command runs on, so every kind
   shares one shape, one parameter schema and one `command.list`:

   | Kind | Runs on | Changes the project | Examples |
   |---|---|---|---|
   | **read** | a session | no | `project.info`, `track.devices`, `device.list` |
   | **edit** | a session | yes, one undo step | `track.setVolume`, `clip.move`, `device.add`, `device.setParam`, `device.setAutomation` |
   | **history** | a session | moves through the undo history | `edit.undo`, `edit.redo` |
   | **transport** | the session's attached engine (a `Player`) | no; without an engine, an error that says how to start one | `transport.play`, `transport.setPosition`, `clip.launch`, `launcher.state` |
   | **projects** | `Projects` ([ADR 0007](0007-several-open-projects.md)) | no | `project.list`, `project.switch`, `project.close` |
   | **plugins** | `Projects` ([ADR 0006](0006-plug-in-hosting.md)) | no | `plugin.scan`, the scanned folders, `plugin.setHosting` |
   | **plugin** | one of the session's running plug-ins | no | `device.openEditor`, `device.restart`, `device.pluginParams` |
   | **library** | `Projects` ([ADR 0012](0012-file-library.md), [ADR 0013](0013-sample-map-analysis.md)) | no | `library.*`, `soundmap.*` |
   | **audio** | `Projects`, through the `AudioSystem` and `MidiSystem` traits the front end hands it | no | `audio.devices`, `audio.setOutput`, `midi.setInput` ([ADR 0017](0017-inputs-and-latency.md)) |

   Two transport commands work without an engine, because the session keeps their value and
   sends it to each new player: `launcher.setQuantization`, which is also the Arrangement view's
   grid ([arrangement editing](../spec/arrangement-editing.md) › The grid), and `track.setArm`.
   Adding a plug-in (`device.addPlugin`) is an edit like `device.add`. A successful edit that
   adds something from the browser (`clip.addFiles`, `track.add`, `device.add`,
   `device.addPlugin`) is recorded among the library's recent items by `Projects`, so every front
   end keeps them.
8. **A selection is one command.** A command that acts on mixer strips or arrangement clips takes
   a list: `tracks` (ids or names, as `track.group` takes them) or `clips` (each a track and an
   index as `project.clips` lists them, or a clip id, [ADR 0025](0025-object-identity.md)), at
   least one. The `set` commands take the value each item gets, the `adjust` commands how far each
   moves, so a selection keeps what is between its members ([arrangement
   editing](../spec/arrangement-editing.md) › Selecting clips and Volume, pan, mute and solo).
   A device is addressed by its track and its index in the chain (`device`, from 0, as
   `track.devices` lists them), a parameter by its stable id ([ADR 0004](0004-built-in-devices.md))
   or a plug-in's parameter id.
9. **One drag, one undo step.** A value dragged in the window is heard while it moves, so the
   window runs the command on every frame of the drag
   ([#313](https://github.com/suhina-daw/suhina-daw/issues/313)). Every command a control can drag
   takes one optional **`gesture`**: an id of 1 to 128 bytes the caller picks
   ([#1146](https://github.com/suhina-daw/suhina-daw/issues/1146)). The session keeps the open
   gesture: calls with it make one undo step, which opens with the gesture's first change. It
   ends with `history.endGesture {gesture}`, on any other edit, on a call with another gesture,
   and on undo or redo (which end it first, then undo or redo it as one step). A gesture may span
   tracks and commands (a selection's faders, a pad setting two values). A command whose calls
   build on the last (`automation.insertShape`, `simplify`, `smooth`, `scaleRange`: its policy's
   `gesture_replaces` names the parameters it changes live) replaces the gesture's last change
   when that was a call of the same command on the same target (the same parameters but those):
   it starts from the project as it was before that run of calls, so a slider's live value
   replaces the one before and what the gesture changed earlier stays. A call of it on another
   target, or after another command's change, adds to the step like any call (going back to
   the first target after that builds on its earlier result), so give each target's slider a
   gesture of its own. A command that sets a value needs no such thing. The
   window sends every frame of a drag with a gesture named after its control and ends it once no
   mouse button is down, so a drag closes on mouse up; a double-click reset is a step of its own.
   (This replaces `continue`, `replace` and `continuous`, which had a rule each.) Every effective
   update marks the project changed, after a save mid-gesture too. A drag can send graphs faster
   than the engine takes them ([ADR 0005](0005-edits-while-playing.md)), so a call with a gesture
   whose graph does not fit (its queue is full, or the stretch thread is busy) is not an error:
   the project keeps the value, and `Session::catch_up_player`, which the window calls every
   frame, sends it again until the engine has it. Any other failure, such as a project the engine
   cannot build, is the call's error, in a gesture or not, and is not tried again. A call that
   joins its gesture and only sets a device's values (`suhina_session::VALUE_EDITS`:
   `device.setParam` and `device.setParams`) keeps and compares that device's values and lanes instead of a snapshot of
   the whole project, and is not checked against the project again: the gesture's first call made
   the undo step, and values are nothing the check looks at. In a large project the snapshot,
   check and comparison cost 15 – 21 ms a call, so a drag ran at half the display's rate; the
   window likewise keeps the Arrangement view's timeline after such a call and takes only the
   values into its lanes (`Params::follow_values`) instead of building it again.
10. **Lists count from 0.** A position in a list a command reports or takes counts from 0:
    scenes, tempo changes, markers, automation points, notes, devices, clips by index and a take's
    pieces ([#763](https://github.com/suhina-daw/suhina-daw/issues/763) › 1). Scenes, tempo
    changes and take pieces counted from 1 before 2026-11-03, and so did the `.suhina` file's
    launch mappings before version 8. A number that names a place in the music or is part of a
    name keeps how it reads: bars from 1, a follow action's `jump N`, a scene's name (a new
    project's are "1", "2", "3"), a take's number ("Take 3"). The window shows scenes from 1 and
    converts at the command. Scenes have no exception, though the window numbers them: most
    commands come from agents, and one rule with none is the one they cannot misremember, where an
    exception is a wrong scene played without an error whenever it is forgotten. A scene's name is
    text and its place a number, so `"1"` and `1` stay apart, and `project.launcher` lists each
    scene's place, id and name side by side. A scene parameter also takes `{"id": n}`, and a
    result that reports a scene gives its `scene_id` beside it (#1156), as other lists' items do. (#1149 counted scenes from 1 for a day, 2026-11-03, and
    went back before it merged.)
11. **What a command runs on and what it does are two things.** A spec's `kind` is a `Target`
    (one project, the open projects, the plug-ins, a running plug-in, the library, audio and MIDI)
    and an `Effect` (read, edit with an undo step, history, transport, or a change outside a
    project's undo history), where they were one list that mixed the two
    ([#764](https://github.com/suhina-daw/suhina-daw/issues/764) › 12). `command.list` gives
    `target` and `effect` in place of `kind`.
12. **A command's rules are on its spec.** What follows from a command beside its work is in its
    `CommandSpec`'s `policy` ([#764](https://github.com/suhina-daw/suhina-daw/issues/764) › 1),
    not in lists of ids in other crates: whether the player hears an edit (`heard`), whether a
    backup comes first (`critical`), and whether an agent may run it (`agents`; for example,
    agents may scan and list plug-ins but not add or remove the folders a scan runs code from).

## Consequences

- New behaviour starts as a command with tests, then gets a UI. The UI never edits the model
  directly.
- Command ids are part of the public interface for agents; renaming one is a breaking change.
- The registry is the only list of commands: [`docs/commands.md`](../commands.md) is generated
  from it (`suhina-cli commands --markdown`) on `main` after every merge.
- Suhina does not write `.als` (there is no writer). A session opened from a Live Set is saved
  as a Suhina project (`.suhina`) with `project.save` and a path ([ADR 0010](0010-project-files.md)).
