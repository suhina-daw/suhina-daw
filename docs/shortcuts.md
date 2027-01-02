---
description: Keyboard shortcuts in the desktop app: the default keys, the keymap presets, the keymap file and how to change them
read_when: shortcuts, keys, keymap, Ctrl+drag copies notes, Alt+drag velocity, left edge, keymap.json, keymap preset, workflow mode, workflow menu, workflow settings, Custom mode, double-click, Draw-first, Select-first, Mouse-first, mouse switches, right click deletes, left click draws, Alt right plays, rebind, cut copy paste, duplicate, mute clips, hotkeys, quantise, Ctrl+U, piano roll keys, tool keys, number keys choose a tool, arrow keys, select all, mute tool key, grid keys, Ctrl+1, Ctrl+2, Ctrl+3, Ctrl+4, narrow grid, widen grid, triplet grid, snap to grid, Z, Shift+Z, zoom to selection, zoom to clip, ruler zoom
type: howto
status: current
last_verified: 2026-12-30
covers:
  - crates/ui/src/settings/keymap.rs
  - crates/ui/src/settings/settings_view.rs
  - crates/ui/src/browser/browser_view.rs
  - apps/suhina/src/main.rs
---

# Keyboard shortcuts

Every key in the desktop app runs an **action**, and which keys run which action is the user's to
change. An action is one of:

- something the window does itself (switch views, open Settings, play or stop);
- something done to the selection, which the window turns into a command (copy the selected clip
  becomes `clip.copy` with that clip);
- any command that needs no parameters (`transport.play`, `edit.undo`, `launcher.stopAll`,
  `project.next` …), the same commands the CLI and MCP run.

Keys go to the actions, not to moving between buttons: Tab and the arrow keys never move the
keyboard focus from widget to widget (a button holding it would also make every shortcut wait).
Only a text field keeps the keys while it is being typed in. While a menu or a list is open, the
arrows move through its entries and Enter runs the one they are on; actions on those keys, or on
Home, End or a page key, wait until it is closed.

## Changing keys

Options › Settings › **Keys** lists every action with its keys. **Change** waits for the next
key pressed, with its modifiers, and makes it the action's key (Escape cancels); **Clear** unbinds
the action; **Reset all** goes back to the defaults. A key bound to two actions is shown in red
above the list.

F2 opens the selected tracks’ floating [color window](spec/color-picker.md). Its key can be changed in Settings › Keys.

