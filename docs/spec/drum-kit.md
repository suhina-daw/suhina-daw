---
description: A drum kit in Suhina: 128 pads in eight banks, each a device chain with a note, velocity range, choke group and outgoing note, post-fader sends to shared returns, a collapsible pad mixer, sample replacement audition, MIDI bank sync and pad follow; commands, project and preset format
read_when: drum kit, drum pad, pad note, choke group, outgoing note, pad send, shared return, pad mixer, sample replacement, pad controller
type: spec
status: draft
last_verified: 2026-12-31
covers:
  - crates/model/src/groups.rs
  - crates/project-file/src/lib.rs
  - crates/engine/src/group.rs
  - crates/session/src/device_groups.rs
  - crates/session/src/commands/pad.rs
  - crates/session/src/commands/effect_returns.rs
  - crates/session/src/commands/sample_replace.rs
  - crates/session/src/group_presets.rs
  - crates/session/src/sample_audition.rs
  - crates/session/src/midi.rs
  - crates/automation/src/confine.rs
  - crates/automation/src/server.rs
  - crates/ui/src/detail/detail_view/group_panel.rs
  - crates/ui/src/detail/piano_roll/clip.rs
  - crates/ui/src/detail/device_canvas.rs
  - crates/ui/src/app/drops.rs
  - crates/ui/src/app/pad_controller.rs
---

# Drum kit

