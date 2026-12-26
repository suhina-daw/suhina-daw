---
description: How Suhina uses an optional component it does not ship — the manifest and the licence it must carry, adding and listing one, what the user sees, and what happens when an extension is missing, crashes or hangs
read_when: extension, add-on, optional component, extension manifest, extension.json, model weights, licence shown to the user, extensions.add, extensions.list, missing extension, inference runtime, surface script, Lua runner
type: spec
status: planned
last_verified: 2026-12-26
---

# Extensions

Suhina can use an optional component it does not ship and cannot vouch for: a program that runs a
model, a native inference runtime, a user's own tool. Such a component is an **extension**. The
decision behind it is [ADR 0015](../decisions/0015-extensions.md); this document describes how one
behaves.

- **Sources:** Suhina's own design, from the constraints in [ADR 0015](../decisions/0015-extensions.md).
  The licensing line follows the FSF's GPL FAQ (plug-ins and combined programs, mere aggregation) and
  Blender's add-on licensing guidelines; the process boundary is Suhina's own plug-in host.
- **Builds on:** the out-of-process host and its protocol ([ADR 0006](../decisions/0006-plug-in-hosting.md)),
  the command registry ([ADR 0002](../decisions/0002-commands.md)) and the permission model of patch
  devices ([ADR 0008](../decisions/0008-patch-devices.md) §3).
- **Status:** the manifest, the `extensions.*` commands, the surface programs' supervisor, the
  MIDI router (a running program's claimed ports and its send-backs), and the programs'
  commands, reads and subscriptions are built (`crates/session/src/extensions.rs`,
  `crates/session/src/extensions/`, the claim pass in `crates/session/src/midi.rs`); the
  Settings › Extensions panel is not. First users: stem separation, and controller scripts for
  the Akai APC40 MkII and the Launchkey 61 MK4.

## Terms

- **Extension:** a folder Suhina has been told about, holding a manifest and the program or programs
  the manifest names.
- **Provides:** what an extension offers Suhina, by name and version ("separate a clip into stems").
  A feature command names the extension that serves it.
- **State:** what Suhina knows about it now: `available`, `running`, `missing`, `refused`, `crashed`.
- **Job:** one run of what an extension provides (one separation of one clip), with progress and a
  cancel.

## The manifest

`extension.json` at the top level of the extension's folder.

| Field | Meaning |
|---|---|
| `id` | machine name: `[a-z0-9]` then `[a-z0-9._-]`, at most 64 characters; also the folder's name under `<settings>/extensions/` |
| `name` | display name, at most 128 characters |
| `version` | the extension's own version |
| `provides` | what it offers: for each, an id, a label, and the command namespace it serves (`separation`); a `surface` entry carries no namespace, and marks a surface program ([ADR 0019](../decisions/0019-midi-controllers-and-mapping.md)) |
| `license` | an SPDX id, or `{ "name": …, "text_file": … }` with the rights holder's exact string and a file in the folder holding it |
| `license_source` | the URL the licence was read from |
| `license_checked` | the date it was checked, `YYYY-MM-DD` |
| `source` | where the component comes from: a project URL, or `user-provided` |
| `protocol` | the host protocol version it speaks |
| `programs` | each program: a relative path inside the folder, and its SHA-256 (with `runner` set, the script file; see *Running one*) |
| `ports` | on a surface program: the port name patterns it claims, matched as a controller profile's are (`*` wildcards, case ignored) ([ADR 0019](../decisions/0019-midi-controllers-and-mapping.md)) |
| `runner` | when set (today `"lua"`): the extension is a surface program's script; the `programs` entry is the script file, never started as a process, and Suhina starts the shipped runner of that name with it (see *Running one*) |
| `permissions` | what it may do: `project.read`, `project.write`, `files.write:<folder>`, `audio.read` |
| `credit` | the attribution the rights holder requires, at most 512 characters |

Checked when the manifest is read, with everything capped:

- A missing manifest, a manifest without `license`, or a licence whose text cannot be read as UTF-8
  text → the extension is `refused` and the message names the reason. **No licence stated is a
  blocker, not a blank.**
- A `programs` entry whose file is gone, or whose SHA-256 does not match → `refused`, naming the file
  and whether it is missing or changed.
- `protocol` newer than Suhina speaks → `refused`; older → it runs when the protocol says the older
  version stays compatible.
- A `runner` value Suhina does not ship → `refused`, naming the value and the runners Suhina ships
  (`lua` today).
- Caps, because a manifest is input like any other: at most 32 programs, at most 16 `provides`
  entries, at most 64 `ports` patterns, an id at most 64 characters, a name at most 128,
  `credit` at most 512, and no path that leaves the extension's folder. A manifest that breaks
  a cap is refused with the reason.

## Adding, listing, removing

Commands, the same from the UI, the CLI and MCP ([ADR 0002](../decisions/0002-commands.md)):

| Command | What it does |
|---|---|
| `extensions.list` | every known extension: id, name, version, what it provides, state, licence name, source, and the reason when it is not usable |
| `extensions.add` | takes a folder, checks its manifest, copies it into the settings folder, and returns the licence and the permissions; not a project edit, so it is not an undo step |
| `extensions.remove` | forgets an extension; the user's own files stay where they are. A surface program that is running stops first (within the supervisor's bounded stop), and the store's copy of the folder goes |
| `extensions.info` | one extension in full: the manifest, the licence text, the permissions, the state and the last error |
| `extensions.restart` | stops its program and starts it again (a crashed or wedged one) on what the folder holds now — the manifest is read again, so the restart runs a script whose checksum was checked this run |