Ctrl+R (`selection.rename`) renames what was pressed last, in place on its name: a device whose
panel was pressed last (`device.rename`), else the track whose header was clicked last, else the
selected clip or clips. The name is typed on as it reads, with the cursor after it, nothing
selected and no back of its own (a clip slot's field, which covers the slot, keeps one). Enter or
a click elsewhere keeps the name, Escape (or an emptied device or track name) leaves it as it was
([device-chains.md](spec/device-chains.md)).

## Presets

The **Preset** row above the list offers three sets of keys, for three ways of working, and
**Custom**. Choosing a preset sets the defaults of the keys it names and the piano roll's workflow
settings, and leaves every other key as it is; single keys can still be changed afterwards, and
**Reset all** goes back to the preset the keymap was on. The same four modes are the **workflow
menu** in the piano roll's toolbar, which also lists every workflow setting, so the way of working
can be changed while editing ([spec](spec/ui-clip-editor.md) › Workflow modes).

| Preset | For | What it changes |
|---|---|---|
| **Select-first** (default) | selecting and moving notes first | duplicate is **Ctrl+D**; a right-click on a note in the piano roll does nothing |
| **Draw-first** | drawing notes first | duplicate is **Ctrl+B**, and the browser gives it up for **Ctrl+Shift+B**; in the piano roll's Draw and Paint tools a right-click on a note deletes it |
| **Mouse-first** | working with the mouse | the four mouse switches below are all on, so the left button draws in the Select tool, the right button deletes a note (a drag deletes the notes it passes over), Shift+right slices the notes under a short drag, and Alt (Option on macOS) with the right button held plays the clip from the point under the pointer; duplicate is **Ctrl+D** |

Every behaviour that differs between the presets is a **workflow setting** of its own, a row in
Settings › Keys › Mouse and key behavior and an entry in the piano roll toolbar's workflow menu: **Click on empty
grid**, **Right click on a note**, **Shift+right drag**, **Alt+right button**, **Duplicate key**,
**Double-click on empty grid** and **Double-click on a note**. Changing one makes the mode
**Custom** and keeps the others; choosing a preset again fills them all in. They are kept in
`keymap.json` with the keys, as `workflowEmptyClick`, `workflowRightClick`, `workflowShiftRight`,
`workflowAltRight`, `workflowDuplicate`, `workflowDoubleClickEmpty` and `workflowDoubleClickNote`
(see below). The four mouse switches of earlier versions (`mouseLeftDraws`, `mouseRightDeletes`,
`mouseShiftRightSplits`, `mouseAltRightPlays`) are still written and read; a file whose switches
are not its preset's opens as Custom.

The names describe the habit they suit. The choice is kept with the keys (see below) and read
back when Suhina starts; a `preset` naming something Suhina does not know leaves Select-first and
says so in the status bar.

## The keymap file

The keys are kept in `keymap.json` beside `settings.txt`, in Suhina's folder of the user's app
data (`%APPDATA%\Suhina\data` on Windows, `~/.local/share/suhina` on Linux,
`~/Library/Application Support/Suhina` on macOS). It maps action ids to lists of keys, and names
the mode they came from:

```json
{
  "preset": "Custom",
  "workflowDoubleClickNote": "nothing",
  "mouseRightDeletes": false,
  "transport.toggle": ["Space"],
  "edit.redo": ["Ctrl+Shift+Z", "Ctrl+Y"],
  "selection.delete": []
}
```

A key is its modifiers and its name joined with `+`: `Ctrl` (Cmd on macOS), `Shift`, `Alt`, then
a key such as `Z`, `Space`, `Delete`, `Backspace`, `Tab`, `Comma`, `Plus`, `Minus`, `0`, `F4`. An action the file lists
takes exactly the keys listed (an empty list unbinds it); actions it leaves out keep their default
keys. The `workflow*` entries are the piano roll's workflow settings (above), each one of its
words; the `mouse*` entries are the four mouse switches of earlier files, each `true` or `false`.
Unknown actions, keys, presets, settings and mouse entries are skipped with a warning in the
status bar.

## Default keys

While the piano roll has the keyboard (after a click in it), a key that edits or shows the
Arrangement or the Launcher (the clip and slot keys below, the Arrangement's tools and grid,
**A**, **M**, Insert MIDI clip) does nothing, even where the piano roll has no key of its own on it
([spec](spec/ui-clip-editor.md) › Shortcuts); the window's own keys go on working.

| Action | Keys |
|---|---|
| Play or stop (`transport.toggle`; Play starts from the play start marker or the selected clip, as Settings › Arrangement › Time and play › Play from says; Stop goes back to the marker or stays, as Settings › Arrangement › Time and play › Playhead after Stop says) | Space |
| Record into the arrangement, or stop recording (`transport.toggleRecord`; the control bar's record button): every armed track records, MIDI and audio alike ([recording](spec/recording.md)) | F9 |
| Arm the selected tracks for recording, or disarm them when all are armed (`selection.arm`): arming disarms the other tracks, as a click on an arm button does, so select a MIDI and an audio track to arm both; with no track selected, the selected clip's track ([recording](spec/recording.md)) | none; give it one in Settings › Keys |
| Switch between Launcher and Arrangement (`view.toggle`) | Tab |
| Show or hide the detail area (`view.detail`) | Shift+Tab |
| Show or hide the mixer of the view on show (`view.mixer`; [spec](spec/arrangement-mixer.md)) | Shift+M |
| Hide the clip editor, or show it again (`view.editor`; [spec](spec/ui-clip-editor.md) › Least height and closing). Escape in the piano roll keeps clearing the note selection | Ctrl+Shift+E |
| Let go of the drag under way in the Arrangement without doing what its release would ([spec](spec/arrangement-editing.md#one-drag-at-a-time)); not a rebindable shortcut | Escape |
| Pull the clip editor (or the track's devices) to the top of the Arrangement, or let it go again ([spec](spec/ui-clip-editor.md) › Pulled to the top); not a rebindable shortcut | Escape twice |
| Show the selected clip's track devices in the detail area, or the clip again: the detail area's Clip / Devices switch, for a MIDI clip; opens the detail area when it is hidden (`view.devices`; [spec](spec/ui-clip-editor.md) › Where it opens). A double-click on a track's header, a Launcher column's name or its channel strip shows that track's devices too, and on Main's header or strip Main's | Ctrl+Shift+D |
| Open the selected audio clip in its track's plug-in that edits clips, such as a pitch editor (`view.araEditor`; [spec](spec/ui-clip-editor.md) › Where it opens): the detail area shows the clip with the plug-in's editor, and the plug-in shows that clip. On a track without one, the installed one (Melodyne first) is added to the track first. The clip's right-click menu has the same as **Open in** and the plug-in's name | Alt+M |
| Play notes from the computer keyboard, or stop (`view.computerKeyboard`; the control bar's button with a small piano on it): A W S E D F T G Y H U J K and O L P ; play the armed tracks, Z and X move the octave, C and V the velocity, and while it is on those keys run no shortcut ([recording](spec/recording.md)) | Ctrl+K |
| Map keys to clip slots, scenes and stop buttons, or stop mapping (`view.mappingMode`; [Launcher view](spec/ui-session-view.md#launch-keys)). A key mapped to a slot wins over its shortcut while the Launcher view is shown | Ctrl+M |
| Show or hide the browser (`view.browser`) | Ctrl+B |
| Show or hide the sample map in the main area (`view.sampleMap`; Escape on the map closes it too) | Ctrl+Alt+Shift+M |
| Insert an empty MIDI clip over the time selection (`clip.insertMidi`) | Ctrl+Shift+M |
| Show or hide every track's and Main's automation lanes (`view.automation`) | A |
| Edit the selected audio clip's gain envelope on its waveform, or stop (`view.gainEnvelope`; [spec](spec/clip-panel.md#gain-envelope)): a click on the envelope line adds a point, a drag moves one | Alt+E |
| Add an audio track, a MIDI track below the selected one (`track.addAudio`, `track.addMidi`) | Ctrl+T, Ctrl+Shift+T |
| Open the sample map in a window of its own, or put it back (`view.sampleMapWindow`; [spec](spec/sample-map.md) › Where the map is shown) | Ctrl+Alt+M |
| Search in the browser (`browser.search`; shows it when hidden). In the search field: Up and Down move through the results, Enter adds the selection to the selected track, Escape clears the search and then leaves the field | Ctrl+F |
| Open the quick-add palette (`view.quickAdd`; [spec](spec/browser.md#quick-add)): type part of a name, Up and Down move, Enter or a click adds the lit device to the selected track (or a new one) or the lit sample or MIDI file as a clip on that track (a new track when it cannot hold the file), Escape or a click outside closes | Ctrl+P |
| Open or close Settings (`settings.open`) | Ctrl+, |
| Make the whole window larger, smaller, its normal size (`view.zoomIn`, `view.zoomOut`, `view.zoomReset`; 50–200 % in 10 % steps, kept in `settings.txt`, [spec](spec/window-zoom.md)) | Ctrl+Plus, Ctrl+Equals; Ctrl+Minus; Ctrl+0 |
| Choose the Arrangement's tools while it has the keyboard and its toolbar shows: Select, Range, Split, Erase, Draw, Mute (`arrangement.tool1` … `arrangement.tool6`; [spec](spec/arrangement-editing.md#tools)) | 1; 2; 3; 4; 5; 6 |
| The Arrangement's grid while it has the keyboard: finer, coarser, triplets, snap (`arrangement.gridNarrow`, `.gridWiden`, `.gridTriplet`, `.gridSnap`; [spec](spec/arrangement-editing.md#the-grid)) | Ctrl+1; Ctrl+2; Ctrl+3; Ctrl+4 |
| Swap the selected comped parts for the take above or below (`selection.takeUp`, `selection.takeDown`; [recording](spec/recording.md#take-lanes)) | Alt+Up; Alt+Down |
| Draw audio clips' waveforms larger or smaller in the Arrangement, the sound unchanged (`view.waveformZoomIn`, `view.waveformZoomOut`; ×1–×16 in ×1.25 steps, [spec](spec/arrangement-editing.md)) | Ctrl+Alt+Up; Ctrl+Alt+Down |
| Undo, redo (`edit.undo`, `edit.redo`) | Ctrl+Z; Ctrl+Shift+Z, Ctrl+Y |
| Copy, cut, paste the selected clips (`selection.copy`, `.cut`, `.paste`) | Ctrl+C, Ctrl+X, Ctrl+V |
| Duplicate, delete the selected clips (`selection.duplicate`, `.delete`); in the piano roll, after a click in it, Delete deletes the selected notes instead. The duplicate key is Ctrl+D, or Ctrl+B with the Draw-first preset | Ctrl+D; Delete, Backspace |
| Mute or unmute the selected clips, or with a range painted in the Arrangement the clips under it, or in the piano roll the selected notes (`selection.mute`) | 0 |
| Select every clip in the arrangement (`selection.selectAll`); with a track header selected, every track (the returns left out); in the piano roll, after a click in it, every note instead | Ctrl+A |
| In the piano roll, after a click in it: copy, cut, paste, duplicate the selected notes (the same `selection.*` keys; with no note selected, or nothing copied for a paste, they act on the clip) | Ctrl+C, Ctrl+X, Ctrl+V, Ctrl+D (Ctrl+B with Draw-first) |
| In the piano roll: choose the Select, Draw, Paint, Erase, Slice, Mute tool (`pianoRoll.tool1` … `.tool6`, [spec](spec/ui-clip-editor.md) › Drawing notes, › Muting) | 1, 2, 3, 4, 5, 6 |
| In the piano roll: select every note, clear the selection (`pianoRoll.selectAll`, `.deselect`) | Ctrl+A; Escape |
| In the piano roll: move the selected notes to the previous, the next grid line, the first of them on the line and the others keeping their distance to it (`pianoRoll.earlier`, `.later`) | Left; Right |
| In the piano roll: move the selected notes a fine step (a 1/128 note) earlier, later, off the grid (`pianoRoll.earlierFine`, `.laterFine`) | Alt+Left; Alt+Right |
| In the piano roll: move the selected notes a semitone, an octave up or down (`pianoRoll.up`, `.down`, `.octaveUp`, `.octaveDown`) | Up, Down; Shift+Up, Shift+Down |
| In the piano roll: take the selected notes' ends to the previous, the next grid line, over the next note of the key too (`pianoRoll.shorter`, `.longer`; never shorter than a step) | Shift+Left; Shift+Right |
| In the piano roll: make the selected notes a fine step shorter, longer, off the grid, over the next note of the key too (`pianoRoll.shorterFine`, `.longerFine`) | Alt+Shift+Left; Alt+Shift+Right |
| In the piano roll: select the next, the previous note on each selected key, the notes staying where they are (`pianoRoll.selectNextOnKey`, `.selectPreviousOnKey`, [spec](spec/ui-clip-editor.md) › Selecting from the keyboard) | Ctrl+Right; Ctrl+Left |
| In the piano roll: select the clip's next, previous note, in time and then by key (`pianoRoll.selectNextNote`, `.selectPreviousNote`) | Ctrl+Up; Ctrl+Down |
| In the piano roll: move each selected key's selection end one note later, earlier, as Shift and an arrow do in text (`pianoRoll.growSelectionOnKey`, `.shrinkSelectionOnKey`) | Ctrl+Shift+Right; Ctrl+Shift+Left |
| In the piano roll: move the selection's end one note later, earlier in the clip (`pianoRoll.growSelection`, `.shrinkSelection`) | Ctrl+Shift+Up; Ctrl+Shift+Down |
| In the piano roll: switch between the Select and Draw tools (`pianoRoll.draw`, [spec](spec/ui-clip-editor.md) › Drawing notes) | B |
| In the piano roll: make the grid finer, coarser (`pianoRoll.gridNarrow`, `.gridWiden`, [spec](spec/ui-clip-editor.md) › Grid and snapping) | Ctrl+1; Ctrl+2 |
| In the piano roll: turn the triplet grid on or off (`pianoRoll.gridTriplet`) | Ctrl+3 |
| In the piano roll: turn snapping to the grid on or off (`pianoRoll.gridSnap`) | Ctrl+4 |
| In the piano roll: zoom time to the selected notes (the whole clip when none is selected); to the whole clip (`pianoRoll.zoomSelection`, `.zoomClip`, [spec](spec/ui-clip-editor.md) › Zoom and scroll) | Z; Shift+Z |
| In the piano roll: loop the clip over the time selection (again on the same stretch: off), or turn the clip's loop on or off (`pianoRoll.loop`, `clip.setLoop`, [spec](spec/ui-clip-editor.md) › Shortcuts) | Ctrl+L |
| In the piano roll: Legato on the selected notes, or on every note when none is selected (`pianoRoll.legato`, [spec](spec/ui-clip-editor.md) › Other note tools) | Alt+L |
| In the piano roll: join the selected notes on one key, over any gap between them; fit the selected notes to the time selection (`pianoRoll.join`, `.fitToTime`, [spec](spec/ui-clip-editor.md) › Joining, fitting, cropping and splitting) | Ctrl+J; Ctrl+Alt+J |
| In the piano roll: crop the clip to the time selection; split notes at the time selection's edges or the insert mark, else chop them on the grid (`pianoRoll.crop`, `.splitNotes`; while the piano roll has the keyboard its own keys come before the window's) | Ctrl+Shift+J; Ctrl+E |
| In the piano roll: raise, lower the selected notes' velocity range by one (`pianoRoll.rangeUp`, `.rangeDown`, [spec](spec/ui-clip-editor.md) › Velocity range) | Alt+Shift+Up; Alt+Shift+Down |
| In the piano roll: move the loop's start or end, the loop, the clip's start or end marker (on the grid; Alt free); zoom time, scroll it ([spec](spec/ui-clip-editor.md) › Layout) | drag a handle, the loop bar or a marker on the ruler; drag the ruler up and down, sideways |
| In the piano roll: play a key of the key column through the track's instrument while it is held; Ctrl+click, Ctrl+drag select the notes of that pitch or those pitches ([spec](spec/ui-clip-editor.md) › Playing the keys) | click, drag on the key column; Ctrl+click, Ctrl+drag |
| In the piano roll: move the selected notes' starts and keep their ends; copy the selection to where it is let go; change the selection's velocity ([spec](spec/ui-clip-editor.md) › Resizing, › Moving, › Velocity) | drag a note's left edge; Ctrl+drag a note (Cmd on macOS); Alt+drag a note up or down (Option on macOS) |
| In the piano roll: give every stem a line spans its height; make the velocity lane taller or shorter ([spec](spec/ui-clip-editor.md) › Velocity, › Layout) | drag from an empty spot of the velocity lane, or Alt+drag in it; drag the lane's top edge |
| Split the selected clip where it was clicked (`selection.split`; [spec](spec/arrangement-editing.md#splitting)) | Ctrl+E |
| Consolidate the selected clip into one new clip (`selection.consolidate`; [spec](spec/arrangement-editing.md#consolidating)) | Ctrl+J |
| Group the selected tracks (`selection.group`); with devices picked in a strip's list or the chain, put them into a device group ([spec](spec/device-groups.md)) | Ctrl+G |
| Take the picked device group of one branch apart (`selection.ungroup`) | Ctrl+Shift+G |
| In the Launcher view, with a clip slot selected: launch it (`selection.launch`); select the slot above, below, in the track to the left or right (`selection.up`, `.down`, `.left`, `.right`; [spec](spec/ui-session-view.md) › Launching and selecting) | Enter; Up, Down, Left, Right |
| With a track picked and nothing picked on it since: its volume 1 dB up or down, with Shift 0.1 dB, and its pan (`selection.up`, `.down`, `.upFine`, `.downFine`, `.left`, `.right`; [spec](spec/arrangement-editing.md#the-arrow-keys-on-a-track)) | Up, Down; Shift+Up, Shift+Down; Left, Right |
| Select the track before or after the selected one (`selection.previousTrack`, `selection.nextTrack`) | Ctrl+Up; Ctrl+Down |
| Quantise the piano roll's selected notes, the notes that start in its time selection, or all its notes, with the settings Quantise in the note tools' Transform tab keeps (`pianoRoll.quantize`, [spec](spec/ui-clip-editor.md) › Quantise) | Ctrl+U |
| Open or close the shown track's plug-in editor — the device the chain panel selects, else the track's first running plug-in (`view.plugin`; [spec](spec/ui-clip-editor.md) › The device chain) | P |
| Add an arrangement marker at the playhead, or at the play start marker while stopped (`marker.addAtPlayhead`; [spec](spec/arrangement-editing.md#markers)) | M |
| Turn arrangement looping on or off; on without a loop region makes one over the first 4 bars (`transport.setLoopEnabled`; [spec](spec/arrangement-editing.md#loop-region)); while the piano roll has the keyboard the key is the clip's own loop instead | Ctrl+L |
| Next, previous project (`project.next`, `project.previous`) | Ctrl+Tab, Ctrl+Shift+Tab |
| New project or open one (`file.new`), open one (`file.open`) | Ctrl+N, Ctrl+O |
| Save, save as (`file.save`, `file.saveAs`); save as template (`file.saveTemplate`) | Ctrl+S, Ctrl+Shift+S; none |
| Show which version of Suhina this is (`help.about`, Help › About Suhina, [spec](spec/about.md)) | none |

Copy, cut and paste are Ctrl+C, Ctrl+X and Ctrl+V on Windows and Linux and Cmd+C, Cmd+X and
Cmd+V on macOS. The window reports them, and the other system keys for the same thing (Shift+Delete,
Ctrl+Insert and Shift+Insert on Windows, and the Cut, Copy and Paste keys some keyboards have), as
cut, copy and paste rather than as keys; the keymap reads them as Ctrl+X, Ctrl+C and Ctrl+V, so
rebinding `selection.copy` and the others still works. A paste arrives only while the system
clipboard holds text, so copying a clip or notes in Suhina also puts a short line there.

Paste places the copies right after the selected clip, or at the playhead on the selected track; like a
moved clip, it replaces what it covers unless the stacking setting for its kind is on
([arrangement editing](spec/arrangement-editing.md)). Duplicate does the same. Every key that acts
on clips acts on the whole selection — Ctrl-click a clip to add it, Shift-click to take the run up
to it — and the whole list is one undo step.

The piano roll's own keys (`pianoRoll.*`) work only after a click in it; anywhere else Escape and
the arrows keep their other uses (the sample map, the browser's search), and the number keys
(1 to 6) with them. In the piano roll, paste
puts the copied notes right after the selected notes, or at the playhead when it is inside the
clip, else right after where they were copied from; pasted and duplicated notes are selected
([clip editor spec](spec/ui-clip-editor.md) › Shortcuts).

In the Launcher view, copy and paste act on the selected clip slot (the one clicked last): Ctrl+C
copies its clip, Ctrl+V puts the copied clip in it, replacing what it holds. That is how an
arrangement clip goes into a slot: Ctrl+C on the clip, Tab, click a slot, Ctrl+V
([Launcher view](spec/ui-session-view.md) › Between the views). Cut, duplicate and delete act on
arrangement clips only.

Zoom in has two keys, `Ctrl+Plus` and `Ctrl+Equals`. On macOS `+` is typed as Shift and `=`, and
while Cmd is held the window reports that key as `=`, never `+`: `Ctrl+Plus` cannot fire there, and
`Cmd+=`, the usual zoom-in key on a Mac, does. Both work on Windows and Linux, and a keyboard with a
key of its own for `+` uses `Ctrl+Plus`.