A drum kit is a device group ([device groups](device-groups.md)) with 128 **pads**: eight banks
of sixteen, one for each MIDI key from 0 to 127. From the outside it is one instrument on a track,
shown as a four-by-four grid that scrolls through the banks. Inside, a pad is a branch: a device
chain with optional MIDI effects before its instrument (a Sampler by default), audio effects
after it, its own level, pan, mute and solo, the MIDI key and velocity range it plays, a choke
group and an optional outgoing note. A pad can layer another pad's chain in a nested instrument
group. A kit also has up to four shared effect **returns**; each pad has a post-fader send to
each return.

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
| `choke` | 0 … 16 | 0 | its own choke group; 0 clears it (an instrument that declares a choke group, such as Drum Synth's Hi-hat, supplies its group when this is 0) |
| `out_note` | 0 … 127, or absent | absent (pass-through) | the outgoing MIDI note sent to the pad's instrument; trigger ranges, choke and matching always use the incoming key |
| `sends` | 0 … 1 each, at most the kit's returns | empty (all dry) | post-fader send levels into the kit's returns, by return index |

`DeviceGroup` gains `returns: Vec<ReturnChain>`, at most `MAX_RETURNS` (4), only on a drum kit.
Each `ReturnChain` has a `name`, linear `volume` (default 1.0), `mute` (default false) and an
effect chain `devices`. A return holds effects: built-in effects, `.sd` effects, effect plug-ins,
Faust effects and effect groups; an instrument, a MIDI effect or a nested drum kit is refused
before playback. Returns never feed one another or another pad's chain, so no routing loop can
form. Toml-like optional
`extensions` stay on the return as on branches. A return device is addressed in a device path as
branch `128 + return_index`: with the kit at path `0`, return 0's first device is `"0/128/0"`.
`device.add`, `device.setParam`, `device.remove` and the other path commands work on return
devices like any others, subject to the return rules.

Pad `n` starts on key `n`, so the kit covers every MIDI key; `pad.setNote` moves one. Ordinary
groups keep the defaults, so every existing project sounds as it did. A drum kit is an instrument
even while all its pads are empty: it takes the track's notes, produces silence if nothing plays,
and a track can hold only one instrument (a drum kit included).

`Branch::pad(name, key)` makes a pad that plays exactly one key; `Branch::plays(key, velocity)`
says whether a note plays it, using the shared `velocity_step` rounding (a positive velocity is at
least MIDI step 1). `Branch::is_unused_pad(index)` recognizes a fresh, untouched pad: default
name, ranges, level and pan, no choke or outgoing note, zero sends, and one untouched silent
Sampler with its default root and playback. `Device::drum_kit(name, pads)` makes the device. A
channel holds at most `MAX_DEVICES` (512) devices counting every pad, return device and effect, so
128 pads and an effect on each fit.

The project file writes `"drum_kit": true` on the group and writes a branch's range fields,
`out_note` and `sends` only when they differ from the defaults; it writes `returns` only when
there are any. Project version 27 holds drum kits; a kit without returns, sends or outgoing note
fields loads with sends off and pass-through notes. The same fields are in drum kit presets.

## Routing and active pads

Before a block runs, the group copies the notes to each branch:

- A pad hears a note-on only when its key and velocity ranges contain it. Every other event
  (`Off`, `AllNotesOff`, controllers, pitch bend, pressure, scale and channel) reaches every
  branch, so a note-off never hangs when ranges overlap or a pad's range changes while a note
  sounds. A pad's leading MIDI effects run over its routed events before its instrument; a pad
  with no instrument after its MIDI effects is refused.
- With `out_note`, the pad sends its instrument that note instead of the incoming key, for both
  note-on and note-off. The trigger key range and Sampler root stay as they are (unlike
  `pad.setNote`); the Sampler pitches its sample from its root to the outgoing note, and layered
  pads each match the incoming key and velocity while mapping their own outgoing note. A note-off
  releases the outgoing note its note-on started, matched by incoming key and branch, so two
  incoming triggers mapped to the same outgoing pitch release independently. A note-on with
  velocity 0 maps as a release on the outgoing note. A choke or all-notes-off clears the held
  outgoing notes; a note-off for a key that was never held still follows the pad's outgoing note.
  The MIDI channel marker travels with each mapped event as before.
- A note-on that a pad in choke group 1 … 16 plays puts an `AllNotesOff` at the same frame before
  it on every branch of that group, the playing pad included. The pad's own previous tail is
  cut, and a closed hi-hat cuts an open one. A pad not in a choke group is never cut, unless an
  instrument in its branch declares one (`Device::choke_group`), which supplies the pad's group
  when the pad's own choke is 0; a pad's own choke group takes precedence. Drum Synth's Hi-hat
  is the first such instrument (Choke Group 1 … 4), so two Drum Synth hi-hats on pads of the
  same kit cut each other when their Choke Group matches; through a nested instrument group
  (a layered pad's `Layers` group) the first branch that declares a choke group supplies the
  pad's group. A nested drum kit declares no choke group to the group that contains it: its
  pads' choke groups stay inside the kit. Choke matching uses the incoming key and velocity,
  not the outgoing note.
- A MIDI channel marker travels with the event it belongs to, including the `AllNotesOff` a choke
  inserts and the note-on after it. A branch that filters out a note-on drops its marker too, so
  it cannot put the next event at the same frame on that channel.
- Note-ons can play several pads at once when their ranges overlap, so layered pads and wider
  zones work without a second rule.

**Active pads.** Empty pads, including a default Sampler with no sample, stay addressable in the
editor, commands and presets, but the engine skips them completely: no branch buffer, event
filtering, delay, DSP or mix work runs for a pad that cannot sound. Preparation builds the active
list outside the audio callback; a configured instrument, an effect or a loaded Sampler keeps its
pad active. Notes and choke mapping still see all 128 zones, independently of which pads run, so a
note sent to an empty pad does not start a silent Sampler. Loading, clearing, moving and swapping
pads (and undoing and redoing them) update the active set through the prepared graph swap, with no
allocation or lock on the render thread. Branches that keep their device identities keep their
running chains and tails when the graph is swapped, including a pad moved to another slot.

**Sends and returns.** Each pad's post-fader output (after its volume, pan, mute and solo) feeds
each return scaled by that pad's send level. Returns sum their inputs, run their effect chains,
apply their own volume and mute, and are added to the group's output. A muted or solo-excluded pad
sends nothing (its fader is zero), while a muted return keeps its effects running but adds
nothing. The group latency is the slowest pad plus the slowest return: pads and returns are
delayed so they line up; the first return input waits for the slowest pad's alignment, and the
direct output waits for the slowest return, so all paths arrive together. A kit with no returns
has the old latency and bit-identical output. A return with no devices passes its input through,
and return tails keep running when all pads are cleared or silent.

A pad's volume and pan scale its output as a branch's do; its mute and solo are the group's branch
rules. A return's mute and volume are its own; returns are not pads and do not take part in pad
soloing. A pad's send is taken after its branch gains, so muting a pad silences its sends too. A
live send change ramps like the pad's gains instead of stepping at a block boundary.

The group is an instrument: it has no dry signal, its mix is fixed at 1, and it reports the
latency of its slowest path like any group.

## Commands

Every edit is one undo step and is shared by the UI, CLI and MCP:

| Command | What it does |
|---|---|
| `device.addDrumKit {track, position?, name?}` | Adds a kit with 128 pads, one for each MIDI key from 0 up; each pad holds a Sampler whose root is the pad's note and which plays one-shot. The kit goes after the MIDI effects that lead the chain, as an instrument does; `position` puts it elsewhere (still subject to the chain rules). On the track itself it takes the instrument's place, keeping the effects after it, and the result's `replaced` names it. |
| `pad.setNote {track, device, pad, key, gesture?}` | Makes the pad play exactly `key`. A Sampler on the pad whose root was the old note follows it, so its sample keeps its pitch; `gesture` joins a drag. |
| `pad.setVelocityRange {track, device, pad, low, high, gesture?}` | Sets the velocities the pad plays, from 1 to 127 with low at most high; `gesture` joins a drag. |
| `pad.setChoke {track, device, pad, choke}` | Sets the pad's own choke group 1 … 16, or clears it with 0 (the pad still joins the choke group its instrument declares). |
| `pad.setOutNote {track, device, pad, note?}` | Sets the outgoing note sent to the pad's instrument (0 … 127), or leaves it out/`null` for pass-through. Takes a `gesture` for a drag. |
| `pad.addReturn {track, device, name?}` | Adds an empty shared return (at most 4); every pad gains a send to it at 0. |
| `pad.removeReturn {track, device, return}` | Removes a return and drops its send from every pad. |
| `pad.renameReturn {track, device, return, name}` | Renames a return. |
| `pad.setReturnVolume {track, device, return, db}` | Sets a return's output gain in dB (at most +6, below −150 silent); `gesture` joins a drag. |
| `pad.setReturnMute {track, device, return, mute}` | Mutes or unmutes a return; its effects keep running. |
| `pad.setSend {track, device, pad, return, amount}` | Sets a pad's post-fader send to a return, 0 (dry) to 1; `gesture` joins a drag. |
| `pad.loadSample {track, device, pad, path}` | Loads a sample into the pad's Sampler in one undo step. An empty pad first gets a Sampler at the pad's note with one-shot playback after any leading MIDI effects; a pad whose instrument is not a Sampler is refused. |
| `pad.clear {track, device, pad}` | Removes the pad's devices in one undo step; its note, ranges, choke group, outgoing note and level stay. |
| `pad.move {track, device, pad, to, destinationKey?}` | Moves the pad's chain, name, level, pan, mute, solo, ranges, choke group, outgoing note and sends to an empty or untouched pad in one undo step. On an empty pad the source note travels unless `destinationKey` is true; on an untouched pad the chain takes the destination's key and its Sampler root follows it. The source becomes an empty pad at its own index and default note. Device ids and macro mappings stay with the devices. |
| `pad.copy {track, device, pad, to, destinationKey?}` | Copies the same pad settings, sends and chain to an empty or untouched pad in one undo step, with new device ids; the destination is retuned on an untouched pad or when `destinationKey` is true. A configured destination, including a cleared pad with edited settings, is refused. |
| `pad.layer {track, device, pad, to}` | Moves the source pad's device chain into a nested `Layers` instrument group on the destination pad, alongside the destination's chain, in one undo step. The destination pad keeps its key, velocity range, choke, outgoing note, level, pan, mute, solo, name and sends, which apply to all layers; each layer keeps its chain (MIDI effects, instrument, effects and automation) and the source pad's name, while the source pad's own settings are dropped. A Sampler on the source whose root followed its key follows the destination key. The source becomes an empty pad at its own index and default note. Layering onto a pad that already has a `Layers` group as its only device adds a branch there, up to 16 layers. An empty source or destination is refused. |
| `pad.swap {track, device, pad, to}` | Swaps two pads' chains, names, levels, pans, mute, solo, velocity ranges, choke groups, outgoing notes and sends in one undo step. Each slot keeps its key range; a Sampler root that followed its old key follows the destination key. |
| `branch.rename`, `branch.setVolume`, `branch.setPan`, `branch.setMute`, `branch.setSolo` | The pad's name, level, pan, mute and solo, as for a branch. |

`branch.add`, `branch.remove` and `branch.duplicate` are refused on a drum kit: it always has its
128 pads. `device.ungroup` is refused too, since the sum of 128 pads is not a serial chain. A kit
may be copied, moved and saved as any device group can.

`device.loadSample` takes a device path, so a pad's Sampler (`"0/37/0"` is the Sampler on pad 38)
loads a sample as a Sampler on the track does; the Sampler panel inside a group uses the same
path. Return devices are addressed after the pads (`"0/128/0"` is return 0's first device), and
`track.devices` lists a kit's `returns` with their names, volume, mute and device paths.

**Dropping devices on a pad.** An instrument dropped on an empty or untouched pad inserts there
(and replaces an untouched silent Sampler, keeping the pad's key/note and siblings); an effect
dropped on a pad with an instrument appends after it; a MIDI effect dropped on a pad goes among
the MIDI effects leading its chain, before the instrument. A pad with a configured chain refuses
a replacing instrument, and an effect or MIDI effect on a pad with no instrument is refused. The
drag label says `Insert`, `Replace Sampler`, `Add`, or the reason it is refused before the drop
commits. Stale targets and invalid drops leave the project unchanged.

**Auditioning a replacement sample.** `pad.beginSampleReplace {track, device, pad}` enters a
temporary replacement session on a pad whose instrument after any leading MIDI effects is a Sampler, or an empty pad, and returns a
`token`. `pad.previewSample {track, device, pad, path, token?}` decodes a candidate and loads it
into the pad's Sampler temporarily through the whole chain, without an undo entry; the token
refuses a stale decode after the audition moved on. The preview is heard beside the project: it
changes neither the open project, its undo history nor a saved project until accepted. The target
is rechecked when the candidate arrives: a changed/removed pad, a changed project target or a
removed instrument rejects the preview and leaves the project unchanged. `pad.acceptSampleReplace`
commits the preview as one undoable change from the original sound, keeping the pad's effects,
routing, note, choke and siblings; `pad.cancelSampleReplace` restores the original sound with no
undo entry and removes no other work. `pad.sampleReplaceState` reads the active session. A frozen
track refuses the replacement commands, and an unreadable candidate changes nothing and leaves the
previous preview in place.

## Piano roll

On a track whose instrument is a drum kit, the piano roll shows one row for each pad with a
sample or another playable instrument (a Sampler with a sample, an instrument, a layered pad),
named by its sound: a sample's file name without its extension, another instrument's name, or
the layer count. Untouched pads with an empty Sampler are hidden, even with no notes in the clip;
a track with no populated pad has no rows. Each row is tied to its pad's trigger key, across
gaps between pads and every bank, so drawing on it stores that key and plays the pad. Replacing a
sample updates the row's name, clearing a pad removes its row, and Undo restores it; notes on a
hidden row stay in the clip. Other tracks keep the regular piano roll keyboard.

## Panel

A drum kit's panel in a row of devices is 300 px wide and as tall as every other device's
compact panel, whatever it shows, so picking a track with a kit never moves the detail area. Its
pads are a four-column grid. Four rows are visible at a time and share the height left under the
bank buttons (and under the macro knobs, once a macro maps a parameter); a row of eight bank
buttons jumps a bank, and the wheel over the grid and its scroll bar move through the 128 pads.
Each pad has an edge of its own (`button[kind="pad"]`), and one that can sound is filled lighter
than an empty one. Each pad shows its number, its
note in the accent color, and its sound: the sample's file name, nothing for a Sampler
with no source or a pad with no device, another instrument's name, or a layered pad's
layer count ("2 layers"); its `[selected]`
state follows the branch whose chain the detail area shows. Clicking a pad selects it, sounds it, and shows its chain after
the panel. The **play button** at a pad's lower right (`button[kind="pad-play"]`) sounds the pad and
leaves the selection alone; on a pad with nothing to sound (empty, or a Sampler with no sample) it
is dim, and a click there picks the pad. Dragging a pad moves its chain onto an empty or untouched pad (onto the destination
slot's key), drops it to swap with an occupied pad, with Cmd/Ctrl held copies it to an empty or
untouched pad, and with Alt (Option on macOS) held layers it onto another configured pad. Copy
never silently overwrites configured edits, including a cleared pad whose settings were edited.
A single undo step covers each gesture. The right-click menu mutes, solos, picks a choke group,
edits the trigger note, velocity range and outgoing note (with Note, Low and High sliders and
Same as trigger), starts sample replacement, clears the pad's chain, and still carries the
device preset menu.

A sample dragged from the browser, the sample map or the operating system onto a pad:

- For a top-level kit, before release, the pad under the pointer that can receive the sample is
  outlined in the drop target color with a tinted wash, distinct from the selected and sounding
  pad; moving to another pad moves the highlight, and leaving, cancelling or releasing clears it.
  Hovering a bank button while the sample is dragged jumps the grid to that bank, so the sample
  can be dropped on a pad there.
- loads into a Sampler first on the pad through `pad.loadSample`, in one undo step, or
- onto an empty pad, adds a Sampler at the pad's first place and loads the sample into it in the
  same `pad.loadSample` command, still one undo step.
- A map drag can carry a selection: the samples fill the pads from the one dropped on, up to the
  end of the kit.
- While a temporary sample replacement is open on that pad, the dropped sample is decoded on the
  worker and previewed through `pad.previewSample` instead; the panel shows an audition bar with
  **Accept** and **Cancel** for the selected pad, over the pads and in the macro knobs' place.

A pad whose first instrument after any leading MIDI effects is not a Sampler is left alone; its own instrument and effects are
edited in its chain. A drum kit inside another group is filled from the Sampler panel its pad
shows, because the pad drop addresses a kit on the track; its pad grid neither registers drop
targets nor highlights during a sample drag.

**Mixer** in the panel's header opens the pad mixer and the kit's returns beside the pads, each a
column within the panel's height, which makes the panel wider and never taller. In the stacked
layout, whose column scrolls, they open under the pads instead. The returns are listed with their
name, effect names, level, mute and remove, and
an **+ Return** button while there is room for another return. The
mixer lists populated pads (untouched/empty pads hidden by default, with a
**Show empty pads** toggle that keeps every pad's real address); each strip has the pad's name,
level, pan, M and S, plus a send slider for every return. Every control runs the existing
`branch.set*`, `pad.setSend` and return commands, so the grid, mixer, automation and device panel
read one source of truth. Clicking a mixer row or changing any of its controls selects its pad's
chain and scrolls the grid to show its bank; selecting a pad in the top grid (or through MIDI
follow or a pad controller) scrolls an open pad mixer to its strip when the strip is listed, by
the least scroll needed, without turning on Show empty pads or moving the mixer under manual
scrolling or a control drag; mute, solo, level and pan update everywhere. Beside the pads it shows
as many strips as fit the panel's height (eight, or four with their sends), under them at most
eight; the rest scroll.

The panel keeps the group header (switch, name, Gain and remove). Mix is hidden for a drum kit
because an instrument group has no dry signal.

## Presets

The device menu separates **Device name** (Enter renames the kit) from **Preset name**
(initially blank, Enter saves the preset). Built-in devices use the same fields.

A kit is saved as a **drum kit preset** from its panel (**Save as preset…**) or with
`device.savePreset {track, device, name}`. An MCP agent's read root covers the preset's
samples, Faust sources and file-backed device files (NAM models and cab IRs), as it covers the
preset file itself. The file is
`Presets/drum-kit/<name>.drum-kit.preset.suhina` in the library, in the group preset format
([device groups](device-groups.md) › Presets): `format` `"suhina-device-group"`, `version` 2, the
name, and the group's device as the project file writes it, with the source's ids forgotten. A
version 1 preset's bowed-string devices and macro mappings move onto the compact controls when
read. A
preset is capped at 16 MiB, checked when it is written and before it is read. The kit is written
as it is heard now: a running plug-in's editor changes are in the preset's state, while the open
project keeps the state it had.

`device.add {preset}` adds the kit to a track, replacing its instrument on the track itself as an
instrument add does, and `track.add {preset}` makes a MIDI track named after the preset's root
name. The kit device takes the preset's root name, which its header shows, as the track does;
hovering the title says "Preset of Drum Kit". The browser lists saved kits under
**Instruments › Drum Kit**, where a saved kit's row
offers **Delete** as any user preset's row does (`device.deletePreset`). The kit's pads, ranges,
choke groups, outgoing notes, sends, returns, devices and effects travel in the preset; each pad's
sample is written by the file it plays from (an absolute path), not copied. A pad's sidechain key
is not written: it names a channel of the source project. Loading decodes those files; a missing
one leaves its pad silent and is named in the command's `missing` list by the path the pad stores,
so `project.relinkFiles` can find it later. A plug-in the machine does not have comes in with its
state kept and is named in `missing_plugins`. Ordinary device groups cannot be saved as presets
yet.

## Opt-in pad controller sync and MIDI follow

Two settings under **Settings › MIDI** are off until enabled:

- **Pad controller follows bank** (`pad_controller_sync`): a supported 4 by 4 pad controller
  sending MIDI notes 36–51 (the sixteen pads in reading order) plays the sixteen keys of the
  visible 4 by 4 drum bank instead of its own note numbers. With bank 1 shown, notes 36–51 play
  keys 0–15; with bank 8 shown they play keys 112–127; row scrolling and bank changes update the
  mapping to the keys displayed now. Notes outside 36–51 and sources without a MIDI port (the
  computer keyboard) retain their original notes. A note-on held while the bank changes is
  released on its original mapped key before the mapping changes; losing window focus, closing
  the kit panel or turning the setting off releases held mapped notes; a MIDI port that
  vanishes, re-enumerates, is turned off or is claimed by a running program releases the notes it
  held too, without cutting other ports' notes, so no stuck note remains. MIDI capture stores the
  mapped keys and their releases.
  The controller mapping is one 16-note range on any MIDI port/channel; a controller that sends
  other note ranges uses its own note settings or the mapping commands.
- **Follow MIDI notes** (`pad_follow_midi`): a live MIDI note-on selects the track and drum kit
  showing its pad and scrolls the grid to that pad's bank when the pad is not already visible
  (a visible pad keeps the grid's current rows), without playing the note again. Only notes the
  kit's track hears are followed: the track must be monitored from its controller and its MIDI
  input port and channel must take the source, so a note routed to another track changes nothing.
  Among layered pads sharing a key and velocity range, the lowest pad index is the stable choice;
  pads are matched with their key and velocity ranges; an unassigned key changes nothing. Only live
  input from the MIDI inputs (or `midi.play`) is followed: playback and `preview.noteOn` never
  move the selection, and note-off events do nothing. With follow off the current selection stays
  put.

Hardware check for a 4 by 4 pad controller: connect the controller, set it to send notes 36–51
on its pads, turn on **Pad controller follows bank**, open a drum kit's panel, select bank 1 and
confirm the sixteen pads trigger keys 0–15 (C-2 to D#-1), then select bank 8 and confirm they
trigger keys 112–127 (E7 to G8). Scroll one row and confirm the same physical pads now play the
newly displayed keys. Hold a pad, switch banks, and confirm the held sound stops. Unplug the
controller while holding a pad and confirm no note stays sounding. Play a note outside 36–51 and
confirm its original key is heard.

## Limits and what is not built

- A kit's returns are internal to the kit; sending a pad's output to a track return is still the
  track's send. At most four returns, each holding effects (no instruments, MIDI effects or
  nested drum kits), and returns never feed one another.
- The pad key range, velocity range and outgoing note are project data and commands; the panel
  edits the trigger note (one key), velocity range, outgoing note, choke group, pad clear and
  mixer controls. A pad chain holds MIDI effects before its instrument; a pad without an
  instrument after its MIDI effects is refused. A return holds effect plug-ins as well as
  built-in, `.sd` and Faust effects; it still refuses instruments, MIDI effects and nested drum
  kits.
- Importing a Live Set's Drum Rack onto a kit is #101; this spec gives the device it maps onto.
- The kit's pads hold Samplers by default. The sampler zones (#739) are independent and not a
  dependency.
- Empty and untouched pads are skipped in audio processing (the active set), so the old cost of
  running every pad every block is gone; the active list is prepared with the graph outside the
  render thread.

## Tests

- Model: a drum kit keeps 128 pads; key, velocity, choke, outgoing note, sends and returns are
  validated; `Branch::plays` and `velocity_step` cover edges and rounding; `is_unused_pad`
  distinguishes fresh pads from configured chains and zero-send pads; `velocity_step` is shared
  by the model and engine; return devices are inner devices whose mappings follow copies and
  removal.
- Project file and presets: a drum kit with returns, sends, outgoing notes, MIDI effects before
  a pad instrument and a nested layered pad round-trips; old kits without those fields load with
  sends off and pass-through notes; a kit preset saves and adds back samples, returns, sends,
  outgoing notes, MIDI effects and layered pads, reports missing samples, and keeps a missing
  instrument's role after its MIDI effects; preset file bounds are checked.
- Engine: notes reach only the pad whose range holds them; velocities, layered pads, choke
  groups, MIDI channel markers, quiet positive velocities and overflow are covered; outgoing
  notes map note-on, note-off, channel and choke and two triggers to one outgoing pitch; mapping
  plays the instrument at the mapped note and preview follows it; old kits render unchanged.
  Active-pad tests count zero processed branches for an empty kit, one for a single kick on the
  last pad, sixteen for sixteen padded pads, keep zero/one/sixteen after graph swaps and undo/redo,
  keep a moved playing pad's tail, and assert no allocation on the render thread during active-set
  swaps. A C1 clip note plays a kick loaded on its pad and an unused key stays silent; pad Sampler
  read heads publish at their nested device paths for clip playback and pad audition, independent
  of another pad's heads, while a standalone Sampler keeps its top-level path. Send/return renders
  cover independent pad sends with dry pads, post-fader send, tails, return mute at its aligned
  output, pad mute and solo, dry output, return latency alignment
  (including return automation after a delayed pad), live parameter messages to return devices,
  groups inside returns, pad sends and return volume, a send ramp under a held tone, return mix
  adoption after a graph swap, an outgoing-note change releasing held triggers, and validation
  rejects bad send/return routing.
- Session: `device.addDrumKit` creates 128 silent Samplers; pad commands, returns, sends,
  outgoing notes, move/copy/swap (cross-bank, effects, choke, identity, mappings, one undo/redo),
  preset round trips and undo work; MIDI effects before pad instruments (and in instrument-group
  branches), pad layering (including reused `Layers` groups, Sampler roots, nested kits keeping
  their roots, and undo), velocity range edits and effect plug-ins in returns (including deferred
  send/wait plug-ins, arrival while playing and carry-over through graph edits) work; invalid
  commands change nothing. Sample replacement previews
  beside the project, cancels without undo or saved-project change, accepts as one undo step,
  preserves effects/routing/note/choke/siblings, refuses frozen tracks, unreadable files, stale
  tokens and removed targets without touching unrelated devices.
- Recording: top-level Samplers and nested pad Samplers record by captured device identity,
  display that identity in `record.state`, survive a pad move, and never commit into an unrelated
  or removed device.
- UI: the pad grid shows the first bank and scrolls; a partially clipped pad is not a drop target;
  a sample dragged over a top-level pad that can take it is highlighted before release, moves to
  the pad under the pointer, clears on leaving, cancelling and dropping, and the highlighted pad
  receives the sample on an empty pad and when replacing a sound (a kit inside another group
  highlights neither its pads nor drops there, taking samples on its shown Sampler panel); the
  piano roll on a drum kit track shows
  only populated pads, named by their current sound, tied to their trigger keys across gaps and
  banks, updates a replaced sample's name, removes and restores rows on clear and Undo, and keeps
  notes on hidden rows intact; pad drags move chains with one undo and cross banks by hovering a
  bank tab, and sample drags jump banks by hovering a bank tab too; device drags resolve pads as
  pad targets; sample and device drops plan
  insert/replace/add/refuse labels, later-bank and empty-pad behavior and undo; a map selection
  fills consecutive pads;
  kit-preset drops decode on the worker and cancel on changed targets; pad mixer folds, hides
  empty slots without renumbering, keeps selection/mute/solo/pan/level consistent with branch
  commands and automation, drags sends, and follows a grid selection when its strip is listed
  without changing Show empty pads or overriding manual scrolling; replacement mode previews drops
  and accepts/cancels from the panel; envelope edits and resets keep nested device paths for two
  sibling Samplers; pad controller bank sync maps first/last banks, releases on bank change/focus
  loss and turns off; MIDI follow selects/reveals matching pads, handles banks, layers, velocity
  ranges, unassigned keys, track input routing, rapid notes and switches off without changing the
  selection; the pad menu edits the trigger note and velocity range, Alt-drag layers pads, layered
  pads show their layer count, MIDI effects do not hide a pad's sound, and Clear pad removes the
  chain. The kit test in `crates/ui/tests/window/detail.rs` checks that the mixer, returns, macros
  and sample replacement bar fit the panel. It uses the same height check as every built-in
  device in `crates/ui/tests/window/detail_height.rs`. A pad's play button sounds it without picking it.
- Pad-controller hardware check: the manual MIDI controller steps above.