- Adding never copies a program into a project and never writes outside
  `<settings>/extensions/<id>/`. The copy is bounded before it can enter the store: at most
  1,024 files, 256 MiB, and 8 folder levels, with a failure naming the cap reached.
- `extensions.remove` refuses while a job of that extension runs, and names the job. A surface
  program is not a job: remove stops the program (the supervisor's bounded stop) and forgets the
  extension.
- Extensions are kept in `<settings>/extensions/<id>/`, where `<settings>` is Suhina's data folder
  (Settings › Projects and backups › Settings folder), which the library's index and the sample
  map's cache also live under. The app, `suhina-cli` and its standalone MCP server read the same
  one. `SUHINA_EXTENSIONS` names another folder instead, for development, and wins over the folder
  whatever front end names one.

## What the user sees

- **Settings › Extensions** lists them with their state, the licence's name and where it came from.
  An extension that is not usable is shown with its reason, not hidden. (Not built yet: the panel
  is a later slice; `extensions.list` and `extensions.info` are the commands it will show.)
- The licence text and the permissions are shown **before** the first time it runs, and stay reachable
  from the same list afterwards. (Not built yet with the panel; `extensions.info` returns both.)
- A feature that needs one says so by name: "`separation` needs the Stem Split extension (separates a
  clip into four stems)". The message says what it provides and where the user can get it, when the
  manifest names a source.

## Running one

- Suhina starts the program as a child process and speaks the host protocol to it; the extension is
  never loaded into Suhina's process ([ADR 0006](../decisions/0006-plug-in-hosting.md)).
- A manifest with `runner` set is a **surface program's script**
  ([ADR 0019](../decisions/0019-midi-controllers-and-mapping.md)). The `programs` entry is the
  script's file, and it is never started as a process: the child process is the runner the name
  `runner` gives, the one Suhina ships, built from this tree and carrying no manifest of its own.
  The runner is a program Suhina ships, not an extension and not a surface program; the script's
  folder is both. The extension's state, its health and its restart
  are the runner process's, and the script's ports fall back to their profiles while that process
  is down. The messages the runner and Suhina say, and the Lua environment and API the runner
  gives a script, are in [surface programs](surface-programs.md).
- **A surface program runs when its device is there.** The store's port scan that matches a
  running program's ports also starts a surface program that is installed, validated and not
  running, the moment the system has a port its manifest's `ports` patterns match — at launch
  with the controller already connected, and later when it is plugged in. What the user
  installed runs for the device it names, without a restart by hand; the program keeps running
  when the device leaves (its ports fall back), and `extensions.remove` is the way a program
  stops for good. (Not built yet: an `extensions.stop` for switching a controller's script off
  without forgetting it.) A start that fails is said once on the extension and not retried by
  the scan until something about it changes.
- Suhina does the parts it owns: decoding the audio, the resampling and the DSP chain around the
  model, placing the result in the project, and the undo step. The extension does the part Suhina may
  not ship.
- Progress is the extension's, passed on as it arrives; cancelling stops the job and drops whatever it
  produced — a half-written result is never placed, and no partial file is left behind.
- An extension that exits, hangs past the deadline, or answers with something malformed fails the job
  with a message naming the extension and the reason. The project is untouched, the transport keeps
  playing, and `extensions.restart` tries it again.
- An extension's job runs off the audio thread and never on it. A job that runs while the project
  plays changes nothing about the mix until its result is placed, as one undo step.

## Not yet

- Downloading an extension or a model, and a registry or store to find one in.
- Trust beyond the SHA-256 in the manifest and the user's explicit add: no signature, no sandbox
  beyond the process boundary and the declared permissions.
- **Enforcement of the declared permissions on a surface program's commands:** they are shown,
  but a program is not yet limited by `project.read`, `project.write`, `files.write:<folder>` or
  `audio.read`, nor by the restrictions an attached MCP agent has. Every command dispatchable by
  the window is reachable until
  [#1725](https://github.com/suhina-daw/suhina-daw/issues/1725) lands.
- Extensions on the audio thread (real-time effects), and extensions that edit the project directly
  rather than through commands.
- Commands of an extension's own outside the namespace its manifest declares.
- Extensions that Suhina ships itself: what ships stays built from this tree and GPL-compatible.
  A surface program's script is the first kind that rides this way: the Akai APC40 MkII's and
  the Launchkey 61 MK4's are unpacked into the library's `Scripts/MIDI/` folder and installed
  into the extensions store at start, so the port scan runs each for the device without the
  user adding anything ([shipped scripts](shipped-scripts.md)). The runner a surface script
  names is a shipped program, not an extension (see *Running one*).
