---
description: A person's own presets - saving and updating from a device's header, the preset view in the browser and in a window, trying a preset on a track, editing several at once, collections, export and import
read_when: preset, save preset, update preset, save as new, preset view, preset window, try preset, audition preset, collection, export preset, import preset, artist, bulk edit, preset commands
type: spec
status: draft
last_verified: 2026-12-30
covers:
  - crates/session/src/presets.rs
  - crates/session/src/collections.rs
  - crates/session/src/preset_export.rs
  - crates/ui/src/browser/preset_view.rs
  - crates/ui/src/app/preset_views.rs
  - crates/ui/src/detail/detail_view/preset_header.rs
  - crates/session/src/preset_trial.rs
---

# Presets of your own

Where a sound someone made becomes a preset that others can find, understand and use. The sound
is made in the device; the preset view edits what a preset says about itself.

- **Sources:** Suhina's own design (#2031, points 3 and 4), agreed with the project owner on
  2026-12-30. Nothing here was observed in another program.
- **Formats:** a preset file is [ADR 0014](../decisions/0014-stock-presets.md)'s, a collection and
  an exported collection [ADR 0046](../decisions/0046-preset-collections.md)'s. The library's
  folders are [ADR 0036](../decisions/0036-library-and-shipped-content.md)'s.
- **The list, search and rows** are the [browser](browser.md)'s.

## Terms

- **Own preset:** a preset file in the library that the person saved. Its text and sound can be
  changed. A **stock preset** ships with Suhina and is never changed.
- **Details:** a preset's name, author, artist, description and tags.
- **Collection:** a named list of presets, of any devices, with an artist and a description.

## Which preset a device holds

A device added from a preset, or saved as one, remembers it: the preset's place, its name and a
fingerprint of the sound it held then. The project keeps this, so it survives a reopen.

- **Unchanged:** the device's values, its file and, in a drum kit, its pads give the same
  fingerprint. A value put back by hand counts as unchanged. A knob moved by automation or a
  controller's modulation does not count as a change, as the stored value is the same.
- **Changed:** anything else.
- A preset file that has gone missing leaves the name; Update preset is then not offered.
- Which preset it is belongs to the project. Renaming the device does not change it.

## Saving from the device

The header of every built-in device and of the Drum Kit has the same controls, after the name.
Plug-ins have none.

| The device | The header shows |
|---|---|
| Holds no preset | **Save preset** |
| Holds a preset, unchanged | the preset's name |
| Holds an own preset, changed | the name, **Update preset**, **Save as new** |
| Holds a stock preset, changed | the name, **Save as new** |

- **Save preset** and **Save as new** turn the name into a field. Enter saves, Escape cancels. The
  preset is saved in the device's own folder, the device holds it from then on, and it is selected
  in the preset view.
- **A name in use** is asked about in the header: **Replace** replaces that preset's sound and keeps
  its details; typing another name saves under that one. Nothing is replaced without asking.
- **Update preset** replaces the sound and keeps the artist, description and tags. An Instrument
  preset that keeps its sample in a folder beside it goes on keeping it there.
- **The file a device runs** (an amp model, a cabinet) is part of its sound: another file is a
  change, also one of the same name. A sample on a pad of a drum kit is told by its name alone.
- **A narrow header** shows an icon for each action, with the action's words as its label.
- Saving is not an undo step: the file stays when the project is stepped back, so undoing work done
  later never removes a saved preset. The project keeps the device's new name and has unsaved
  changes.

## The preset view

One view, in the browser's **Presets** place. **Window** (and View › Presets in a window,
Ctrl+Alt+P) moves it into a window of its own, and **Dock**, Ctrl+Alt+P or closing the window puts
it back. The window is not modal. It stays above the main window while Suhina is in use, goes
behind other programs, and is minimised and restored with the main window, as the
[sample map](sample-map.md)'s window is; whether it is open and where it is are kept for the next
start. The browser shows its own list meanwhile.

Under the list, the view shows what is selected and only that:

