---
description: The plug-in host protocol - the control messages, the shared-memory regions and where they live, reconfiguring an instance, and the version history of the protocol, the region, the ARA source and the plug-in catalog
read_when: plug-in protocol, protocol version, hello, load, unload, get_params, set_param, get_param_texts, param_texts, param_changed, open_editor, place_editor, latency_changed, ara_update, reconfigure, shared memory, region version, memfd, OpenFileMappingW, sweep, catalog format
type: spec
status: current
last_verified: 2026-12-29
covers:
  - crates/plugins/src/protocol.rs
  - crates/ipc/**
---

# The plug-in protocol

What the engine and `suhina-plugin-host` say to each other ([ADR 0006](../decisions/0006-plug-in-hosting.md) › 3).
How hosting behaves is in [plug-in hosting](plugin-hosting.md).

## Versions

Both sides refuse a different version: the engine compares the host's `hello` answer, and
`Region::open` refuses a region made by another version. Each change to a message or a layout
raises its version and adds a row here.

**Control protocol** (`suhina_plugins::protocol::VERSION`):

| Version | What it added |
|---|---|
| 2 | `set_state` carries a VST3 controller's state with the component's |
| 3 | parameters: `get_params`, `set_param` |
| 4 | `editor_closed`, unasked |
| 5 | instance numbers: `load` names the instance, and every message about one carries it; `unload` answered `unloaded` |
| 6 | `open_editor` names the window that owns the editor (`owner`) |
| 7 | embedded editors: `open_editor`'s `embedded`, `place_editor` (not answered), `editor_resized` unasked |
| 8 | `latency_changed`, unasked |
| 9 | ARA: `load` may carry a document, `ara_update`, `ara_select`, and `fit_editor` ([ADR 0033](../decisions/0033-ara-hosting.md)) |
| 10 | `memory`, unasked once a second, and `host_memory` |
| 11 | `transport_key`, unasked when Space is pressed in a plug-in's window |
| 12 | ARA: `ara_playback` and `ara_notes`, unasked |
| 13 | ARA: `ara_export` and `ara_import`, a clip's edits carried to another track |
| 14 | `param_changed`, unasked (#828); `ara_playback`'s `cycle` and `cycle_on`; `reconfigure` and `reconfigured` |
| 15 | `open_editor` may carry the `title` of the editor's own window; `editor_title` changes it later (not answered) |
| 16 | `get_param_texts` asks for the plug-in's own text of up to 256 values of one parameter; `param_texts` answers (#1205) |
| 17 | `get_params` marks a parameter whose values are a list of choices (`list`: VST3 `kIsList`, CLAP `CLAP_PARAM_IS_ENUM`), so automation holds only switches and lists (#1482) |
| 18 | `reset_audio` clears a suspended instance's processing state without unloading its preset or editor; answered `audio_reset` |
| 19 | Requires block region 5 so an idle host audio wait can be interrupted without sending a block |
| 20 | `shortcut_key`, unasked when one of Suhina's shortcuts (Ctrl or Alt with a key, a function key, Tab) is pressed in a plug-in's window: the key's name, `ctrl`, `shift`, `alt` and `repeat` |
| 21 | `window_look` (not answered): the colors of the title bar Suhina draws over an editor's own window (`panel`, `text`, `border`, `accent`, each `#rrggbb`) and whether the shortcuts go to Suhina (`shortcuts`); `shortcuts_toggled`, unasked when the title bar's button switches that (`on`) |
| 22 | `place_editor`'s placement carries `menus`: up to four rectangles `[x, y, width, height]` (all zero when unused) of popups open over an embedded editor, which the host leaves visible in the editor's own window |
| 23 | ARA: `ara_changed`, unasked when an edit invalidates a speculative render of the instance's ARA document |
| 24 | `drop_file` hands a file to the open editor's window as a dropped file ([plug-in hosting](plugin-hosting.md) › Presets only the plug-in reads); answered `file_dropped`, or `failed` when the window does not take it |

**Block region** (`ipc::region`): 2, events as fixed 16-byte records with their frame; 3, the
block's followers ([plug-in hosting](plugin-hosting.md) › One round trip); 4, how long each
instance took to process the block, in microseconds, as the host's audio thread measured it
(#1262): the link's own instance in a header word beside the response, on the host's cache line,
and the followers' in an area of 63 words after the followers list, in their order. The host
writes them before it sets the response; the engine reads them once the response answers the
block it sent, also for a block it gave up on, until it sends the next one; 5, a wake counter
separate from the request sequence. Sending a block or cancelling a host wait advances it
before ringing the doorbell. The waiter observes that counter before checking the request
and stop flag, so a cancellation between checking and sleeping cannot be lost. Cancellation
never changes a request or acknowledges a block. **ARA audio source**
(`ipc::source`): 1. **Plug-in catalog** (`plugin-catalog.json`): 7, a VST2 effect's features say
`mono` or `stereo` (the VST2 files of an older catalog are read again); 6 reads the `incompatible`
VST3 entries of an older catalog again, for the Linux bundle folder; 5 clears ambiguous ARA marks
from version 4 and has those VST3 files read again; 4 a VST3 plug-in says whether it supports
ARA; 3 keeps when each file was last read; a catalog in format 2 is read as it is.

## Messages

`reset_audio {instance}` is a control-thread operation on a quiescent audio link.
The host restarts processing on the existing instance using its existing activation
path, retaining parameters, saved state, editor and process identity. It acknowledges
with `audio_reset {instance, latency}` only after the old audio worker has joined
and the replacement is ready. Failure or timeout is reported; the engine must not
resume that instance after an ambiguous reset. This is used when suspending a
project so cached voices and effect tails cannot sound when it is selected again.

Messages go over a local socket or pipe, one JSON object per message with an `op`.

- **The process:** `hello` (the version), `ping`, `quit`.
- **One instance:** `load` names the instance, a number the engine chooses, and every message
  about one instance and its reply carry it: `unload` (answered `unloaded`), state save and load
  (`set_state` with a VST3 controller's state beside the component's), parameters, editors, and
  `reconfigure` (below). An `error` carries the instance of the request it answers.
- **Editors:** `open_editor` names the window that owns the editor (`owner`: a Win32 `HWND` or an
  X11 window id), whether it is `embedded` in it, and the `title` of an editor in a window of its
  own (without one, the plug-in's name, or a CLAP plug-in's id); `editor_title` changes that title and is not answered;
  `window_look` says how the editors' own windows look and whether Suhina's shortcuts pressed
  there go to Suhina, for every editor of the process, once it runs and again when that changes,
  and is not answered;
  `place_editor` puts an embedded editor in the window's pixels and is not answered; `fit_editor`
  asks an embedded editor to take the room it has.
- **ARA** ([ADR 0033](../decisions/0033-ara-hosting.md)): `load` may carry a document,
  `ara_update` changes it, `ara_select` tells its editor the selected clip, and `ara_export` and
  `ara_import` carry a clip's edits to another track.
- **Unasked, from the host:** `editor_closed`; `editor_resized` when a plug-in gives its editor a
  new size; `latency_changed` when a running plug-in reports another latency; `memory` once a
  second, the host process's resident memory, which `host_memory` reads for the control bar's
  total (a host busy with a request still counts, with its last report) and `host_processes` gives with each process's id, for the trace's list of loaded plug-ins ([debugging](../debugging.md) › What it records now); `transport_key` when Space is pressed in a plug-in's window, so the engine starts or
  stops playback; `shortcut_key` when one of Suhina's shortcuts is pressed there, so the window
  runs it, and `shortcuts_toggled` when the button on the window's title bar switches where they go
  ([plug-in hosting](plugin-hosting.md) › Editors); `ara_playback` when an ARA plug-in asks the transport to play, stop, move or
  loop (`cycle`, `cycle_on`); `ara_notes` when the notes it found in a region change; and
  `param_changed` (below), and `ara_changed` when an ARA edit invalidates a speculative render.
  The lines the window shows (`transport_key`, a typed key, a shortcut,
  `ara_playback`, `ara_notes`, `ara_changed`, the ARA analysis and `editor_closed`) wake Suhina's window as
  they are read, so it answers at once even while it is in the background (`set_waker`, #714).
  A `transport_key`, a typed key, a shortcut or an `ara_playback` is taken in on the reading thread before
  the wake, so the frame it wakes already plays, stops or moves.

**Parameters.** `get_params` lists each with its id, name, group, range, default,
current value, the plug-in's own text for it, steps and flags (`list` when its values are a
list of choices: VST3 `kIsList`, CLAP `CLAP_PARAM_IS_ENUM` on a stepped parameter, never for
VST2); `set_param` sets one in its
own range (a VST3 plug-in's normalized, a CLAP plug-in's plain), on a VST3 controller at
once and on the processor (VST3 parameter changes, CLAP parameter events) at the start of
the next block. `get_param_texts {instance, id, values}` asks for the plug-in's own text of
each of up to 256 values of one parameter, in its own range, without setting any;
`param_texts {instance, id, texts}` answers with one text a value, empty where the plug-in
gives none (CLAP `value_to_text`, VST3 `getParamStringByValue`; a VST2 plug-in names only its
current value, so its texts are empty). Automation lanes show these texts for their points
and for a value being dragged (#1205), and a device panel's generated list for the value
automation plays (#1482). The engine side keeps values set since the state was last read and sets
them again after a restart. `param_changed` (unasked, #828) tells the
session what the user moved in the plug-in's editor: the value the plug-in runs with now,
which the session keeps the project's values in step with — no undo step of its own, and
a change since the last save. A VST3 plug-in reports it through the host's component
handler (`performEdit`); a CLAP one comes out with the blocks as output parameter events,
which the host reads after each block (the only way CLAP has: its host params extension
has no call of the kind, and the host does not give that extension today, so its
`request_flush` stays unanswered and a change made while no block runs waits for the
next one).

## Shared memory

The engine's side makes each region
(a link's, or an ARA audio source's, ADR 0033) and the host opens it by an address; the
operating system frees it when both have let go of it, however they end, so a crash or a
kill leaves nothing (`crates/ipc/src/shm.rs`, #805):
- *Windows:* a mapping backed by the page file, named `Local\suhina-ipc-<pid>-<n>-<nanos>`
 (`suhina-ara-…` for a source) in the session's namespace, like the doorbells. The address
 is the name; the host opens it with `OpenFileMappingW`. Nothing is written to `%TEMP%`.
- *Linux:* a `memfd` (`memfd_create`, closed on exec). The address is
 `/proc/<engine pid>/fd/<n>#<token>`, which the host opens as a path while the engine holds
 it; the token is part of the memfd's name, and the host checks that the path is exactly
 the memfd `/memfd:suhina-<kind>-<token>`, so a descriptor number the engine closed and
 reused for another region never opens as the old one. Nothing is written to `/dev/shm`.
- *macOS (and other Unix systems):* a file in the temporary folder,
 `suhina-ipc-<pid>@<start>-<n>`, where `<start>` is the process's start time. A link's file
 loses its name as soon as the host has answered the load that named it (the host never
 opens a link twice); a source's keeps it until the engine drops the source, because a
 restarted host opens the same sources again. The file of a process that crashed before
 then is removed by the first region the next Suhina process makes (`crates/ipc/src/sweep.rs`):
 a pid and a start time name one process for good, so a file goes when no process has that
 pid with that start time, with no lock files, and a live process's files are never taken
 for a gone one's.

The same sweep removes files that earlier versions left on every system
(`suhina-ipc-<pid>-<n>-<nanos>` in `/dev/shm` or the temporary folder, and the
`suhina-ipc-<pid>.lock` files of a first fix's test builds) once no process has their pid. It never errors and never runs on the audio thread; a file it cannot remove is
left for the next start. *Limits:* on Windows a region counts against the commit limit (RAM
and page file) while it lives, as a source of several hours does; on macOS an ARA source's file
stays in the temporary folder for as long as the engine holds the source, by design, so a
restarted host can open it again, and a crash between making a link and the host's answer,
or while a source lives, leaves a file until the next Suhina process starts; an earlier version's file whose pid another process has taken stays
until that process ends.

## Reconfiguring a retained instance

Protocol 14 adds `reconfigure {instance, sample_rate}` and
`reconfigured {instance, latency}`. The engine must quiesce the instance's audio
link before requesting a change. Its shared-memory maximum block capacity is
unchanged; engine block-size changes within that capacity require no new link.
Rates must be finite, positive and at most 768000 Hz.
