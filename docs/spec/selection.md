---
description: The selection an open project carries - the selected track, the selected Launcher slot, the selected clip and the selected device of its chain - as commands and a reading, and the window that shows it
read_when: selected track, selected slot, selected clip, selected device, selection, track.select, slot.select, clip.select, device.select, project.selection, controller focus, mapping selected target, what the knobs control
type: spec
status: current
last_verified: 2026-12-22
covers:
  - crates/session/src/selection.rs
  - crates/session/src/commands/selection.rs
  - crates/session/src/commands/device.rs
  - crates/session/src/devices.rs
  - crates/session/src/commands.rs
  - crates/device-registry/src/lib.rs
  - crates/ui/src/app.rs
  - crates/ui/src/app/actions.rs
---

# The selection

- **Sources:** Suhina's own design, from the command registry ([ADR 0002](../decisions/0002-commands.md))
  and the controllers and mapping design ([ADR 0019](../decisions/0019-midi-controllers-and-mapping.md)),
  whose `selected` track/device targets are "whatever is selected in the window" ([MIDI
  controllers and mapping](midi-mapping.md) › Targets).
- **Status:** current ([#1679](https://github.com/suhina-daw/suhina-daw/issues/1679)). The
  session's own state, the commands, the `project.selection` reading and the window are built: a
  click selects a track and picks a device, a command from the CLI, MCP or a surface program
  moves the highlight and the chain, and both read and set the same selection. The window
  already selects: both views share one track selection (#208), a clip is selected in the
  Launcher or the Arrangement, and a device is picked in the chain; that selection is now the
  session's, so commands, controllers, mappings and agents point at the same one.

## What the selection is

- **One per open project**: the **selected track**, one **selected Launcher slot** on that track
  (empty or filled), one **selected clip** (the slot's, or an arrangement clip), and one
  **selected device** in that track's chain. One state: a click in the window and a command set
  the same selection, so they cannot disagree.
- **Not an edit.** The selection records no undo step; undo and redo never move it, and it is not
  saved with the project. Its commands are project-targeted with the registry's `Change` effect:
  they change something outside the undo history — what the session points at — as the effect's
  own words say. The main channel is among the selectable tracks, addressed as the device
  commands address it (`"main"`).
- **An open project begins with nothing selected**; the window's own habit (selecting as a
  project opens) is the selection being set, not a second state.
- **The window's multi-picks are its own.** Several tracks or devices picked with Ctrl (Cmd) or
  Shift for the commands that take many stay window state; the selection is the one the
  controllers, mappings and agents point at — the launcher's selected track and the device
  picked in the chain.
- **A device inside a group can be selected** by its path, with the same addressing every other
  device command uses (`"2/1/0"` — [`track.devices`](midi-mapping.md) lists the paths).
- **A clip is held by its stable id**, found where it sits now: selecting a track clears the
  clip when it is another track's. A clip moved within its track, in the Launcher or the
  Arrangement, stays selected, and a selected Launcher slot follows it to its new scene; a clip
  moved to another track leaves the clip selection, and the selected slot's own `clip` reading
  follows the slot's contents while the clip selection stays empty. A Launcher slot can be
  selected while empty: `slot.select` takes its track and scene,
  and `project.selection` carries it with no clip, so a surface can make a clip there; a clip
  created, pasted or moved into it becomes selected. `clip.select` takes a clip by id or by its
  track with a scene or arrangement index, or clears the clip with `off`.
- **A presentation folder is a track** with no mixer channel or devices: it can be selected and
  stepped through, so next reaches its first child and previous returns to the folder.

## The commands

| Command | Parameters | What it does |
|---|---|---|
| `track.select` | `track` | Selects that track (id or name). A track that is not the selected one selects its first device (none when its chain is empty) and lets go of its clip; the already-selected track changes nothing. |
| `slot.select` | `track` with `scene`; `off` | Selects that Launcher slot, empty or filled, selecting its track too and its clip when it has one; `off` clears the slot and its clip and keeps the track and device. |
| `clip.select` | `clip` or `track` with `scene`/`index`; `off` | Selects that clip, selecting its track too, or clears the clip with `off` and keeps the track and device. |
| `track.selectNext`, `track.selectPrevious` | — | The next or previous track in the project's order; with nothing selected, the first (next) or last (previous) track. At either end nothing happens, and it is not an error — the mapping spec's rule for a relative target with nothing to point at. |
| `device.select` | `device`, optional `track` | Selects a device on the selected track — or, with `track` named, that track's device, selecting the track too. Naming a device or track that does not exist is refused with its reason, like every other device command, and so is having no track selected and none named. |
| `device.selectNext`, `device.selectPrevious` | — | The next or previous device of the branch the selected device sits in — its track's top-level chain for a device not inside a group. With no track or device selected, an empty chain, or an end reached, nothing happens and it is not an error. |

None of them records an undo step; all of them work from the window, the CLI and MCP, and an
agent attached to the app may run them (the selection is project state, not settings).

## A removal clears it

- When the selected track, clip or device is removed, that part of the selection is gone: the
  window's highlight is gone and `project.selection` answers with nothing for it. A clip moved to
  another track leaves the clip selection too, and the clip selection does not take the clip
  swapped into its old slot. Undoing the removal does not bring the selection back — the
  selection is not an edit.

## The reading

`project.selection` answers what is selected, for a window, a script or an agent to follow:

- `track` — the selected track's id and name, or nothing; `main` is true only for the main
  channel, so a controller can light its Master button without matching a track's name.
- `slot` — the selected Launcher slot's track and `scene`, and its `clip` id (nothing while it
  is empty); nothing when an arrangement clip is selected or no slot is. A surface's 16-step
  sequencer creates a clip in an empty selected slot.
- `clip` — the selected clip's id, track, name, kind (`notes` or `audio`), length, color and
  its Launcher `scene` or Arrangement `index`; nothing without a clip. A surface's 16-step
  sequencer reads it and opens its piano roll with `view.clip`.
- `device` — the selected device's entry as [`track.devices`](midi-mapping.md) lists it: its
  path, kind, id and name, and its parameters. `previous` and `next` say whether a sibling device
  exists before or after it in its branch, for a controller's Device arrow LEDs. A built-in's parameters carry `name`, `group`,
  `min`, `max`, `unit` and `kind` beside `id` and `value` (`continuous`, `integer`, `toggle` or
  `choice`) — the registry held them, and the `.sd` devices' branch of the reading already
  emitted its own `control` — so a controller's knob can take the continuous dials and leave the
  switches to the panel, scale onto the unit and draw the position. A built-in also carries
  `dials`: the parameter ids its knobs can turn — the page the panel shows, its dials left to
  right and top to bottom, then the dials that stay on every page in the panel's section order,
  then the other pages' dials in the panel's order, then every continuous or whole-number
  parameter the panel does not place except its own page and operator, in parameter order — so a
  controller's knobs follow the device's layout, not its parameter order, and Bank pages through
  them. Every continuous parameter is reachable, including a panel that mixes native dials with
  number fields or envelopes. Subtractive uses one fixed order for its 54 continuous and
  whole-number parameters: the compact panel's dials first, then every remaining dial or numeric
  field in the expanded panel, visited quadrant by quadrant (top row left to right, then bottom
  row left to right), with each quadrant scanned row-major (top to bottom, then left to right
  within a row; a short field beside a tall dial shares its row when their bounds overlap),
  independent of the rate-mode fields shown. Subtractive can also store a per-device parameter map
  on the device: `device.setParameterMap` takes the enabled parameter ids in controller order
  (omitting a parameter disables it) and changes only the current map, `device.saveParameterMap`
  saves the current map under a chosen name as a configuration, overwriting one with that name,
  `device.deleteParameterMap` deletes a saved configuration while keeping the current map as
  Custom when it was active, and `device.selectParameterMap` chooses a saved configuration or
  restores the default panel order when its name is omitted. Named configurations are saved as
  JSON in the library at `Parameter Maps/subtractive.json` and loaded into devices when a
  session or device opens, merging with configurations the project carries: library entries win
  same-name conflicts and project-only entries stay, while a save or delete fails instead of
  dropping any configuration past 32, overwriting an invalid, malformed or unreadable file,
  writing more than 512 KiB, or copying a project-only dial id that is not one of the device's
  candidates (the valid library file is left unchanged). Saving keeps configurations the project
  carries when the file is missing; deleting a project-only configuration does not create a file,
  and deleting the last configuration leaves a valid empty map list (or clears the device map
  when its current order matches the default). Undo and redo check that the shared file still
  holds the state the history step expects and refuse a conflicting step without moving the
  history, so one project's undo cannot erase or overwrite another project's later save or delete
  of the same file. Selecting refreshes only the selected device from
  the library, so unrelated frozen devices are untouched. These metadata commands are unheard by
  the playing engine: the controller reading and library file change without rebuilding the
  graph. The device also keeps the current map and its configurations in the `suhina/parameter_map`
  extension with the project. A mapped device's `dials` lists exactly the current enabled
  parameters in order, and its reading carries `parameter_map`, `parameter_map_active` and
  `parameter_map_configs` (named configurations with their enabled parameter lists). The device
  header's Parameter Map button opens its fully expanded panel to edit this map and its
  configurations, and the compact panel below mirrors the numbered overlay in a darker accent.
  Other built-ins keep the compact-panel and parameter-order rule for now. A built-in's dial also carries
  `normalized`: the position its panel's dial shows, 0 to 1, beside `value`. A running plug-in's parameters
  are the ones its generated panel draws, in the panel's order: `name`, `group`, `min`, `max`,
  `default`, `value`, `text`, `steps`, `list` and `automatable`, with `kind` `continuous` for a
  slider and `toggle` for a switch, and with `dials` naming the sliders so a controller's knobs
  turn them in the same order. The value is the project's where it keeps one and the plug-in's
  otherwise; where a project or preset names one parameter id twice, the last value is the one
  the engine plays and the one the reading carries. The list is refreshed in the background as
  the panel's is, and a plug-in that is not running, or has not listed yet, shows the stored
  values. `device.pluginParams` is the fuller report for an agent or a command: it leaves out
  hidden parameters only, while the generated panel also leaves out read-only,
  non-increasing-range and project-hidden parameters (`device.setPluginParamShown`) and stops at
  `MAX_PARAMETERS`; a controller follows the panel's filtered `params` and `dials`. `device.read { track, device }` answers one device's
  same entry, or nothing when the track or
  device has gone: a controller's Device Lock reads its device live while the selection moves
  elsewhere, and releases the lock when that reading becomes nothing. A track name several tracks
  share is still refused as ambiguous, not reported as gone; only a name no track has, or an id
  with no track, is nothing.
- With nothing selected, all four are nothing and the parameters are empty.

### A controller's dials

A controller's knob takes a dial from `dials` and sends `device.setParam` with `normalized`
(0 to 1) — the position its panel's dial shows — instead of `value`. The parameter's own scale
(linear, logarithmic or a gain law) turns it into the unit, and the reading carries the same
`normalized` for the ring, so a logarithmic time or frequency moves smoothly instead of jumping
between the ends of a linear value range. A controller writes a dial's ring only when the dial
changes or the value comes from elsewhere: an absolute encoder's ring write resets its own value,
and writing it during a turn makes the next report jump. A controller maps the page the panel
shows, and a page or operator change in the window moves its dials with it because the reading
carries the page.

The FM Synth is the first such panel: its page 0, operator 1 envelope dials (attack, decay,
sustain, release, initial, peak, by vel and by key) come first, then the always-visible LFO rate
and amount, filter frequency and resonance, Spread, Volume and Random amount dials; banks page
through the rest. The LFO's Rate dial computes its hertz from the stored position, and a
controller's ring uses the same normalized position either way
([FM Synth](fm-synth.md#panel), #1718). Subtractive is the first with an expanded panel to take
its leftover dials quadrant by quadrant from that expanded panel (ten quadrants in five columns by
two rows), row-major inside each quadrant, numeric fields included; its order does not change with
the window's mode fields, and its parameter mapping mode can reorder or disable those dials per
device. Agents cannot run `device.saveParameterMap` or `device.deleteParameterMap`, and MCP
refuses `edit.undo` or `edit.redo` when the next history step would change a library file (direct
and batched calls), while ordinary project history stays available; the commands are unheard
metadata, so they do not rebuild the playing graph.

## The window follows

- A command from the CLI or MCP moves the window: the track highlight, the Launcher slot or
  Arrangement clip, and the device chain's shown device follow at the next frame. An empty
  selected slot shows too. `view.clip` opens the selected clip's editor, in the Launcher or the
  Arrangement as the clip sits.
- A command that moves the selection while a frame is drawn — a surface program's device arrow,
  a CLI or MCP call — is the session's: the frame's end does not publish the window's older
  pick, so the next frame shows the command's selection instead of springing back to it.
- A click that selects a track, a Launcher slot, a clip or a device sets the same selection —
  the window runs the commands, as it runs every action. An empty slot clicked publishes
  `slot.select`, and a filled one `clip.select`. A device or clip clicked on another track
  publishes that track and that device or clip together, not the track's first device.
- Switching between the Launcher and the Arrangement does not clear the selected clip. A clip
  already picked in the shown view becomes the selection, and clearing its slot clears it.
- An empty session selection clears the window's track highlight and device pick when the track
  it showed has gone; a window pick of a track that still exists, such as a folder, is the
  frame's own and stays until it publishes.
- Each open project keeps its own selection, so switching tabs switches it.

## Testing

- The commands and the reading: select, step, read back; the selected track's first device; a
  slot selected while empty, a clip created, pasted or moved there (also after the slot's earlier
  clip went away), and `off` clearing it; a clip selected by id or by track and scene, its
  reading, and `off` clearing it; a clip moved in its track keeping
  its selection and its slot following, a swap not taking the other clip, and a move to another
  track clearing the clip;
  the already-selected track changing nothing; the ends, the empty chain and no selected track
  doing nothing and not erroring; a named bad device or track refused with its reason; the
  built-in parameters carrying `name`, `min`, `max`, `unit`, `kind` and `normalized`, with the
  dials in panel order and a page change moving them; a Subtractive parameter map reordering and
  disabling its dials, saving and selecting named configurations, deleting saved configurations
  (including the active one, undo restoring them, malformed files refused, project-only deletes
  and clearing the last default configuration), with undo restoring the panel
  order, and malformed/unknown/duplicate maps refused; cross-project history conflicts in both
  directions (no file and existing file) refused without moving history or overwriting the other
  project's save; project-only unknown dial ids and over-limit outputs refused without rewriting
  the library; map commands working with a full engine graph queue and updating controller
  readings without rebuilding the graph; agents refused map saves and deletes and undo/redo of
  library-file steps in direct and batched calls while ordinary project undo/redo stays available; a plug-in's generated panel listing its
  sliders as dials, with a switch between them left out and its project's value winning over
  the plug-in's; the reading's `main` flag and its device's `previous`/`next` siblings, in a
  chain and inside a group's branch.
- A removal clearing the selection before a later read, and undo not restoring it, including a
  deleted Launcher clip while its slot stays selected. Stepping through a folder into its child
  and back; Main staying selected.
- The window: a command-set selection showing (the highlight, the slot, the clip and the chain),
  a click changing the reading (an empty slot included), a device or clip clicked with another
  track published together, `view.clip` opening the clip's editor, and a removed track's
  highlight gone after undo.

## Not yet

- The window's multi-clip and multi-track selections as part of the focus; they stay window
  state.
- Stepping into a device group's branches with the next/previous commands (a device inside one
  is selected by path).
- Saving the selection with the project, or naming it in `project.info`.