| Selected | Shown |
|---|---|
| An own preset | its details, each a field |
| Several own presets | Artist and Tags, for all of them |
| A stock preset | its details, as text |
| A collection | its name, author, artist and description, and Export |
| Nothing | nothing |

**Text is saved at once**, when a field is left or Enter is pressed. There is no Save, Revert or
Apply. The status line says what changed. Undo and Redo go through the changes to presets and the
edits of the project together, in the order they were made. A text still in its field is saved for
the row it was typed for when another row is chosen. Saving a new sound over a preset does not
stand in the way: undoing a change to its details leaves the new sound. The **Undo** beside a
preset's open details takes back the last change to that preset's details, whatever was changed
after it, and is there while there is one (`preset.undo` with `preset`). A deleted preset's changes
are forgotten.

**Several at once:** Artist shows the presets' common artist, or *Several* when they differ;
typing one sets it on all of them. Tags shows every tag any of them has; one only some of them have
is dimmer. A click on a dim tag gives it to all of them, and × takes a tag from all of them. The
description is not changed for several. One Undo takes the whole change back. Tags that do not fit
on three lines are scrolled to, as the faults of an export past the fourth are.

## Trying a preset

**Try on *track*** plays the selected preset on the selected track while the song goes on. Turned
off, the track sounds as before.

- The preset takes the place of the selected device when that is the same device, else of the first
  such device on the track. A track without one plays an instrument in place of its instrument, an
  effect after its last device and a MIDI effect after its last MIDI effect.
- With an audio effect already in the chain, **Try new** auditions another copy at the
  end, even for the same unchanged preset. Browsing effects keeps that position. **Keep**
  adds it in one step and ends the trial notice. Stopping leaves the original chain alone.
  Select either device in a chain such as EQ, Compressor, EQ to try a sound in that slot.
- Up and Down in the list, and a click on another preset, move the trial to that preset.
- The switch is not shown when the device the trial would use already holds the preset unchanged,
  when no track is selected, or when the track cannot play the preset (an instrument on an audio
  track, a frozen track).
- A trial is only heard. The project does not change, so saving, undo and export have the old sound,
  and nothing is dimmed or blocked. The device's panel shows the preset's values.
- **An instrument or a MIDI effect heard before other devices** of the track, which has none for it
  to play in, has no panel until it is kept: every device shown keeps the place it has in the
  project.
- **Changing a value of the tried device keeps it:** the trial ends, the preset is put on the track
  and the value is changed, and Undo steps back over both, one at a time. A change that is refused,
  or changes nothing, leaves the trial as it was, and so does folding the device's panel.
- **Taking the tried device away** ends the trial and takes away the project's device in its place,
  if it has one; undoing brings that one back.
- **Keep** puts the preset on the track as one undo step. Selecting another track, closing the view
  or removing the track ends the trial with the old sound.
- One trial at a time in a project. It is not saved, and leaves nothing in the project's file.
- For a command, a device's index is its place in the project, as `track.devices` gives it, also
  while a tried instrument is heard before it. `preset.tryState` gives the tried device's
  `device_id`, which names it always.

## Collections

- A collection has a name, an optional author, an artist, a description and a list of presets.
  It groups presets under their device just like **My presets**. Collections sharing a name
  have distinct labels in the browser, including earlier imports.
- **Author** supplies a missing or blank preset author inside this collection. A preset's
  own author always wins. The ZIP and individual presets exported from the collection use
  the inherited author. The original preset, its other collections and exports from **My presets**
  keep their own details. Clearing the field removes the default.
- Presets are dragged onto it. They stay in their own folders, and a preset may be in several
  collections. Dropping one that is already there changes nothing.
- A preset that is no longer in its place is shown in the collection by its name and device, dimmed
  and marked *missing*. It is taken out only by hand.
- **+ Collection** makes one, with the person's own presets that are selected in it. A preset's
  right-click menu has **Add to collection** and, in a collection, **Take out of the collection**.
- Renaming a preset in Suhina (a name field in its right-click menu) keeps it in its collections. Deleting a collection leaves its presets.
- Changes to a collection are undone like the details of a preset.

## Export and import

