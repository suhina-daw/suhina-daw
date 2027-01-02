---
description: User guide to the keyboard shortcuts, one entry per action with its default key, where it works and what it does, written for users and for agents
read_when: user guide, keyboard shortcuts, what does this key do, list of keys, every shortcut explained, keybindings, hotkeys, action ids, which action a key runs, back up keys, share keymap, keymap.json, rebind a key, keys for agents
type: howto
status: current
last_verified: 2026-12-30
covers:
  - crates/ui/src/settings/keymap.rs
  - crates/ui/src/settings/settings_view.rs
---

# Keyboard shortcuts

This page lists every keyboard shortcut in Suhina and says what each one does. It is written to be
read by people using Suhina and by agents that need to know which action a key runs.

The technical details (the presets, the mouse switches and the keymap file) are in
[`shortcuts.md`](../shortcuts.md). This page is the plain reference.

## How to read this page

- **Ctrl** means the Ctrl key on Windows and Linux and the **Cmd** key on macOS. **Alt** is
  **Option** on macOS.
- **Key** is the default key. Every key can be changed (see [Changing a key](#changing-a-key)).
- **Action** is the action's id. The id never changes, even when the key does. Settings ›
  Shortcuts and the file `keymap.json` use the id, so it is the name to use when you talk about a
  shortcut, write a guide or tell an agent what to press.
- **Where** says where the key works:
  - **Anywhere**: in any view, as long as you are not typing in a text field.
  - **Piano roll**: only after you have clicked inside the piano roll (the editor that shows a
    MIDI clip's notes). Until you click there, the same keys keep their other uses.
  - **Launcher slot**: in the Launcher view, when a clip slot is selected. A slot is one of the boxes
    in a track's column that holds a clip.
  - **Selection**: acts on what is selected. In the arrangement that is the selected clips; in the
    piano roll, after a click in it, the selected notes.

A key does nothing while you type in a text field, such as the browser's search or a track's name.

## File

| Key | Action | Where | What it does |
|---|---|---|---|
| Ctrl+N | `file.new` | Anywhere but the start panel, which offers the same | Opens the project dialog, where you make a new project or open an existing one. The project opens in a tab of its own. |
| Ctrl+T | `track.addAudio` | A project | Adds an audio track. |
| Ctrl+Shift+T | `track.addMidi` | A project | Adds a MIDI track. |
| Ctrl+Shift+F | `track.addFaust` | A project, a track selected | Asks for a `.dsp` file and adds it to the selected track as an effect, or as an instrument when the source declares one. |
| Ctrl+Shift+M | `clip.insertMidi` | Arrangement, a time selection | Puts an empty MIDI clip over the time selection on each of its MIDI tracks. |
| A | `view.automation` | Arrangement | Shows every track's and Main's automation lanes, or hides them all when they all show. |
| Alt+E | `view.gainEnvelope` | Arrangement, an audio clip selected | Opens the clip's gain envelope for editing on its waveform, or closes it: a click on the line adds a point, a drag moves one. |
| Ctrl+O | `file.open` | Anywhere | Opens the same project dialog with the cursor in its file path field, ready to open a project file. The project opens in a tab of its own. |
| Ctrl+S | `file.save` | Anywhere | Saves the project in the file it came from. A project that has never been saved asks for a name and a place first. |
| Ctrl+Shift+S | `file.saveAs` | Anywhere | Saves the project under a new name or in a new place. From then on, Ctrl+S saves into the new file. |
| none | `file.saveTemplate` | Anywhere | Saves the project as a template, so a new project can start from it. |

## Projects (tabs)

Suhina can have several projects open at once, each in a tab.

| Key | Action | Where | What it does |
|---|---|---|---|
| Ctrl+Tab | `project.next` | Anywhere | Shows the open projects while Ctrl is held: each Tab or Down moves to the next (Shift+Tab or Up back), letting go of Ctrl switches, Escape stays. |
| Ctrl+Shift+Tab | `project.previous` | Anywhere | Switches to the previous project tab. Before the first tab it goes to the last. |

The project you leave stops playing.

## Playing

| Key | Action | Where | What it does |
|---|---|---|---|
| Space | `transport.toggle` | Anywhere | Starts playback, or stops it when it is playing. Where playback starts and where the playhead goes when it stops are set in Settings › Arrangement › Time and play › **Play from** and **Stop**. |
| F9 | `transport.toggleRecord` | Anywhere | Starts recording into the arrangement from the playhead, or stops it, as the record button right of play and stop does. Every armed track records, MIDI and audio tracks alike; with no track armed, the status bar says to arm one. |
| Ctrl+L | `transport.setLoopEnabled` | Anywhere but the piano roll | Turns looping on or off. While looping is on, the arrangement plays the loop region over and over. If there is no loop region yet, turning it on makes one over the first 4 bars. After a click in the piano roll the same key loops the clip you are editing instead (see [Piano roll](#piano-roll)), so it never changes the arrangement's loop behind the notes. |
| M | `marker.addAtPlayhead` | Anywhere | Adds a marker (a named point in the arrangement) where the playhead is. While stopped, it adds the marker at the play start marker. |

## Views and windows

| Key | Action | Where | What it does |
|---|---|---|---|
| Tab | `view.toggle` | Anywhere | Switches between the Launcher view (clips in a grid of slots, launched by hand) and the Arrangement view (clips on a timeline). |
| Shift+Tab | `view.detail` | Anywhere | Shows or hides the detail area at the bottom of the window, where the clip editor and the track's effects and instruments are. |
| Shift+M | `view.mixer` | Arrangement | Shows or hides the mixer under the timeline: a channel strip for every track, group, bus and return, and Main at the right. |
| Ctrl+Shift+E | `view.editor` | Anywhere | Hides the clip editor, or shows it again. In the piano roll, Escape still only clears the note selection. |
| Alt+M | `view.araEditor` | Arrangement | Opens the selected audio clip in its track's plug-in that edits clips (such as a pitch editor): the detail area shows the clip with the plug-in's editor. |
| Ctrl+B | `view.browser` | Anywhere | Shows or hides the browser, the panel on the left that lists your samples, presets, effects, instruments and plug-ins. With the Draw-first preset this is Ctrl+Shift+B. |
| Ctrl+F | `browser.search` | Anywhere | Puts the cursor in the browser's search field, and shows the browser when it is hidden. In the field, Up and Down move through the results, Enter adds the selected result to the selected track, and Escape clears the search and then leaves the field. |
| Ctrl+P | `view.quickAdd` | Anywhere, with a project open | Opens the quick-add palette in the middle of the window. The buttons along its bottom (Instruments, Effects, Samples, Presets) narrow what it lists, and with Instruments or Effects on, buttons under the field narrow plug-ins to VST2, VST3 or CLAP; each plug-in shows its format at the right. Type part of a name: Up and Down move through what it finds, and Enter (or a click) adds the lit effect or instrument to the selected track, or puts the lit sample or MIDI file on that track (on a new track below it when the track cannot hold the file), at the beat under the pointer or at the play start marker. With no track selected, a device gets a new track of its own. Escape or a click outside closes it. |
| Ctrl+Alt+Shift+M | `view.sampleMap` | Anywhere | Shows or hides the sample map in the main area. The sample map places your samples on a map by how they sound, so similar sounds are close together. Escape on the map closes it too. |
| Ctrl+Alt+M | `view.sampleMapWindow` | Anywhere | Opens the sample map in a window of its own, or puts it back in the main window. |
| 1 to 6 | `arrangement.tool1` … `arrangement.tool6` | Arrangement | With the Arrangement's toolbar on (Settings › Arrangement › Toolbar) and the Arrangement clicked last, choose its Select, Range, Split, Erase, Draw and Mute tools. With the piano roll clicked last, the same keys choose the piano roll's tools. |
| Ctrl+1, Ctrl+2, Ctrl+3, Ctrl+4 | `arrangement.gridNarrow`, `arrangement.gridWiden`, `arrangement.gridTriplet`, `arrangement.gridSnap` | Arrangement | With the Arrangement clicked last, make its grid finer or coarser, turn triplets on or off, or turn snapping on or off. With the piano roll clicked last, the same keys change the piano roll's grid. |
| Alt+Up, Alt+Down | `selection.takeUp`, `selection.takeDown` | Arrangement | Swaps each selected part of a comp (a part put on the track from a take lane) for the same span of the take above or below it, going round the takes. |
| Ctrl+K | `view.computerKeyboard` | Anywhere | Turns the computer keyboard's notes on or off. While on, A W S E D F T G Y H U J K (and O L P ;) play the armed tracks like a piano's keys, Z and X move the octave and C and V the velocity, and those keys run no shortcut. The control bar's button with a small piano on it does the same. |
| Ctrl+M | `view.mappingMode` | Anywhere | Starts or stops key mapping. While mapping, you click a clip slot, a scene or a stop button and press a key to launch it with. While the Launcher view is shown, a key mapped this way wins over its shortcut. |
| Ctrl+, | `settings.open` | Anywhere | Opens Settings, or closes it when it is open. |
| Ctrl+Plus or Ctrl+= | `view.zoomIn` | Anywhere | Makes everything in the window larger, in 10 % steps up to 200 %. Both keys work because on some keyboards Plus needs Shift. |
| Ctrl+Minus | `view.zoomOut` | Anywhere | Makes everything in the window smaller, in 10 % steps down to 50 %. |
| Ctrl+0 | `view.zoomReset` | Anywhere | Puts the window back to its normal size (100 %). |

The zoom level is remembered the next time Suhina starts.

## Editing

| Key | Action | Where | What it does |
|---|---|---|---|
| Ctrl+Z | `edit.undo` | Anywhere | Undoes the last change. Every project has its own undo history. |
| Ctrl+Shift+Z or Ctrl+Y | `edit.redo` | Anywhere | Does again the last change you undid. |
| Ctrl+C | `selection.copy` | Selection | Copies the selected clips, or in the piano roll the selected notes. |
| Ctrl+X | `selection.cut` | Selection | Copies the selected clips or notes and removes them. |
| Ctrl+V | `selection.paste` | Selection | Pastes what you copied. Clips go right after the selected clip, or at the playhead on the selected track. Notes go right after the selected notes, or at the playhead when it is inside the clip. |
| Ctrl+D | `selection.duplicate` | Selection | Puts a copy of the selected clips or notes right after them. With the Draw-first preset this is Ctrl+B. |
| Delete or Backspace | `selection.delete` | Selection | Deletes the selected clips, or in the piano roll the selected notes. |
| 0 | `selection.mute` | Selection | Mutes the selected clips, or unmutes them if they are muted. A muted clip stays in place but makes no sound. In the piano roll (after a click in it) it mutes or unmutes the selected notes. After a click on a device's panel (in the chain or its expanded panel) it turns the picked devices off or on. |
| Ctrl+A | `selection.selectAll` | Anywhere | Selects every clip in the arrangement. In the piano roll, after a click in it, selects every note instead. |
| Ctrl+E | `selection.split` | Selection | Splits the selected clip in two where you clicked inside it, while playing too. It never splits at the playhead. |
| Ctrl+J | `selection.consolidate` | Selection | Joins the selected clips on the track of the clip clicked last, and the space between them, into one new clip. With a time selection, consolidates the selected time on each of its tracks. |

Every key that acts on clips acts on the whole selection, and all of it is one undo step.

With a time selection in the Arrangement (a drag on empty lanes, on the ruler, or over a clip as
Settings › Arrangement › *Ctrl+drag selects time over clips* says), Delete, Ctrl+X, Ctrl+C,
Ctrl+E, Ctrl+D and Ctrl+J act on what plays inside it: clips crossing its edges are split there.
Ctrl+V puts material copied from several tracks back on its own tracks, from the play start
marker. Ctrl+R edits a clip's name right on the clip; Enter or a click elsewhere keeps it, Escape
leaves it. With several clips selected the name goes to all of them, as one undo step (Settings ›
Arrangement › Rename every selected clip, on by default); after a click on a track's
header, in either view, Ctrl+R edits the track's name in its header.

Devices picked in a mixer strip's device list or the detail area's chain (a click, Ctrl to add,
Shift for a run) take Delete, Ctrl+C, Ctrl+X and Ctrl+V the same way; a paste goes after the
last picked device, with a plug-in's state as it was when copied. A double-click on a plug-in in
the strip's list opens its editor.
Ctrl+click a clip to add it to the selection; Shift+click selects everything from the last
selected clip up to the one you click.

Pasted and duplicated clips replace what they land on, unless the stacking setting for that kind
of clip is on.

## Tracks

| Key | Action | Where | What it does |
|---|---|---|---|
| F2 | `selection.color` | Selected track headers | Opens or focuses the floating color window. Pick a color to apply it immediately; the DAW stays usable while the window is open. |
| Ctrl+G | `selection.group` | Selection | Puts the selected tracks in a group track. A group track holds other tracks so you can fold them away and set their volume together. With devices picked (clicked in a mixer strip's device list or in the device chain), it puts those devices into a device group instead: one box that holds them, with branches that run side by side. |
| Ctrl+Shift+G | `selection.ungroup` | A picked device group | Takes a device group of one branch apart, putting its devices back in its place. |
| None: give it one | `selection.arm` | Selection | Arms the selected tracks for recording (the round button on a track's header), or disarms them when all of them are armed. Arming disarms the other tracks, as a click on an arm button does, so to record a MIDI and an audio track together, select both and press the key once. A return, group or main track is left as it is. |

## Launcher view

These keys work in the Launcher view when a clip slot is selected.

| Key | Action | Where | What it does |
|---|---|---|---|
| Enter | `selection.launch` | Launcher slot | Launches the clip in the selected slot: it starts playing at the next launch point. |
| Up | `selection.up` | Selected track, or Launcher slot | Turns the track up 1 dB, or selects the slot above. |
| Down | `selection.down` | Selected track, or Launcher slot | Turns the track down 1 dB, or selects the slot below. |
| Left | `selection.left` | Selected track, or Launcher slot | Pans the track left, or selects the slot in the track to the left. |
| Right | `selection.right` | Selected track, or Launcher slot | Pans the track right, or selects the slot in the track to the right. |
| Shift+Up | `selection.upFine` | Selected track | Turns the track up 0.1 dB. |
| Shift+Down | `selection.downFine` | Selected track | Turns the track down 0.1 dB. |
| Ctrl+Up | `selection.previousTrack` | Tracks | Selects the track before the selected one. |
| Ctrl+Down | `selection.nextTrack` | Tracks | Selects the track after the selected one. |

## Piano roll

The piano roll is the editor that shows a MIDI clip's notes, with pitch from low to high and time
from left to right. Its keys work only after you have clicked inside it. A grid step is the length
of one square of the grid, which follows the zoom and the grid setting.

After a click inside the piano roll, the keys of the Arrangement and the Launcher behind it do
nothing, also the ones listed as **Anywhere**: adding a track, a marker, the arrangement's loop, key
mapping and the selected clips' keys. So a key pressed while you edit notes never changes
something else by accident. Play and stop, undo and redo, save, the views, the browser and
Settings go on working. Click in the Arrangement or the Launcher to give the keys back to it.

| Key | Action | Where | What it does |
|---|---|---|---|
| 1 | `pianoRoll.tool1` | Piano roll | Chooses the **Select** tool: click a note to select it, drag to move it or to draw a selection box. |
| 2 | `pianoRoll.tool2` | Piano roll | Chooses the **Draw** tool: click to add a note, drag to set its length. |
| 3 | `pianoRoll.tool3` | Piano roll | Chooses the **Paint** tool: drag to add a note on every grid step you pass over. |
| 4 | `pianoRoll.tool4` | Piano roll | Chooses the **Erase** tool: click or drag over notes to delete them. |
| 5 | `pianoRoll.tool5` | Piano roll | Chooses the **Slice** tool: click a note to cut it in two at that point. |
| 6 | `pianoRoll.tool6` | Piano roll | Chooses the **Mute** tool: click or drag over notes to mute or unmute them. |
| B | `pianoRoll.draw` | Piano roll | Switches between the Select and Draw tools. |
| Ctrl+A | `pianoRoll.selectAll` | Piano roll | Selects every note in the clip. |
| Escape | `pianoRoll.deselect` | Piano roll | Clears the note selection. |
| Left | `pianoRoll.earlier` | Piano roll | Moves the selected notes to the previous grid line: the first of them lands on it, and the others keep their distance to it. |
| Right | `pianoRoll.later` | Piano roll | Moves the selected notes to the next grid line: the first of them lands on it, and the others keep their distance to it. |
| Up | `pianoRoll.up` | Piano roll | Moves the selected notes one semitone higher. |
| Down | `pianoRoll.down` | Piano roll | Moves the selected notes one semitone lower. |
| Alt+Left | `pianoRoll.earlierFine` | Piano roll | Moves the selected notes a fine step (a 1/128 note) earlier, off the grid. |
| Alt+Right | `pianoRoll.laterFine` | Piano roll | Moves the selected notes a fine step (a 1/128 note) later, off the grid. |
| Shift+Up | `pianoRoll.octaveUp` | Piano roll | Moves the selected notes one octave (12 semitones) higher. |
| Shift+Down | `pianoRoll.octaveDown` | Piano roll | Moves the selected notes one octave lower. |
| Shift+Left | `pianoRoll.shorter` | Piano roll | Makes the selected notes one grid step shorter. A note never gets shorter than one step. |
| Shift+Right | `pianoRoll.longer` | Piano roll | Takes each selected note's end to the next grid line, or to the start of the next selected note of its key when that comes first (unless stacked notes are allowed). A note that is not selected does not stop it: the note under it is deleted or cut once the selection is let go, as the Covered notes setting says. |
| Alt+Shift+Left | `pianoRoll.shorterFine` | Piano roll | Makes the selected notes a fine step (a 1/128 note) shorter, off the grid. |
| Alt+Shift+Right | `pianoRoll.longerFine` | Piano roll | Makes the selected notes a fine step (a 1/128 note) longer, off the grid, stopping at the next selected note of their key unless stacked notes are allowed. |
| Ctrl+Right | `pianoRoll.selectNextOnKey` | Piano roll | Selects the next note on each selected note's key, without moving any note. A key with no later note keeps its note selected, so a selected chord walks along its keys. With nothing selected it selects the clip's first note. |
| Ctrl+Left | `pianoRoll.selectPreviousOnKey` | Piano roll | Selects the previous note on each selected note's key. With nothing selected it selects the clip's last note. |
| Ctrl+Up | `pianoRoll.selectNextNote` | Piano roll | Selects the clip's next note, one note at a time: in time order, and among notes that start together from the lowest key up. From a chord it takes the chord's lowest note. |
| Ctrl+Down | `pianoRoll.selectPreviousNote` | Piano roll | Selects the clip's previous note, the same order backwards. From a chord it takes the chord's highest note. |
| Ctrl+Shift+Right | `pianoRoll.growSelectionOnKey` | Piano roll | Moves the moving end of each selected key's selection one note later, as Shift and an arrow do in text: away from where the selection started it takes in the next note, back towards it it lets one go. |
| Ctrl+Shift+Left | `pianoRoll.shrinkSelectionOnKey` | Piano roll | Moves the moving end of each selected key's selection one note earlier: from a key's last note it takes in the notes before it, and a selection grown to the right shrinks back first. |
| Ctrl+Shift+Up | `pianoRoll.growSelection` | Piano roll | Moves the selection's moving end one note later in the Ctrl+Up order, growing it away from where it started or shrinking it back. |
| Ctrl+Shift+Down | `pianoRoll.shrinkSelection` | Piano roll | Moves the selection's moving end one note earlier in the Ctrl+Up order, shrinking a selection grown forward or growing it backward. |
| Ctrl+L | `pianoRoll.loop` | Piano roll | Loops the clip you are editing. With a time selection (a stretch of time dragged in the piano roll) the clip's loop goes exactly over it; press again on the same stretch to turn the loop off. With no time selection it turns the clip's loop on or off, like a click on the loop bar in the piano roll's ruler. |
| Alt+L | `pianoRoll.legato` | Piano roll | Legato: makes each selected note last until the next one starts, so there are no gaps between them. With no note selected it does this to the notes that start in the time selection, or, without one, to every note in the clip. The same as **Legato** in the Notes tab of the clip panel's note tools. |
| Ctrl+J | `pianoRoll.join` | Piano roll | Joins the selected notes on the same key into one note, from the first one's start to the last one's end, bridging any gap between them as legato does. Notes on different keys are joined key by key. |
| Ctrl+Alt+J | `pianoRoll.fitToTime` | Piano roll | Stretches or squeezes the selected notes so they exactly fill the time selection (a stretch of time dragged in the piano roll). |
| Ctrl+Shift+J | `pianoRoll.crop` | Piano roll | Crops the clip to the time selection: what is outside it is removed, and notes across its edges are cut there. |
| Ctrl+E | `pianoRoll.splitNotes` | Piano roll | Splits the notes across the time selection's edges (or, with nothing selected, the insert mark) there; where no note runs across them, chops the selected notes on the grid. It never splits the clip (the right-click menu's Split clip does). |
| Alt+Shift+Up | `pianoRoll.rangeUp` | Piano roll | Raises the selected notes' velocity range by one. A positive range is how far above its velocity each note may play, a negative one how far below, picked anew every time it plays. |
| Alt+Shift+Down | `pianoRoll.rangeDown` | Piano roll | Lowers the selected notes' velocity range by one; below 0 the notes may play softer than their velocity. |
| Ctrl+U | `pianoRoll.quantize` | Anywhere | Quantises the piano roll's notes: moves them onto the grid, with the settings of Quantise in the Transform tab of the clip panel's note tools. With notes selected it moves only those; with none, those that start in a time selection, otherwise every note. |

Copy, cut, paste, duplicate and delete in the piano roll use the [Editing](#editing) keys. With no
note selected (or nothing copied, for paste) they act on the clip instead.

The key column on the left of the piano roll plays its notes with the mouse: click or drag on it to
hear the track's instrument. Ctrl+click and Ctrl+drag on it select every note of those pitches.

## Help

| Key | Action | Where | What it does |
|---|---|---|---|
| none | `help.about` | Anywhere | Shows which version of Suhina this is (Help › About Suhina). |

## Commands you can give a key

Besides the actions above, every command that needs no further information can get a key. They
are listed in Settings › Keys under **Commands** and have no key until you give them one. The
same commands run from `suhina-cli` and from agents through MCP ([`mcp.md`](../mcp.md)); the full
list is [`commands.md`](../commands.md).

The ones most useful on a key:

| Action | What it does |
|---|---|
| `transport.play` | Starts playback from the play start marker. Unlike Space, it never stops playback. |
| `transport.stop` | Stops playback, the arrangement and every launched clip at once. Pressing it while stopped moves the play start marker back to the beginning. |
| `transport.followTempoMap` | Makes the arrangement's tempo and time signature play again after a launched scene changed them. |
| `launcher.stopAll` | Stops every launched clip at the next launch point. |
| `launcher.backToArrangement` | Makes every track that launched a clip play its arrangement clips again. |
| `track.add` | Adds a new track. |
| `return.add` | Adds a return track, a track that effects are shared on; other tracks reach it through sends. |
| `mixer.resetClip` | Turns off every clip indicator, the red marks that show a signal was too loud. |
| `preview.stop` | Stops the sound the browser is previewing. |
| `plugin.scan` | Looks for newly installed plug-ins. |
| `library.refresh` | Reads the browser's folders again, to pick up files added outside Suhina. |
| `soundmap.analyse` | Analyses the samples again for the sample map. |
| `project.autosave` | Reports the project's backups and the backup settings. |

`project.save` is left out of this list on purpose: use `file.save` (Ctrl+S).

## Changing a key

1. Open Settings with **Ctrl+,** (Options › Settings) and choose **Shortcuts**.
2. Find the action. Its keys are shown beside it.
3. Click **Change** and press the new key, with its modifiers. Escape cancels.
4. **Clear** removes the action's key. **Reset all** goes back to the defaults of the chosen preset.

A key used by two actions is shown in red at the top of the list.

The **Preset** row at the top of the list offers three starting points: **Select-first** (the
default), **Draw-first** and **Mouse-first**. They differ in the duplicate key and in what the mouse
buttons do in the piano roll; [`shortcuts.md`](../shortcuts.md#presets) has the details.

## Backing up and sharing your keys

Your keys are kept in one file, `keymap.json`:

| System | Folder |
|---|---|
| Windows | `%APPDATA%\Suhina\data` |
| macOS | `~/Library/Application Support/Suhina` |
| Linux | `~/.local/share/suhina` |

- **To back up** your keys, copy `keymap.json` somewhere safe.
- **To move them to another computer** or **share them**, copy the file into the same folder
  there, while Suhina is closed. Suhina reads it when it starts.
- **To go back to the defaults**, use **Reset all** in Settings › Keys, or delete the file
  while Suhina is closed.

Suhina writes every action and its keys into the file, by action id, with the preset and the piano
roll's mouse switches. A short example:

```json
{
  "preset": "Select-first",
  "mouseRightDeletes": false,
  "transport.toggle": ["Space"],
  "edit.redo": ["Ctrl+Shift+Z", "Ctrl+Y"],
  "selection.delete": []
}
```

An action with an empty list has no key. An action the file does not mention keeps its default
key, so a file you write by hand only needs the keys you want to change. Lines Suhina does not understand are skipped, and the status bar says so.

There is no import or export button yet; copying the file is the way to do it for now.