- **A preset** is exported as its own preset file. **A collection** is exported as one
  `<name>.collection.zip`.
- The checks a stock preset must pass run first. Each fault is shown at the field it is about, and
  nothing is written until there are none. A preset that needs a file which does not ship with
  Suhina cannot be exported, and the fault names the file.
- A missing preset in a collection is a fault: take it out, or put its file back.
- **Opening one:** File › Import presets…, or dropping the file from the system's file manager on the
  window. The presets go into
  `Presets/Imported/<collection's name>/`, never among the person's own; a single preset goes into
  `Presets/Imported/`. A folder that is there already is not written over: the next one gets a
  number.
- Everything is checked before anything is written, and one faulty preset refuses the file.
- Suhina signs in nowhere and sends nothing. What happens to an exported file is up to the person.

## Commands

| Command | Params | Does |
|---|---|---|
| `device.savePreset` | `track`, `device`, `name`, `collect?`, `replace?` | saves the device as an own preset, which the device then holds; a name in use is refused unless `replace`, which keeps the details of the preset it replaces |
| `device.updatePreset` | `track`, `device` | writes the device's sound into the own preset it holds and keeps the details |
| `device.presetState` | `track`, `device` | the preset the device holds: its `preset` (a path) or `stock` (a key), `name`, `changed`, and whether it can be updated |
| `preset.try` | `track`, `device?`, `append?`, `preset?`, `stock?` | plays a preset on a track without changing the project; again, moves the trial. `append` tries a new audio effect at the end instead of targeting a device |
| `preset.keep` | | puts the tried preset on the track, as one undo step |
| `preset.endTry` | | ends the trial with the old sound |
| `preset.tryState` | | the trial, if there is one |
| `preset.editMany` | `presets`, `artist?`, `addTags?`, `removeTags?` | changes the artist and tags of own presets together |
| `preset.rename` | `preset`, `name` | gives an own preset another name; its collections, pins, tags and the devices that hold it follow |
| `preset.undo`, `preset.redo` | `preset?` (undo) | takes back, or makes again, the last change to details or collections |
| `preset.check` | `preset?`, `collection?` | every fault that keeps one from being exported, with its preset and field |
| `preset.export` | `preset`, `path`, `collection?` | checks and writes a preset, inheriting a missing author if exported from a collection it belongs to |
| `preset.import` | `path` | adds the presets of a preset file or an exported collection |
| `collection.list` | | the collections, their details and presets, with the missing ones marked |
| `collection.create` | `name`, `author?`, `presets?` | adds a collection |
| `collection.edit` | `collection`, `name?`, `author?`, `artist?`, `description?` | changes a collection's details |
| `collection.add`, `collection.remove` | `collection`, `presets` | puts presets in a collection, or takes them out |
| `collection.delete` | `collection` | deletes a collection, not its presets |
| `collection.export` | `collection`, `path` | checks a collection and writes it as one file |

The presets and collections are the person's library, so the commands that change them are not
open to an agent. The person runs those that need no project from the command line too, on their
library or another: `suhina-cli preset [--library <folder>] collection.create '{"name": "Night"}'`.
A preset is renamed to no name that a missing preset of one of its collections has, since the
collection could not tell the two apart.

## Limits

| What | Limit | Beyond it |
|---|---|---|
| Presets in a collection | 256 | refused |
| A collection file | 256 KiB | listed as unreadable |
| An exported collection | 16 MiB, and 16 MiB unpacked | refused |
| Presets edited at once | 1 000 | refused |
| Steps `preset.undo` keeps | 100 | the oldest go |

## Not yet

- A drum kit preset's plug-ins are silent while it is tried, and heard once it is kept. A plug-in's
  own change inside a kit does not mark the kit as changed.
- An Instrument preset that keeps its sample in a folder beside it is not renamed; it is saved under
  a new name from the device.
- A pad's sample changed for another file of the same name does not mark a drum kit as changed.
- Drum kit presets are not exported ([rules](preset-rules.md)).

## Not decided yet

- Presets that need a file of their own, such as a sample or an amp model, in an export.
