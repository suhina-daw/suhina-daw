---
description: Functional spec of the MIDI clip editor (piano roll): layout, toolbar size and icons, the six tools and the Mute tool, the clip panel's note tools (Notes and Transform tabs), grid and snapping, zoom, drawing, selecting, moving, resizing, velocity, quantise, scales, ghost notes, slicing, a playable key column, chords, shortcuts and keymap presets, and the note.* and preview.* commands
read_when: piano roll, clip editor, velocity range, rolled velocity, note.setVelocityRange, select next note, step through notes, Ctrl+arrow selection, grow selection, keyboard selection, join notes, fit to time range, crop clip, split clip, set 1.1.1 here, clip.setOrigin, right-click menu, context menu, invert selection, toolbar, toolbar size, toolbar icons, tool icons, draw tool, paint tool, erase tool, slice tool, mute tool, muted note, note.setMuted, MIDI tools, note tools, Notes tab, Transform tab, keep chords together, clip panel, transpose, humanise, humanize, fit to scale, invert, reverse, legato, stretch, randomise velocity, ramp velocity, B key, number keys choose a tool, right button and wheel, Shift and Draw, pulled to the top, maximise piano roll, piano roll grid value, grid menu, adaptive grid, fixed grid, snap to grid, snap off, triplet grid, narrow grid, widen grid, Ctrl+1, Ctrl+2, Ctrl+3, Ctrl+4, MIDI editor, note editing, draw notes, select notes, move notes, resize notes, velocity lane, velocity, grid, snapping, Alt off-grid, zoom, detail area height, scale highlighting, fold, ghost notes, quantise, quantize, inline quantise, clip column, selection info, slice, glue, chords, strum, playable keyboard, key column plays, preview.noteOn, preview.noteOff, note.add, note.delete, note.move, note.resize, note.setVelocity, note.split, note.list, note.quantize, Ctrl+U, note.copy, note.cut, note.paste, note.duplicate, copy paste notes, arrow keys, select all notes, keymap preset, Draw-first, Select-first, Mouse-first, mouse switches, duplicate key, workflow mode, workflow menu, Custom mode, double-click, double-click adds a note, double-click deletes a note, triple click, least height, short detail area, close the piano roll, hide editor, close button, collapse the detail area, notes in view, centred notes, ruler, loop row, loop region, loop handles, loop start, loop end, clip loop, start marker, end marker, clip length, clip offset, clip.setLoop, clip.setLength, clip.double, clip.setStart, ruler drag zoom, ruler scroll, zoom to selection, zoom to clip, Z, Shift+Z, notes outside the loop, shaded notes, left edge, resize the start, startBy, Ctrl+drag copies, copy by dragging, Alt+drag velocity, velocity line, draw a line in the velocity lane, velocities, velocity lane height, lane top edge, audition, hear notes while editing, preview.noteOn keys, ghost menu, ghost notes of other clips, notes of other clips, playing together, write a bass line against the chords, faint notes behind, Scale menu, clip scale, clip.setScale, clip.scale, project.setDefaultScale, default scale, scale rows, key column mark, Fold, Fold to scale, folded rows, MPE, pitch bend per note, note expression, note.setExpression, pitch curve, bend points
type: spec
status: draft
last_verified: 2026-12-31
covers:
  - crates/ui/src/detail/piano_roll.rs
  - crates/ui/src/detail/piano_roll_grid.rs
  - crates/ui/src/detail/piano_roll_ruler.rs
  - crates/ui/src/detail/piano_roll_gestures.rs
  - crates/ui/src/detail/piano_roll_ghosts.rs
  - crates/ui/src/interaction/timeline_grid.rs
  - crates/ui/src/detail/piano_roll_scale.rs
  - crates/ui/src/detail/piano_roll/clip.rs
  - crates/ui/src/detail/piano_roll/keys.rs
  - crates/ui/src/detail/midi_tools.rs
  - crates/ui/src/detail/detail_view/midi_panel.rs
  - crates/ui/src/detail/detail_view.rs
  - crates/session/src/notes.rs
  - crates/session/src/scales.rs
  - crates/session/src/note_tools.rs
  - crates/session/src/clip_edits.rs
  - crates/model/src/roll.rs
  - crates/session/src/preview.rs
  - crates/session/src/clip_shape.rs
---

# UI: clip editor (MIDI piano roll)

Functional spec of the editor that opens in the detail area for a MIDI clip: a piano roll with a
keyboard on the left, a note grid, and a velocity lane below. Only structure and behaviour; the look
comes from [`docs/design/brief.md`](../design/brief.md) and the measurements from
[`docs/design/components.md`](../design/components.md) › Clip editor.

**Sources.** Suhina's own design, written in our own words under the clean-room rules
(`CONTRIBUTING.md` › Clean-room); nothing here comes from another product's code, files or
artwork. Items marked **(to decide)** are open design questions to settle when they are built.

**What is built.** Each section says which parts the first version builds (**Built**) and which
come later (**Later**, with the issue that tracks it). The first version is
[issue #200](https://github.com/suhina-daw/suhina-daw/issues/200)'s first pull request: a piano roll
for a selected arrangement clip, drawing, selecting, moving, resizing and deleting notes, a velocity
lane, the grid and zoom, and the `note.*` commands.

## Where it opens

Active notes and velocity stems retain a minimum 3:1 contrast against the editor surface,
including clips with very dark imported colors. This is a display adjustment only; the
saved clip color is unchanged. Note labels choose contrasting ink from the actual fill,
not from velocity or opacity. Muted, erased and out-of-window notes remain dimmed.

- **Built:** the detail area shows one of two views, and one click never changes which. The
  **devices view** (the app starts in it) shows a track's devices on their own: a click on a track
  header shows that track's, and one click on a clip, MIDI or audio, only selects the clip, the
  devices staying in view. The **clip view** shows a clip: a MIDI clip's properties column on the
  left and the piano roll in the rest, an audio clip's properties and its audio editor. A
  **double-click on a clip** opens the clip view on it (opening a hidden detail area); while the
  clip view shows, one click on another clip shows that clip, and a click on a track header or an
  empty spot of a lane keeps the clip view, which says *No clip selected* at the height the clip
  view had (its splitter sizes it as a clip's). A **double-click on a track header** shows the
  devices view again (below). With the devices stacked (Settings › Devices › Device chain layout: Stack) the
  piano roll still lies along the bottom as in a row: only the devices stack, in a column of their
  own beside the view, and never the piano roll.
- **Built:** a clip selected in a Launcher slot opens it too (the Clip / Devices switch below).
- **Later ([#343](https://github.com/suhina-daw/suhina-daw/issues/343)):** the piano roll edits
  that slot's clip with the same commands (`scene` instead of `index`). A double-click on a clip
  opens the detail area if it is closed.
- **Built ([#505](https://github.com/suhina-daw/suhina-daw/issues/505)):** a **Clip / Devices**
  switch, so a MIDI clip's track devices stay one click away. While the detail area shows a clip
  that has an editor (a MIDI clip, in the Arrangement view or in a slot), the clip column's title
  row ends in a two-part switch, **Clip** and **Devices** ([components](../design/components.md)
  › Clip properties). **Devices** puts the track's device chain where the piano roll was: the clip
  column stays on the left with the switch in it, and the chain fills the rest. With the devices
  stacked, **Devices** opens them in a column at the right of the view, above the detail area as the
  browser is beside it, and the piano roll (or an ARA plug-in's editor) stays open under it with
  its keys; both parts of the switch are lit then, and **Clip** or **Devices** clicked again shows
  the editor alone. The column is a stacked panel wide (one column of parameters per device, so a
  panel fits it: its first page shows, and its chevron opens the rest down the column; the column
  scrolls when its devices are taller than it), open whole or closed, as a track's devices in a row are: a drag of its splitter
  past half its width or a double-click on it closes it. Closed, it keeps its splitter along the
  view's right edge, and a drag of it to the left past half its width or a double-click opens it
  again. The stacked detail area itself is open whole or closed the same way, and closed keeps its
  splitter along the window's right edge as a row keeps its splitter along the bottom. With the devices in a row, Settings › Devices › **Devices beside piano
  roll** (off by default, `stack_in_piano_roll`) does the same: **Devices** opens the column
  beside the editor instead of putting the chain in its place. The MIDI clip retains its resizable detail area in both tabs. A device row alone has
  two states: open at 200 logical pixels, whichever devices it holds, or closed. Dragging the splitter down past half that height closes
  it, dragging it up opens it whole; no height in between cuts its panels.
  The panels in the row are one height, the tallest's, at least a compact panel's and at most the
  area's, with their contents at the top; a panel the theme gives a height (`.device { height }`)
  keeps it, and a plug-in's embedded editor takes the area's height (#1238).
  Dropping an instrument, effect or plug-in there adds it to
  that track as it always does. **Clip** brings the piano roll back. **Ctrl+Shift+D** (the keymap
  action `view.devices`) and **View › Show devices** / **Show clip** do the same; they open the
  detail area first when it is hidden. A surface program's `view.clip` opens the selected clip's
  editor and switches to the Launcher or the Arrangement as the clip sits. An audio clip has no
  switch: its track's devices already
  show beside its properties, and the key leaves it as it is, unless its track has a plug-in that
  edits clips (below). The window publishes the area's state as the reading `view.state`
  (`detail_open`, `detail_devices`), so a controller's Detail View and Clip/Device View LEDs follow
  it, including changes made by the keyboard or the View menu.
- **Built ([#594](https://github.com/suhina-daw/suhina-daw/issues/594)):** an **audio clip on a
  track whose plug-in edits clips** (ARA, such as a pitch editor; [ADR
  0028](../decisions/0033-ara-hosting.md)) has that plug-in's editor where a MIDI clip has its piano
  roll: the clip column on the left, the editor in the rest, embedded in the window whatever
  Settings › Plug-ins says for other editors (Windows, X11 on Linux; macOS opens it in a window of
  its own), asked to take the room there as the piano roll does (`fit_editor`; a plug-in that
  lets its editor be resized takes it within its limits, one of a fixed size is cut off at the
  edges), and the detail area does not grow for it. **Float** above it takes it out to a window of its own; the area then says so, with
  **Dock**, which brings it back, and **Close editor**. On the track's **ARA** tab, drag
  the top divider to resize the bottom panel, even with no editor embedded. Each host's
  header has its own **Float** or **Dock** button. Its keys are its own while it has the
  keyboard: a click in it gives it the keyboard, so Ctrl+Z there undoes the plug-in's edit, not
  Suhina's last step. The plug-in is told which clip is selected, so its editor shows that
  clip, and selecting another clip on the track shows that one. The editor opens on its own the
  first time a clip is shown; closed, the area offers **Open editor**, and it stays closed for that
  clip until the clip is selected again. The clip column has the **Clip / Devices** switch, which
  works as for a MIDI clip (Devices shows the chain, the plug-in's editor among it). The plug-in belongs to the clip ([ARA hosting](ara-hosting.md) › The plug-in belongs to the clip): the clip's right-click menu has **Edit with** and the plug-in's name for a clip that does
  not play through it yet, **Open in** for one that does, and **Stop editing with** to take it off
  (`clip.setAra`); **Alt+M** (`view.araEditor`) is Edit with or Open in for the selected clip: it
  selects **Clip**, opens the detail area and the editor. They work on any audio clip in the
  Arrangement while such a plug-in is installed (Melodyne first): on a track without it, it
  becomes the track's clip host, first in its chain and not in its device lists, and its editor
  opens in the clip's place once it runs with the clip; the status bar says so meanwhile. A
  double-click on a clip that plays through it opens the editor; other clips on the track open
  nothing there.
  Moving or trimming the clip changes it in the editor at once, the editor staying open; when the
  plug-in has to be loaded again (it was added to a track with no audio clips yet), an editor
  that was open opens again.

  The switch is window state, like Shift+Tab: not a command, not an undo step, not saved. It
  lasts while the same clip stays selected; a **double-click on a clip** shows its editor again (one
  click only selects it). While the devices show, the piano roll's keys and Ctrl+U do nothing
  (there are no notes on screen), the splitter's least height is the device panels' compact height, 200 px, as with a clip (the height dragged freely is for a clip's view and the devices reached from it; a track's devices, reached by clicking the track, are open at a compact panel's height or closed, never between: a drag on the splitter past half that height closes or opens the area, and a double-click closes it; a plug-in's editor embedded in the chain gets its full height, taking the view's least room when it needs to), and nothing
  is pulled to the top.
- **Built ([#505](https://github.com/suhina-daw/suhina-daw/issues/505)):** a **double-click on a
  ordinary track** shows its devices: on an Arrangement track header ([arrangement
  editing](arrangement-editing.md) › Tracks), on a Launcher column's name, or on the
  Launcher channel strip's own background ([Launcher view](ui-session-view.md) › Mixer).
  A group or folder header instead toggles its fold state; the group's channel-strip
  background still opens its devices. **Main** answers the same way on its Arrangement header,
  its Launcher header and its channel strip's own background
  ([#1800](https://github.com/suhina-daw/suhina-daw/issues/1800)). The track
  is selected (the first click of the two already does that), the detail area opens if it was
  hidden (Shift+Tab, View › Hide detail area, or the splitter), and it shows that track's device
  chain. A device's panel answers a click with its selection (a 1 px `selection` outline in the
  theme's yellow, one device at a time) and a right-click with its menu: **Remove device** takes it off
  the track, settings and all (`device.remove`), one undo putting it back; the Delete key
  removes the selected device while the chain shows. The panel's top-left switch **bypasses**
  the device or enables it again (`device.setEnabled`): a bypassed **effect** passes the sound
  through untouched, and a bypassed **instrument**'s notes play the track's plain tones (as on a
  track without an instrument); either way its settings are kept and its name dims. On an Arrangement
  header or a channel strip, a clip selected on that track stays
  selected and the switch goes to **Devices**, and a clip selected on another track is no longer
  selected; a click on a Launcher column's name clears the slot selection already, so there the
  devices show on their own. A single plain click on an Arrangement header does the same with a
  clip selected on another track (a clip on the clicked track stays selected), so an open detail
  area moves to the clicked track at once, a group's included, whose double-click folds it
  ([#1339](https://github.com/suhina-daw/suhina-daw/issues/1339)); a hidden area stays hidden
  until the double-click. With Ctrl or Shift the click only changes the track selection. A double-click on a
  control in the header or the strip (a button, a fader, a knob, a value) is that control's own,
  as before.

## Coordinates

- **Time** is in beats from the start of the clip's content (its first beat is 0), the same beats
  the model stores (`Note::time`, `Note::duration`). The ruler shows bars and beats of the content
  (bar 1 at beat 0), in the project's time signature.
- **Pitch** is the MIDI key, 0 to 127. Key names use the convention of naming MIDI 60 **C3**, so
  the lowest key is C-2 and the highest G8. Every C is labelled.
- **Velocity** is shown and edited as 1 to 127 (MIDI). The model keeps 0.0 to 1.0; a command's
  velocity v is stored as v / 127, and shown as the stored value × 127, rounded. 0 is not a
  velocity (it means a note-off in MIDI).
- A clip may share its content with other clips (a duplicated clip, a Live Set's clips that
  point at one content, ADR 0001). The first note edit that changes such
  a clip's notes gives that clip its own copy of the content, with the edit, in the same command
  and so the same undo step; the other clips keep the content as it was
  ([#352](https://github.com/suhina-daw/suhina-daw/issues/352)). The copy keeps the content's
  name. An edit that changes nothing, or fails, copies nothing. A shared pattern (a content
  with lanes for named tracks) stays one content: editing it through one placement changes every
  placement, as it is meant to. **Later:** a linked copy the user asks for (a clip that stays
  shared on purpose), shown on the clip.

## Layout

From left to right: the clip's panel with its note tools (› Clip column, › Note tools; built,
#1222), the editor. The editor, top to bottom:

1. **Toolbar** (built, [#442](https://github.com/suhina-daw/suhina-daw/issues/442), icons
   [#443](https://github.com/suhina-daw/suhina-daw/issues/443) and
   [#460](https://github.com/suhina-daw/suhina-daw/issues/460)): from near its left edge the
   tools, then the note clipboard, then **Quantise** and the note tools' toggle, then the **Rows**
   group (**Fold** and **Scale**, framed together) and **Highlight** framed on its own beside it,
   since it turns on by itself (› Scale and key,
   [#347](https://github.com/suhina-daw/suhina-daw/issues/347)), each group after a divider; at
   the right the **workflow menu** (› Workflow modes), the **ghost menu** (› Ghost notes), a
   divider, the piano roll's grid value with its **Grid** caption (› Grid and snapping) and, at the
   very end, the **×** that hides the editor (› Least height and closing). The menus look as the
   Rows group's toggles do: no fill until the pointer is over one or its list is open, rounded
   corners, their words in the same small type with a chevron a little way after them, each as wide
   as its words; the grid menu's **Grid** caption is dim inside it. The buttons' fills, the chosen
   tool's too, have rounded corners, and their icons leave a little room above and below inside
   them. The corner above the keys holds the
   piano roll's own settings (three dots) at its left and the **Audition** headphones at its
   right (› Key column). With less room the toolbar gives way in steps, never leaving a part out
   while the next step would do: first the **Grid** caption, then the Rows group's words (their
   icons stay, each named by its tooltip), then the clipboard's four buttons fold into one
   **Edit** menu (Cut, Copy, Paste, Duplicate), then the workflow and ghost menus keep only their
   arrows. The tools, Quantise, the note tools' toggle, the grid value and the × always show. **Later:** tabs for Notes, Envelopes and Expression.

   The tools are **Select**, **Draw**, **Paint**, **Erase**, **Slice** and **Mute** (› Drawing
   notes, › Muting), each an
   icon button: the shape is Suhina's own artwork, one SVG per button in
   [`assets/icons/piano-roll/`](../../assets/icons/piano-roll/) drawn in `currentColor` (the × that
   hides the editor is still drawn in code), on a 14 px box with lines about 1.1 px wide, in `text.secondary`; the
   chosen tool's is `text.primary` on `control.activeBackground`. A click chooses the tool; the
   number keys **1** to **6** do too, after a click in the piano roll (› Shortcuts). The pointer
   over a button shows its name and its current key, such as "Draw (2)", and the button has that
   name as its accessible label, so a reader and a test find it by name.

   The six tool shapes (a filled pointer with a stem, a pencil, a brush, an eraser, a blade
   cutting, a speaker with a cross beside it) are told apart at 14 px and at the larger toolbar
   sizes below; the clipboard's are scissors, two pages (Copy), a clipboard (Paste) and a page in
   front of another (Duplicate), quantise is notes of several lengths on a line, the MIDI tools
   three sliders and the audition headphones. The Arrangement's tools draw the same artwork.

   The pointer over the grid is the chosen tool: for Draw, Paint, Erase, Slice and Mute the
   system pointer is hidden and the tool's toolbar icon is drawn in its place (the theme's own
   artwork for the button, `piano.draw` and the others, when it has one, so the pointer changes
   with the toolbar), 18 points, in `text.primary` ringed with a point of `window.background` so it reads over notes, with its
   working point on the pointer: the pencil's and the brush's tip, the eraser's rubbing edge, the
   blade's point (a slice cuts at the pointer's x), the middle of the mute sign (the windowing
   layer has none of these cursors). Select shows the arrow. Draw shows the resize cursor over a note's start or end and the copy
   cursor over a note with Ctrl (Cmd on macOS) held, as Select does, since it resizes and moves a
   note it presses on; Erase, Slice, Mute and Paint act on what they touch, edges included, so they keep
   their icon there. Dragging a note shows the grabbing hand, resizing it the resize cursor.
   Where a menu or a window covers the grid, the pointer is that one's.

   **Piano roll toolbar size** is a setting, Settings › Clip editor › Piano roll › **Piano roll toolbar size**: **Normal**
   (100 %), **Large** (125 %, the default) and **Larger** (150 %). It scales the toolbar's height,
   every button's box and the icon strokes inside it together, so the icons stay 1.1 px at Normal
   and grow with the box; the rest of the editor (grid, notes, ruler) does not change with it. The
   toolbar's height is its tallest control either way, and a size too large for the toolbar's
   room is shown at the largest that fits, never clipped.

   After a divider, **Cut**, **Copy**, **Paste** and **Duplicate** icon buttons run what
   Ctrl+X, Ctrl+C, Ctrl+V and the duplicate key run (› Copy, cut, paste and duplicate) on the
   selected notes; they are greyed out (a `text.hint` shape, no highlight, no action) when there
   is nothing to act on: no note selected for Cut, Copy and Duplicate, nothing copied for Paste.
   The **MIDI tools** icon (three horizontal sliders) shows and hides the clip panel's note tools
   (› Note tools); it is highlighted while they show, and a click on it is window
   state only, not a command. The **Audition** icon (headphones, built
   [#351](https://github.com/suhina-daw/suhina-daw/issues/351)) in the corner above the keys
   turns the audition on and off (› Playing the keys); it is off when Suhina starts, highlighted
   while on, and a click on it is window state only, not a command. The grid menu stays at the
   right end of the toolbar (› Grid and snapping); the quantise controls are in the clip's
   properties column (› Quantise).
2. **Ruler** (built, the loop row and the markers [#353](https://github.com/suhina-daw/suhina-daw/issues/353)):
   36 px tall. On top a 14 px **loop row**: a bar from the clip's loop start to its loop end with
   a **handle** at each end (named "Loop start" and "Loop end" for readers and tests), bright while
   the clip loops; while it does not, the bar is drawn dim where turning the loop on would put it
   (from 0 over the clip's length, as `clip.setLoop` with `loop: true` makes it). Under it the bar
   numbers and bar lines, and the clip's **start marker** (its offset: where in the content it
   starts playing, "Clip start marker") as a line with a flag pointing right, and, for a clip that
   does not loop, its **end marker** (the offset plus the length, "Clip end marker") with a flag
   pointing left. A looping clip shows no end marker: its loop's end is where its content ends,
   and its length on the arrangement is the arrangement's.
   - Dragging a handle moves that end of the loop, dragging the bar between the handles moves the
     loop and keeps its length, dragging a marker moves it; each lands on the piano roll's grid
     (› Grid and snapping: the nearest line at this zoom, or anywhere with snapping off), and
     anywhere with **Alt** held. The ruler shows the new place while it is dragged, and letting
     go runs one command, one undo step: `clip.setLoop {start, end}` for the loop (which also
     turns a loop that was off on), `clip.setStart {offset}` for the start marker,
     `clip.setLength {length}` for the end marker. A drag that changes nothing runs nothing.
   - The drag keeps every value the commands take, so a drag never fails: the loop never shorter
     than a grid step (a hundredth of a beat when it does not snap) and its ends never cross; the
     start marker before the loop's end, or before the end marker; the clip never shorter than a
     step and, on the arrangement, never longer than the room up to the next clip on its lane.
   - Moving the start marker of a clip that does not loop keeps its end marker where it is, so the
     clip gets longer or shorter by as much (an arrangement clip keeps its place on the
     arrangement); a looping clip keeps its length.
   - A click on the loop bar turns the loop on or off (`clip.setLoop {loop}`).
   - Within 4 px of a handle or a marker the pointer shows resizing, over the bar it grabs.
   - Dragging anywhere else on the ruler zooms and scrolls time (› Zoom and scroll).
3. **Key column and note grid** (built): one row per key, black-key rows darker than white-key
   rows, a stronger line under every C; bar lines stronger than grid lines. The editor spans the
   part of the content the clip plays: to the loop's end when the clip loops, else to its offset
   plus its length; the grid past that is shaded, and so is the grid before the part the clip
   plays (before its start marker, or before its loop's start when that is earlier). Notes in a
   shaded part are drawn at a little under half their opacity, so a note outside the loop reads
   as not playing; they stay notes like any other (selected, moved and listed as before). Notes are drawn in the track color, their opacity rising
   with velocity; a selected note has a light outline and is filled with the accent, or with `text.primary` where the clip's color is close to the accent; every note shows its name, cut at the block's edge when it
   does not fit.
   **Playhead** (built): while the transport runs, a 1 px line in the accent color over the
   ruler, the grid and the velocity lane shows where playback is in the clip's content, mapped
   through the clip's start, offset and loop (a looping clip shows it going round its loop), in
   step with the Arrangement view's playhead. Outside the clip, or while stopped, there is none.
4. **Velocity lane** (built): under the grid, sharing its time axis, 72 px tall (less in a short
   detail area: at most 30 % of the room under the ruler, and never so tall that fewer than five
   key rows are left above it; when that leaves it under 12 px it is not drawn at all, and the
   key rows take its room). One stem per note at the note's start, whether its key row is in view
   or not: a line 2 px wide from the lane's foot up to its velocity, a round head there, and from
   the head a thin line along the note's length, so notes starting together (a chord) are told
   apart by their heights. With notes selected, their stems are lit and the others step back; a
   muted note's stem takes the muted color. The key column names 127, 64 and 1 beside the lane,
   and a faint line marks 64 across it. A press grabs the stem nearest the pointer: the nearest
   start, and among notes starting together the head nearest the pointer's height, a selected
   note before the others. **Built
   ([#351](https://github.com/suhina-daw/suhina-daw/issues/351)):** the lane's **top edge** can be
   dragged, the pointer within 3 px of it showing a vertical resize cursor (its accessible label is
   "Velocity lane top edge"): up makes the lane taller, down shorter, from 24 px to 480 px and never
   so tall that fewer than five key rows are left above it, so the least height above still holds.
   The height is window state, kept until Suhina closes (not saved, not a command, not an undo
   step); until it is dragged the lane takes the default height above. **Later:** the lane's tools
   (randomise, ramp, deviation) ([#351](https://github.com/suhina-daw/suhina-daw/issues/351)).

Everything scales with the detail area: the detail area's splitter (exists) makes the editor taller
or shorter, and the key rows and the velocity lane keep their own heights while the visible range
of keys grows and shrinks.

### Least height and closing

**Built:** the smallest open detail area (in a row under the view) with a clip in it, its piano
roll, an audio clip's panel or a plug-in's clip editor, is the device panels' compact height,
200 px, the area's default height: the piano roll then has its toolbar, its ruler and more than
five key rows at the default 12 px row height, and the clip column beside it its title and its
Start, End, Loop and tools rows whole. The splitter, dragged down, stops at that height, so no
panel gets too short to use; several clips picked add their strip's rows when the piano roll needs
more. Above it the view keeps its own least height (160 px), as before. A track's devices are open
at that height or closed.

The editor closes three ways, and each does the same as **View › Hide detail area** (Shift+Tab):
the detail area is hidden and the view takes the whole height, its height is kept for when it
comes back. It is window state, not a command, and not an undo step.

- **The splitter dragged down** past half the least height (100 px from the bottom): the detail
  area collapses to the 6 px splitter along the bottom
  of the window. While the same drag goes back up past that point, it opens again under the
  pointer. Once it is let go, the splitter stays at the bottom, and dragging it up opens the
  detail area again at the height the drag reaches (at least the least height).
- **The ×** at the right end of the piano roll's toolbar (its top row), named **Hide editor**,
  with its key in the tooltip.
- **View › Hide editor** (Ctrl+Shift+E, the keymap action `view.editor`), shown while a clip's
  editor is open; while it is hidden and a clip is selected the entry reads **Show editor** and
  opens it. Escape does not close the editor: in the piano roll it already clears the note
  selection (`pianoRoll.deselect`) and closes the quantise block, so the editor has a key of its
  own instead, one no other default uses.

After the editor is closed one of these ways, a **double-click on a clip** (in the Arrangement view
or a slot's clip in the Launcher view) opens it again at the height it had; one click only selects
the clip. A detail area hidden with Shift+Tab stays hidden when a clip is selected, as
before; Shift+Tab, View › Show detail area and the splitter open it either way. A click on an
empty spot of the Arrangement view clears the clip selection (› [Arrangement
editing](arrangement-editing.md) › Selecting clips); the detail area stays open and shows the
track's devices, or the hint.

### Pulled to the top

**Built ([#442](https://github.com/suhina-daw/suhina-daw/issues/442)):** while the piano roll shows a
clip under the Arrangement view, or an ARA plug-in's editor shows an audio clip in its place, its
splitter can be dragged all the way up. Past the view's least
height (160 px) the piano roll snaps to the top; dragged down again past that height, the view comes
back at the height the drag reaches. A double-click on the splitter closes the detail area, as a
double-click on a split view's divider does on macOS; a double-click on the closed splitter opens it
again at its default size.
What stays above it is a setting, Settings › Clip editor › Piano roll › **Pulled to the top**:

- **Edited track** (default): the Arrangement view keeps its ruler and the lane of the track whose
  clip is edited, lit (a lighter lane, an accent edge, its header shown as selected); no other
  track, no return tracks and no main track. The view's scroll position is kept for when it comes
  back. Its header keeps the track's number in the whole view. A click on an empty spot of its
  lane moves the play position and keeps the clip selected, so the editor stays up.
- **Whole window**: the piano roll fills the whole area under the control bar.

It stays pulled up while MIDI clips (or, with an ARA plug-in, audio clips) are edited, and while
the track's devices show in the editor's place: the detail area's switch on **Devices**, or a click
on the track's header, which picks the track and shows its devices with the track alone above them.
Selecting something else (another kind of clip, nothing), hiding the detail area (Shift+Tab) or
the Launcher view shows the view as before, scrolled so the track that was pulled up stays in
sight. **Escape twice** in a row (the second within half a second, no text field taking the keys)
pulls the editor, or the track's devices, to the top and lets it go again: the first Escape still
clears the piano roll's note selection. With the
device chain as a column beside the view (Settings › Devices › Device panels) there is nothing to
pull up.

## Grid and snapping

- **Built ([#442](https://github.com/suhina-daw/suhina-daw/issues/442), [#346](https://github.com/suhina-daw/suhina-daw/issues/346)):**
  the piano roll has its own grid value; it lives in the window, not the project, and is a
  snapping 1/16 until another is picked. The control bar's grid value (the launch quantisation,
  `launcher.setQuantization`) sets when launched clips start, and the piano roll does not use it. The grid value draws the
  vertical lines and is the step that notes snap to. The lines and snapping are the
  Arrangement view's ([arrangement editing](arrangement-editing.md) › The grid), from the same code
  ([#734](https://github.com/suhina-daw/suhina-daw/issues/734)): lines start again at every bar
  line, and when they would be closer than 6 points the grid coarsens (a straight value doubles
  up to the beat, a triplet goes to the beat, then the bar, then bars double), so lines always
  land on bar lines, in 5/4 or 3/8 and with triplets too. Snapping uses the same lines, so what
  snaps is what is drawn. A move by dragging goes by whole steps, so a note off the grid stays as
  far off it. A move by the arrow keys takes the first selected note to the next or the previous
  line. The other selected notes move by the same amount, so they keep their offsets from it. Alt
  and an arrow key go a fine step off the grid.
- **Built ([#346](https://github.com/suhina-daw/suhina-daw/issues/346)): the grid menu.** The
  button at the right end of the toolbar, after the word **Grid**, shows the value (`1/16`,
  `1/8T`, `2 bars`, `Adaptive`, `Adaptive T`, with ` off` after it while snapping is off; its
  accessible label is `Grid value` and that text). It opens one menu that holds everything about
  the grid, in this order, each entry with its key on the right (the key the keymap has bound to
  it now, also in the entry's accessible label, such as `Narrow grid (Ctrl+1)`) and the chosen
  ones ticked:
  1. **Snap to grid** (Ctrl+4): on or off. Off, the lines are still drawn and nothing snaps:
     drawing, moving, resizing and slicing place notes freely, as with Alt held, and a new note
     takes the length of the note last drawn or clicked, else a 1/16.
  2. **Adaptive grid**: **Adaptive widest**, **wide**, **medium**, **narrow**, **narrowest**. The
     lines follow the zoom: the step is the finest note value of 1/128, 1/64, 1/32, 1/16, 1/8, 1/4 and 1/2
     (the ones shorter than a bar), then 1 bar, 2 bars, 4 bars and on doubling, whose lines are at
     least 96, 48, 24, 12 or 6 points apart (widest to narrowest). Zooming in makes it finer,
     zooming out coarser; it is never finer than 1/128 (the fixed values stop at 1/32).
  3. **Fixed grid**: **8 bars**, **4 bars**, **2 bars**, **1 bar**, **1/2**, **1/4**, **1/8**,
     **1/16**, **1/32**. A note value is that part of a 4/4 bar (1/4 is a beat); a bar is the time
     signature's bar.
  4. **Narrow grid** (Ctrl+1) and **Widen grid** (Ctrl+2): one fixed value finer or coarser, or
     one adaptive width narrower or wider; the finest and the coarsest stay where they are.
  5. **Triplet grid** (Ctrl+3): on or off. On, every note value is two thirds as long (1/8T is a
     third of a beat), adaptive ones too; bar values stay as they are.

  The keys work after a click in the piano roll, like its other keys (› Shortcuts). The grid value
  and its steps are the `piano_roll_grid` module of the `ui` crate (`crates/ui/src/detail/piano_roll_grid.rs`);
  the lines and snapping are the shared `TimelineGrid` (`crates/ui/src/interaction/timeline_grid.rs`).
- **Built:** the grid and snapping are the piano roll's own and apart from the launch
  quantisation: the control bar's **Quantize** box sets neither its grid lines nor what its notes
  snap to, and the grid menu and keys (Snap, Narrow, Widen, Triplet) leave the Quantize box as it
  is ([clip launching](clip-launching.md) › Launch quantisation). There is no setting that links
  them (an older settings file's `piano_roll_grid` line is ignored).
- **Choice left open:** the issue proposed the adaptive grid as the default; the default stays a
  snapping fixed 1/16, as before the menu, until that is decided.
- **Built:** starts and ends of drawn, moved and resized notes snap to the grid. Holding **Alt**
  while drawing or dragging places them freely (no snapping). A move keeps a note's distance to the
  grid: the drag snaps the **offset** to whole grid steps, so a note that was off the grid stays
  just as far off (it keeps a played-in groove).
- **Built:** the same grid menu in the Arrangement view, for its own grid, in the empty-lane right-click menu and, with the toolbar on, in the toolbar.
- **Later ([#346](https://github.com/suhina-daw/suhina-daw/issues/346)):** "magnetic" snapping to other notes' starts and ends within a few pixels.

## Zoom and scroll

- **Built:** the mouse wheel scrolls up and down through keys; **Shift**+wheel scrolls in time;
  **Ctrl**+wheel zooms time around the pointer, the beat under it staying put even past the clip's end (#910); **Ctrl+Shift**+wheel or **Alt**+wheel (Option on
  macOS, as in the Arrangement view) zooms key height around the pointer. Dragging with the middle mouse button pans both ways. A newly shown clip opens scrolled
  so its notes are in view (the middle of its lowest and highest note; C3 for an empty clip) and
  zoomed so the whole clip fits the width.
- **Built:** the notes stay in view at any height. Until the key rows are scrolled by hand (the
  wheel, a middle-button pan, zooming the key height), every change in the editor's height (the
  splitter, the window, pulling it to the top, closing and opening it) centres the key rows on the
  notes again, so at the least height the five rows show the middle of the clip's notes, not the
  rows around C3 it opened at. Once the key rows have been scrolled by hand they stay where they
  were put until another clip is shown.
- **Built:** while the **right** mouse button is held down over the grid, each wheel step chooses
  the next tool, or with the wheel turned the other way the previous one, in the order Select →
  Draw → Paint → Erase → Slice → Mute, stopping at the first and the last tool (no wrapping round)
  (› Drawing notes for the tools). The wheel never scrolls or zooms while the right button is
  held, nor afterwards with what is left of the wheel's smoothed movement: scrolling comes back
  once the button is up and the wheel has stopped.
  The toolbar's highlight moves to the new tool at once and the pointer takes the new tool's
  cursor. Letting the right button go opens no menu, adds no note and changes no selection.
- **Built:** key rows are 6 to 160 px tall (default 12 px); time is 4 to 1600 px per beat. The velocity
  lane stays through a zoom: it gives way only to rows of the default height or lower.
- **Built ([#353](https://github.com/suhina-daw/suhina-daw/issues/353)):** dragging up and down
  on the ruler (away from its handles and markers) zooms time around the pointer, down zooming in
  and up zooming out, and dragging sideways scrolls time with the pointer; the beat under the
  pointer stays under it. **Z** zooms and scrolls time so the selected notes fill the grid's width
  (the whole clip when no note is selected), **Shift+Z** so the whole clip does (from beat 0 to
  the end of the part it plays), both within the zoom range and leaving the key rows as they are.
  Both keys work after a click in the piano roll (`pianoRoll.zoomSelection`, `pianoRoll.zoomClip`)
  and change the view only, not the project.
- **Built ([#347](https://github.com/suhina-daw/suhina-daw/issues/347)):** the toolbar's Rows
  group (› Layout, › Scale and key) shows fewer key rows. **Fold**, lit while on, shows only the
  keys that have notes in the clip (every key while it has none), whether or not the clip has a
  scale. **Scale**, lit while on, shows only the keys of the clip's scale and any key that has a
  note, so no note is ever hidden; a clip with no scale gets one as it is turned on (the scale
  the clip had, or Settings' Default scale). The clip's scale alone folds nothing: picked or
  switched on in the clip panel, it is highlighted on the whole keyboard (› Scale and key), so
  the scale can be seen without leaving the other keys. The two are one choice: one on turns the
  other off, and a click on the lit one shows every row again, the clip keeping its scale. The rows sit one under the other with no gap for the keys left out, and
  every row of the key column is named while folded, since the keys beside each other are no
  longer neighbours. Everything that turns a height into a key goes through the rows shown: a
  click or double-click lands on the row's key, painting and the key column play and select that
  key, and a note dragged up or down steps through the shown rows (the grabbed note lands on the
  key of the row under the pointer, and each other selected note steps through the rows from its
  own key; a note on a hidden key steps first to the nearest shown key in the move's direction,
  or stays put if there is none there). Unfolded, the arrow keys move notes by a semitone or an
  octave; folded, each note steps to the next row shown (› Moving). Ghost notes on a key that is not
  shown are not drawn. Picking a fold (**Fold** or **Scale**), or another scale while the rows
  fold to it, centres the notes again in the rows that show then, so they stay in view wherever
  the rows were scrolled. It is window state, kept until
  Suhina closes and the same for every clip: not a command, not saved, not an undo step.
- **Built:** notes moved or sized with the keys stay in view: the view scrolls the least that
  brings them back in, with a little room, when a key takes them past an edge. A drag that moves,
  sizes, draws or selects notes scrolls the view when the pointer reaches the grid's edge (faster
  the further past it), and the notes go on following the pointer.
- **Built:** a drag in the scale strip left of the keys changes the row height sideways (to the right,
  taller) and scrolls the rows up and down, the row where it began staying under the pointer: the
  ruler's drag the other way round (› Key column and scale strip). During both drags the pointer is
  hidden, as on a value control, and comes back where it was pressed; the strip names no row.

## Drawing notes

- **Built:** a **double-click** on an empty spot of the grid adds a note there: its start snapped
  down to the grid line before the pointer (Alt: where the pointer is), its key the row under the
  pointer, its length one grid step (a quarter beat with `none`), velocity 100. The note is there
  as the second press goes down, and dragging sideways before letting go sets its length, as the
  Draw tool's drag does. A drag's note is never shorter than one grid step: dragged back to or
  before its start, it is one step long, not the last note's length, which a click draws. The new note is
  selected. A double-click on a note deletes it. Both are workflow settings, and what a
  double-click does with every tool and in every part of the editor is › Double-click.
- **Built:** the toolbar's tools ([#442](https://github.com/suhina-daw/suhina-daw/issues/442),
  Slice [#443](https://github.com/suhina-daw/suhina-daw/issues/443)) decide
  what a press in the grid does (the velocity lane works the same with every tool):
  - **Select** (default): as above and in the sections below.
  - **Draw**: a click on an empty spot adds a note there; pressing and dragging sideways sets its
    length, its end on the grid (Alt: free), at least one grid step. A click on a note selects it,
    and dragging a note moves or resizes it as with Select. A double-click does nothing more.
  - **Draw and Paint with Ctrl** (Cmd on macOS) held select instead of drawing, so notes are picked
    without changing tools: a drag from an empty spot draws a selecting rectangle (with Shift too it
    adds to the selection), a click on a note adds it to the selection or takes it out, and a click
    on an empty spot adds nothing. The pointer is the ordinary one while Ctrl is held over the empty
    grid. With the Draw-first preset the right button already deletes in Draw and Paint, a drag
    deleting every note it passes over (› Workflow modes).
  - **Draw with Shift held** draws notes **back to back**: the drag stays in the row it started in,
    and the notes it draws follow one another from the press position, each as long as the note
    last drawn or clicked (one grid step until then), the first starting where the press was
    (snapped; Alt: where the pointer is). The drag's end decides when to stop: notes are laid down
    while their end is before it, the last one as long as the others. **Draw with Shift and Paint
    differ in two ways:** Shift+Draw uses the last note's length while Paint uses the length of
    the note the stroke started with, and Shift+Draw keeps the row the drag started in while Paint
    follows the pointer into other rows. Both are one `note.add`, one undo step, and both select
    the notes they added.
  - **Paint**: pressing and dragging paints notes one note length apart, each in the row under the
    pointer at that moment, from where the press was in both directions; a slot already painted
    in the stroke, or holding a note of the same key at the same start, is skipped. The stroke is
    one `note.add`, one undo step, and the painted notes are selected. A click adds one note.
  - **Erase**: a click on a note deletes it; dragging deletes every note the pointer passes over
    (they fade while the drag lasts, selected ones too, and stay faded until they are gone, never
    whole again for a moment), one `note.delete`, one undo step. A paint, Shift+Draw or mute stroke likewise shows
    its notes as it leaves them until its command has run.
  - **Slice**: pressing and dragging draws a cut line from the press to the pointer, standing
    straight up or down on the beat the pointer is at; with **Shift** held it runs slanted, from
    the press to the pointer. When it is let go, every note whose row the line reaches is split
    where the line is at the row's middle (at the line's nearer end when it stops short of the
    middle), each cut on the grid (Alt: where the line is), so a slanted line cuts the notes of a
    chord at different beats. A row the line does not reach, or the fold hides, is left alone, and
    so is a note the cut meets at its start or end; a drag that reaches no note does nothing. The
    whole stroke is one `note.split` (`at`, or `times`, a beat per note, for a slanted line), one
    undo step, and the notes the cut made are selected. A click (no drag) does nothing.
  - **Slice with the right button**: the same line, in the recording red, and when it is let go
    each note it cuts also loses its shorter piece (the later one when they are as long), the
    pieces fading while the drag lasts: one `note.split` with `keepLonger`, one undo step, and
    nothing selected. Shift slants it as on the left button. A right-button hold that chose tools
    with the wheel cuts nothing. In the other tools, the Mouse-first **Shift+right drag** switch
    (› Keymap presets) slices with the left button's rules, Shift starting it rather than slanting
    it.
  - **Mute** (built,
    [#460](https://github.com/suhina-daw/suhina-daw/issues/460)): a click on a note mutes it, or
    unmutes it when it is already muted; pressing and dragging sets every note the pointer passes
    over to the state the first note the stroke touched takes, so a stroke that starts on a muted
    note unmutes the run. The stroke is one `note.setMuted`, one undo step (› Muting). A click or
    drag on an empty spot does nothing. The tool works on the note under the
    pointer whatever the selection is, and never changes the selection, so a run can be muted
    without losing what was selected.
  - **B** (`pianoRoll.draw`, after a click in the piano roll) switches between Select and Draw. The
    number keys **1** to **6** (`pianoRoll.tool1` … `pianoRoll.tool6`) choose Select, Draw, Paint,
    Erase, Slice and Mute, read only while the piano roll has the keyboard, so the number keys keep
    their meaning elsewhere in the window.
  - A new note takes the length and velocity of the note last drawn or clicked (one grid step and
    100 until then), so repeated drawing keeps one feel. The pointer shows the tool (› Layout):
    the pencil, brush, eraser, blade or mute icon in place of the pointer, an arrow for
    Select.
- **Later ([#351](https://github.com/suhina-daw/suhina-daw/issues/351)):** dragging up or down while
  drawing sets the length.

## Double-click

**Built ([#490](https://github.com/suhina-daw/suhina-daw/issues/490)).** A double-click is two
presses of the left button in the piano roll, the second within 0.3 s of the first and within 6
points of it. The piano roll counts them itself, from its own clicks: a click anywhere else just
before (selecting the clip, a button) never turns the pair into something else, and a third quick
click starts a new pair rather than being read as a triple click. The first click of the pair
always does what a single click does; the table says what the second one adds.

| Where | Tool | The second click |
|---|---|---|
| Empty spot of the grid | **Select** | adds a note there (› Drawing notes) when **Double-click on empty grid** is **Adds a note** (every preset): the note is there as the second press goes down, and a drag before letting go sets its length (its end on the grid, Alt: free); letting go adds it, one note, one undo step. With **Does nothing** it clears the selection, as a click does. When **Click on empty grid** is **Draws a note** (Mouse-first) the first click has already added the note, so the second one only selects it and never deletes it |
| Empty spot of the grid | **Draw**, **Paint** | selects the note the first click added: one note, one undo step |
| Empty spot of the grid | **Erase**, **Slice**, **Mute** | nothing |
| A note, or its right edge | **Select** | deletes the note when **Double-click on a note** is **Deletes it** (every preset), else selects it alone, as a click does. A note the first click of the pair added is never deleted |
| A note, or its right edge | **Draw**, **Paint**, **Slice** | selects it, as a click does |
| A note, or its right edge | **Erase** | nothing: the first click deleted the note, and the second does not delete the note under it, so a double-click deletes one note |
| A note, or its right edge | **Mute** | nothing: the first click muted (or unmuted) the note, and the second does not flip it back, so a double-click mutes a note in one undo step |
| Velocity lane | any | selects the stem's note, as a click does; nothing else |
| Key column | any | plays the key and selects its notes again, as a click does; nothing is added |

A double-click is otherwise never a drag: a pair whose second press moves further than egui's click
distance is a drag and does what the tool's drag does, apart from the Select tool's second press on
an empty spot above, whose drag sets the new note's length. The pair is timed from the first
click's release to the second press. Every edit a double-click makes is one command and
one undo step, so Ctrl+Z (Cmd+Z on macOS) takes back exactly what it did.

## Playing the keys

- **Built ([#443](https://github.com/suhina-daw/suhina-daw/issues/443),
  [#1117](https://github.com/suhina-daw/suhina-daw/issues/1117)):** pressing a key in the key
  column plays that note through the track's instrument for as long as the button is held: the note
  goes on at the press and off at the release. Dragging up and down plays the key under the pointer,
  one at a time: the key the pointer was on goes off and the new one goes on. The key that is held
  is drawn in the accent color. Nothing is added to the project or to the undo history; a press
  that plays no note (no audio engine attached) changes nothing else either.
- The sound is a **transport**-kind command, `preview.noteOn` and `preview.noteOff` (› Commands):
  it goes to the engine the window is attached to (ADR 0011), the same path the browser's preview
  takes, and it never changes the project. The UI plays nothing when there is no engine.
- A press or a drag in the key column also selects: the notes of every key from the press to the
  pointer, the range growing and shrinking with the drag and skipping no key, however fast it is
  (in a folded view, the keys it shows). **Shift** adds another range to the selection, so two ranges
  with a gap between them can be selected; **Ctrl** selects without sounding anything. These change
  only the window's selection (› Selecting). The range shows on the keys and across the note rows,
  with a dashed edge, while the drag lasts; once let go the notes alone show what is selected, ready
  for another range or Shift+click.
- **Audition (built, [#351](https://github.com/suhina-daw/suhina-daw/issues/351),
  [#939](https://github.com/suhina-daw/suhina-daw/issues/939),
  [#1116](https://github.com/suhina-daw/suhina-daw/issues/1116)):** with the **Audition** headphones (above the keys) on,
  a note sounds through the track's instrument at the press that takes it or is about to
  draw it, not when the button is let go, and for as long as the button is held. A drag sounds the
  notes at each new pitch they reach, and moving them in time only sounds nothing new. A note added
  to the selection (a click, Shift+click) sounds at once, so notes sound in the order they were
  picked. A selecting rectangle sounds a note as it reaches it, an eighth long at the project's
  tempo, joining the notes already sounding (`preview.noteOn` with `length` and `add`) and cutting
  none of them short; moving the rectangle off a note or letting go of it stops nothing, and a
  note reached again sounds again. So a chord swept over sounds as one short chord. A drag on the keys sounds
  each key as it reaches it. A key sounds once, however many of its notes were reached together. Notes
  moved by the arrow keys and those a stroke drew sound where they are. Each sounding is one
  `preview.noteOn` with its keys (at most 16, each once) at the velocity a new note takes, and a
  `preview.noteOff` 0.3 s after the last reason to sound. The window counts the time; nothing on the
  audio thread waits. A new audition lets the last one go first; a key pressed in the key column
  replaces it; hiding the editor or showing no clip lets it go at once. Off (the default), editing
  makes no sound. Like the key column it changes neither the project nor the undo history.

## Key column and scale strip

- **Built ([#1118](https://github.com/suhina-daw/suhina-daw/issues/1118),
  [#1119](https://github.com/suhina-daw/suhina-daw/issues/1119),
  [#1120](https://github.com/suhina-daw/suhina-daw/issues/1120)):** from the left: the scale strip, the
  key column and the note grid.
- The **key column** looks like a keyboard. Black keys are two thirds as wide as the column and lie
  on the white keys; a white key runs unbroken past the tip of a black neighbour, up to the middle of
  its row, and white keys meet in a line only between E and F and between B and C. A C stands out
  over its whole shape. A row belongs to its own key along its whole width, so the tip of a black
  key's row plays and selects that black key. A folded view draws plain rows, since the rows beside
  each other are not neighbouring keys.
- **Key names:** only C (the default), the white keys or all keys. A folded view names every row;
  rows lower than 8 points name none. On a drum kit track the rows are its populated pads, drawn
  as plain named rows (the sample's file name without its extension, another instrument's name,
  or the layer count) tied to each pad's trigger key, and untouched pads with an empty Sampler are
  hidden (`docs/spec/drum-kit.md` › Piano roll). The row under the pointer shows that name in the
  scale strip, and the key column labels it for screen readers. The key column and scale strip
  clip long names, so hovering a drum row shows the full name in a tooltip.
- **Key style:** Bone (light, the default), Stone (mid) and Night (dark). A theme's sheet sets
  anything about the keys over the chosen style (`docs/spec/theme-skins.md`); when it sets their
  colors, the menu shows **Theme** in place of a choice.
- The **scale strip** always names the octaves. The name of the row under the pointer, in the grid
  or on the keys, shows at that row, the row itself a little lighter in the grid. Over the strip the
  pointer is a magnifier and no row is named, and a drag changes the row height (› Zoom and scroll).
  The ruler shows the same magnifier where a drag on it zooms.
- The **settings menu** in the corner over the keys (three dots, "Piano roll settings") holds
  the piano roll's own settings: **Key style** and **Key names**, each a submenu with its value
  dim at the right ("Key style (Bone)"); it keeps them in the settings, where the same choices
  are on the Clip editor page. **Allow stacked notes** is in the toolbar's workflow menu, under
  the workflow settings, as it decides what an edit does to the notes under it. The corner's
  right end holds the **Audition** headphones (› Layout).

## Selecting

- **Built:** a click on a note selects it alone; **Shift**+click (or Ctrl+click) adds it to the
  selection or takes it out. A click on an empty spot of the grid clears the selection and leaves an
  **insert mark** there, on the grid line before the pointer (Alt: where it is): a line down the rows
  with a flag on the ruler, where a paste goes. Dragging from an empty spot draws a rectangle; when
  it is let go, the notes it touches are selected (with Shift, added to the selection).
- **Built:** a rectangle let go selects **in time** too: the stretch from the grid line before its
  left edge to the one after its right edge, the empty parts included, and all of every note it
  touches, however little of the note it reached, so a copy of its notes goes after all of it. One that added to a selection (Shift) selects no stretch, unless nothing is
  selected. A rectangle that reached no note shows the stretch on every row, as a tint with an edge at
  each end, and the edit keys and the toolbar's buttons act on the notes that start in it. A press
  anywhere that selects something else, Escape or another clip ends it.
- **Shift or Ctrl and a rectangle** keep what is selected: the notes stay selected, the new ones join them, and the stretch selected in time runs over both.
- **Built:** a bar along the ruler's lower edge shows what is selected in time: what a rectangle covers
  while it is drawn, the stretch, or from the selected notes' earliest start to their latest end.
  The stretch follows the notes selected with it: moved, it moves along; made longer or shorter
  (Shift and the arrows, a drag of an edge, quantise, ×2), an end that was on the notes' start or
  end stays on it, and the stretch grows to keep them all in, so the bar goes on showing them. A
  stretch with no notes selected stays where it is when the notes that start in it change length.
  It always holds the notes selected with it: one that misses them all takes their extent.
- **Built:** a click on an empty spot of the note grid (the Select tool) also moves the play start
  marker there for an arrangement clip, as a click on an empty spot of a lane does: stopped, the
  playhead goes there; while playing, the next start begins there (`transport.setStart`).
- **Built:** a stretch selected in time is lit on the clip in the Arrangement too, under its name bar,
  where those beats of the content play from the clip's start (the content's beats less the clip's
  offset), cut to the clip's length, while the piano roll shows that clip. A rectangle being drawn
  is lit as it covers now, so the clip shows the stretch as it grows.
- **Built:** the selection lives in the window only; it is not part of the project and is not an
  undo step. It is cleared when another clip is shown.
- **Built ([#344](https://github.com/suhina-daw/suhina-daw/issues/344)):** while the piano roll has
  the keyboard (after a click in it), **Ctrl+A** selects every note of the clip and **Escape** clears
  the selection. Elsewhere Escape keeps its other uses.

### Selecting from the keyboard

**Built ([#1281](https://github.com/suhina-daw/suhina-daw/issues/1281)):** with **Ctrl** held, the
arrow keys change which notes are selected instead of moving them; the notes stay where they are.
They work while the piano roll has the keyboard, and follow a held key's repeat as the other arrow
keys do.

- **Ctrl+Right, Ctrl+Left** (`pianoRoll.selectNextOnKey`, `.selectPreviousOnKey`): each key with a
  selected note on it goes on to its next (previous) note, every selected note of that key by one. A
  key with no further note keeps what it has selected, so a selected chord walks along its keys and
  the lines that end stay put.
- **Ctrl+Up, Ctrl+Down** (`pianoRoll.selectNextNote`, `.selectPreviousNote`): the selection becomes
  one note and steps through every note of the clip one at a time, in time order, and among notes
  that start together from the lowest key up (Up) or from the highest down (Down). From more than
  one selected note, Up takes the first of them in that order (a chord's lowest note) and Down the
  last (its highest). At the clip's last (first) note the note stays selected.
- **Ctrl+Shift+Right, Ctrl+Shift+Left** (`pianoRoll.growSelectionOnKey`, `.shrinkSelectionOnKey`):
  as Shift and an arrow do to text, each key's selection has an **anchor** (where it started: its
  first selected note, for a selection made any other way) and a moving end, which the key steps
  one note later (Right) or earlier (Left) along the key: away from the anchor the selection takes
  in the next note, towards it it lets the end note go. So from a key's last note Ctrl+Shift+Left
  selects back along the key, and a selection grown to the right shrinks back with it first. At the
  key's first or last note the end stays.
- **Ctrl+Shift+Up, Ctrl+Shift+Down** (`pianoRoll.growSelection`, `.shrinkSelection`): the same in
  the Ctrl+Up order, with one anchor for the selection.
- The anchor holds while the selection is the one the last of these keys left; a selection changed
  any other way (a click, a rectangle, Ctrl+Right) is anchored afresh.
- **Nothing selected:** Ctrl+Right or Ctrl+Up (with Shift too) selects the clip's first note in the
  Ctrl+Up order, Ctrl+Left or Ctrl+Down its last.
- **What follows the selection:** the view scrolls to keep the selected notes on screen; the time
  selection over the ruler becomes the selected notes' span, from the earliest start to the latest
  end, as after a rectangle; with the audition on, the newly selected notes sound, as a click on
  them does.
- **Folded rows and the loop:** only notes the rows show are stepped to; notes outside the clip's
  loop are stepped to like the others.

- **Later:** a click on the ruler selects a time range; a lasso.
  A press or a drag on the key column, which selects the notes of a key or a range of keys, is
  built (› Playing the keys).

## Moving

- **Built:** **Alt+Left** and **Alt+Right** move the selection a 1/128 note, off the grid, finer than
  any grid value.
- **Built:** dragging a selected note moves the whole selection: sideways in time, snapped by whole
  grid steps (Alt: freely), up and down by semitones. Dragging a note that was not selected when
  the press went down moves that note alone and selects it alone, the rest let go, with Shift or
  Ctrl held too: a drag takes either the selection it starts in or the one note it starts on, never
  both. The notes are shown where they go while dragging, over the notes they pass; the move is
  one command, one undo step, when the mouse is let go. **Ctrl** (Cmd on macOS) pressed or let go
  during the drag switches between moving and copying (the notes stay where they were while it is
  held, and the pointer shows the copy cursor): what it is when the button is let go decides. A move that would put a note before the
  content's start or outside keys 0 to 127 stops at that limit, for the whole selection, so the
  selection keeps its shape.
- **Folded rows and hidden notes:** a drag through the shown rows steps each note by the same
  number of shown rows from its own row, so none lands on a hidden key. A note already on a hidden
  key (a cleared drum-kit pad's) steps first to the nearest shown key in the move's direction,
  then through the rows from there; with no shown key in that direction it stays on its key.
  Up and Down leave a hidden note with no target out of the move, and leave it out of both
  `note.move`'s `notes` and `keys` so they stay paired, while the shown notes still move; a shown
  note at the top or bottom shown row still stops the whole key move, as an unfolded key move at
  0 or 127 does.
- **Built ([#344](https://github.com/suhina-daw/suhina-daw/issues/344)):** while the piano roll has
  the keyboard, **Left** and **Right** move the selection one grid step earlier or later (the grid
  as drawn; a beat with `none`), **Up** and **Down** a semitone, **Shift+Up** and **Shift+Down** an
  octave. Each press is one `note.move`, one undo step. A step in time that would cross the
  content's start stops at it; a pitch move that does not fit for every selected note does nothing,
  so no note changes its name.
- **Built ([#351](https://github.com/suhina-daw/suhina-daw/issues/351)):** with **Ctrl** (Cmd on
  macOS) held when the button goes down on a note, the drag copies the selection instead of moving
  it (a note not yet selected is copied alone, the selection let go, as a move takes it alone): the
  pointer shows a copy cursor, the notes are shown where the copies go, snapped as a move is, and
  letting go leaves the notes where they were and adds the copies there with one `note.duplicate`
  (`beats` and `semitones`), one undo step. The copies keep everything of their notes (length,
  velocity, mute) and end up selected. Dropped where they started, nothing is copied. Ctrl pressed
  or let go during the drag switches between copying and moving, as a move does (above).
- **Built:** **Alt** pressed once a move has started frees it from the grid for as long as it is
  held (it is read every frame). Alt held when the button goes down on a note changes its velocity
  instead (› Velocity); Alt pressed after that, even before the pointer has moved far enough to
  start the drag, frees the move (#1048). Ctrl and Shift too count as they were at the press.
- **Later:** whether moving notes past the clip's end extends the clip is **(to decide)**.

## Resizing

- **Built:** the pointer over the last few pixels of a note shows a resize cursor; dragging there
  changes the length of every selected note by the same amount, the dragged note's end snapping to
  the grid (Alt: freely). Dragged onto or before its own start, the dragged note's end goes to the
  first grid line after its start; no selected note gets shorter than a hundredth of a beat.
- **Built ([#344](https://github.com/suhina-daw/suhina-daw/issues/344),
  [#1115](https://github.com/suhina-daw/suhina-daw/issues/1115)):** **Shift+Right** takes each selected
  note's end to the next grid line, over the next note of its key too while **Allow stacked notes**
  is on; with it off (the default) the end stops at the start of the next selected note of its key,
  so the selected notes never run over each other (a note already touching the next selected one
  stays as it is). A note that is not selected does not stop it: the end goes on to the grid line
  over it, and the note under it makes room once the selection is let go (**Covered notes**), as
  after a drag.
  **Shift+Left** takes each end to the previous grid line, and no note gets shorter than one
  step. One `note.resize` with `lengths`, one undo step; with snapping off, a whole step either way.
  With **Alt** held too, the end goes a 1/128 note either way, off the grid, under the same limits.
- **Built ([#1113](https://github.com/suhina-daw/suhina-daw/issues/1113)):** with **Allow stacked
  notes** off (the default), a note drawn, moved, copied, resized, pasted, duplicated, quantised,
  transposed, made legato, fitted to the scale, inverted, reversed or stretched (×2, ÷2) replaces
  the notes of its key under it. Notes that stay selected after the edit (a move, a paste, a nudge
  with the arrow keys, a tool on the selection) do so once they are let go (another
  selection, none, another clip, the piano roll closed), with one `note.makeRoom` and only where
  they still overlap, so a move through other notes erases nothing on the way; until then, and
  while a drag lasts, the notes under them show only what will be left of them, and moved off
  them again they show whole. A note drawn, a paint stroke, a duplicate (the duplicate key, or a
  Ctrl+drag copy, which go onto whatever is after or under them) and a tool with nothing selected
  replace at once. Selected notes are drawn over the others. Replacing: a note it covers whole is removed, one that starts
  before it ends where it starts, and one whose start it covers and that runs on past it is removed
  too (**Covered notes** › **Delete them**, the default) or starts where it ends (**Keep the
  rest**, which keeps the tails of notes lengthened over, for new rhythms). Covered notes is in
  Settings › Clip editor › Advanced and in the toolbar's workflow menu under Allow stacked notes;
  the commands take it as `covered` (`"delete"` or `"cut"`, the default for the CLI and MCP). A paint stroke
  paints only the gaps: it adds nothing that would start inside a note. Turning **Allow stacked
  notes** on while edited notes wait to be let go drops their waiting room-making: nothing is
  replaced when they are let go. On, notes of a key may overlap. The commands take this as `replace`, so the CLI and MCP choose too; left out,
  notes may overlap.
- **Built ([#351](https://github.com/suhina-daw/suhina-daw/issues/351)):** the pointer over the
  first few pixels of a note shows a resize cursor too; dragging there moves the start of every
  selected note by the same amount and keeps each end. The dragged note's start snaps to the grid
  as a move does (magnetically: one off the grid moves freely to the first line, then to a line or
  its own offset; Alt: freely); dragged onto or past its end it goes to the last grid line before the end. No
  start goes before beat 0 and no note gets shorter than a hundredth of a beat, for the whole
  selection. Letting go is one `note.resize` with `startBy`, one undo step. Each edge zone is
  5 px, at most a third of the note's width, so a small note keeps a middle that moves it.
- **Later:** a modifier while resizing stretches the selection in time around its start (scale the
  positions as well as the lengths).

## Deleting

- **Built:** **Delete** or **Backspace** while the piano roll has the keyboard (after a click in
  it) deletes the selected notes, one undo step. Without a note selected, those keys keep doing
  what they do elsewhere (delete the selected clip). A double-click on a note deletes it.
- **Later ([#351](https://github.com/suhina-daw/suhina-daw/issues/351)):** a drag with the right
  button deletes notes. A **right-click** on a note deletes it in the Draw and Paint tools when
  the **Draw-first** keymap preset is chosen (› Keymap presets), and in every tool when the
  **Mouse-first** preset's **Right click deletes a note** switch is on; otherwise it opens the
  right-click menu (› Right-click menu).

## Right-click menu

**Built ([#1283](https://github.com/suhina-daw/suhina-daw/issues/1283)):** the piano roll's own menu,
at the pointer, with what the toolbar, the clip panel and the keys can do.

- **When it opens:** a right click in the grid (pressed and let go without a drag, and without the
  wheel turned while the button is held) opens it wherever the workflow setting *Right click on a
  note* does nothing: the Select-first and Draw-first defaults outside Draw and Paint. Where the
  right button deletes (Draw and Paint with Draw-first, or Mouse-first), a right click on a note
  goes on deleting it and only the empty grid opens the menu. Right button with the wheel, Shift and
  the right button (split) and Alt and the right button (play), where their switches are on, keep
  their gestures and open no menu.
- **A ghost note:** two right clicks within the double-click time on a faint note of another clip go
  into that clip and show no menu, so on a ghost note the menu waits for the double-click time
  before it opens; anywhere else it opens at once.
- **On a note:** a right click on a note that is not selected selects it alone first, so the menu
  acts on what was clicked; on a selected note the selection stays.
- **Items**, each with its key where it has one, greyed out when there is nothing to act on, and
  each one undo step (or a change to the view):
  - Cut, Copy, Paste, Duplicate, Delete (the edit keys);
  - **Invert selection**, the one item that is new: the notes that were not selected become the
    selection, and no others;
  - Quantize (Ctrl+U) and Quantize settings… (the Transform tab's Quantise); Mute or Unmute the
    selection (`note.setMuted`; Unmute when every note it acts on is muted); Split here
    (`note.split` of the notes it acts on at the clicked point, on the grid); Chop on grid (as Ctrl+E
    chops, › Joining, fitting, cropping and splitting); Reverse (`note.reverse`
    of the notes it acts on, the Notes tab's Reverse: turned round in time inside their own span);
  - Loop selection (`clip.setLoop` over the time selection, or the selected notes' span); Set start
    here and Set loop start here, at the clicked point on the grid, as a drag of that marker on the
    ruler to there would leave it (`clip.setStart`, `clip.setLoop`);
  - Join notes, Fit to time selection, Crop clip to time selection, Split clip (at the time
    selection, or here at the clicked point without one; Ctrl+E splits notes, not the clip) and
    Set the clip's first beat here
    (› Joining, fitting, cropping and splitting);
  - the toolbar's grid menu right in the menu, with no submenu (Snap, Adaptive, Fixed, Narrow,
    Widen, Triplet).
- No zoom, fold or scale items, no Select all and no end markers: Z and Shift+Z (› Zoom and
  scroll), the toolbar's Fold, Scale and Highlight, Ctrl+A and a drag of an end on the ruler are
  quicker than the menu, which the grid's entries already make long.
- Its rows are lower than the window's others (16 pixels, with no gap between them), so the menu
  stays short.
- Escape, a click outside it or a pick closes it; another clip shown closes it too. While it is
  open it holds the keys: Escape closes the menu alone (the selection stays), and no other shortcut
  acts behind it.

## Joining, fitting, cropping and splitting

**Built ([#1284](https://github.com/suhina-daw/suhina-daw/issues/1284)):** edits a MIDI clip needs that
used to be done note by note, each a command, one undo step, with a key and an item in the
right-click menu. They work on a clip in the Arrangement and in a launcher slot (Split clip on an
arrangement clip only, as a slot has no lane to put the parts on); notes of other clips and ghost
notes are untouched, and a clip that holds audio refuses them.

- **Join notes** (`note.join`, **Ctrl+J**): the selected notes on one key become one note, from the
  first's start to the last's end: the first reaches over any gap to the next, as legato does, and
  joins it. It keeps the first's velocity and release velocity; notes on different keys join per
  key, and a key with one selected note keeps it. A note on the key that the joined note covers,
  selected or not, goes, and one that runs on past its end starts where it ends, so no note sounds
  twice under it. Without two selected notes on one key it does nothing.
- **Fit to time selection** (`note.fitToTime`, **Ctrl+Alt+J**): the selected notes (or those that
  start in the time selection) are stretched or squeezed, starts and lengths alike, so they fill the
  time selection exactly: the first start at its start, the last end at its end. Nothing without a
  time selection.
- **Crop clip to time selection** (`clip.crop`, **Ctrl+Shift+J**): the clip keeps only the time
  selection: its start marker and length become the selection's, its loop is clipped to it (off
  where they do not meet), notes outside it are deleted and notes across an edge are cut at it
  (a piece shorter than a hundredth of a beat goes), in every lane of a pattern. A selection that
  runs past what the clip plays (before its start marker, after its end or its loop's end) is cut
  to what it plays, so nothing unheard comes to play. An arrangement clip moves with its start
  marker, so what is left plays where it played (a marker past the loop's end counts from where
  the loop turns it); one whose loop meets the selection keeps its end and goes on looping over
  what is left, one whose loop it misses plays once and is as long as the selection. A time
  selection outside the part of the clip that plays is refused.
- **Split notes** (`note.split` with `ats`, **Ctrl+E**, the split key, which the piano roll takes
  while it has the keyboard), one undo step: the notes across the time selection's two edges
  (the selected ones, or with none selected every note across them) are cut at them; with no time
  selection and nothing selected, every note across the insert mark (left by a click on an empty
  spot) is cut there. Where no note runs across an edge or the mark (a rectangle's time selection
  is the selected notes' own span), it chops the notes the edit keys act on, as Chop on grid does,
  and a note no longer than a grid step stays whole. It never splits at the playhead and never
  splits the clip.
- **Chop on grid** (`note.split` with `ats`, the menu; Ctrl+E chops the same way where it has
  nothing to split): the notes the edit keys act
  on are cut at every grid line inside them, into grid-long pieces, one undo step; with no grid
  line inside a note it does nothing.
- **Split clip** (`clip.split` with `ats`, the menu): the clip is cut at the time selection's
  edges (where the clip first plays them), into clips of their own on the same lane, as the
  Arrangement's split does, in one undo step; without a time selection, **Split clip here** cuts
  at the clicked point.
- **Set the clip's first beat here** (`clip.setOrigin`, the menu): the clicked point on the grid
  becomes beat 1.1.1 of the clip's content: every note, the start marker and the loop move back by
  it together, so the clip keeps its sound and its place in the song while its own ruler starts
  there. The content has no beats before its first, so it is greyed out (and the command refused)
  where a note, the start marker or the loop's start lies before the point.
  - **Swing:** swing delays the second sixteenth of each eighth of the content
    ([swing](swing.md)), so on a clip that plays with swing (its own or the project's) the item is
    greyed out, and the command refused, off an eighth: a shift by anything else would change which
    notes are delayed and so the groove. On an eighth every note keeps its place within its eighth
    and its swing.
  - **Velocity ranges:** a note's rolled velocity depends on its content beat
    ([ADR 0037](../decisions/0037-rolled-note-values.md)), so after the move each note with a range
    rolls a new, equally repeatable series of velocities within the same range. The clip keeps no
    record of the move.

## Muting

- **Built ([#460](https://github.com/suhina-daw/suhina-daw/issues/460)):** a muted note stays in
  the clip and does not play: the engine emits no voice for it, exactly as if the note were not
  there, through the arrangement, the launcher and an offline render. It keeps its time, length,
  key and velocity.
- The **mute key 0** (`selection.mute`), while the piano roll has the keyboard, mutes the selected
  notes, or unmutes them when every one of them is muted: one `note.setMuted`, one undo step. The
  right-click menu's Mute item shows the key.
- The **Mute** tool (key **6**) mutes and unmutes the note under the pointer (› Drawing notes); a
  click toggles one note, and a drag sets every note it passes over to the state the first note the
  stroke touched takes, so a run is muted in one go without each note flipping on its own. The drag
  is one stroke, so it is one `note.setMuted`, one undo step: Ctrl+Z (Cmd+Z on macOS) puts the whole
  stroke back at once.
- A muted note is drawn as the note it is, with a faded body, a dashed edge and no velocity stem
  in the lane standing out (its stem is drawn faint), so it is clearly still there and clearly not
  playing. The note's name and its position on the grid are unchanged. It has no MPE layer: its
  expression is kept in the project but not drawn (no band, curve, point or LFO bar) or edited,
  and the MPE tools leave it out.
- Mute is part of the project ([ADR 0001](../decisions/0001-daw-neutral-model.md) › Amendment:
  muted notes): saving writes `"muted": true` on those notes only, so a project without muted
  notes is written as before, and reading a file from before this reads its notes as unmuted. A
  muted note stays muted after the project is saved and opened again, and a Live Set's note marked
  `IsEnabled="false"` is read as a muted note instead of being dropped
  ([.als format](als-format.md) › Notes).
- Copying, cutting, pasting and duplicating a note carries its mute with it; `note.setMuted` is the
  only command that changes it. The note tools that change notes (transpose, reverse and the rest,
  › Note tools) keep each note's mute, and act on muted notes as they do on the others, so a
  part can be muted, moved and unmuted without the mute being lost.
- **Later ([#351](https://github.com/suhina-daw/suhina-daw/issues/351)):** per-note probability and
  velocity range; muting a whole clip or a time range of the grid.

## Copy, cut, paste and duplicate

- **Built ([#344](https://github.com/suhina-daw/suhina-daw/issues/344)):** while the piano roll has
  the keyboard, **Ctrl+C** copies the selected notes (`note.copy`), **Ctrl+X** cuts them
  (`note.cut`: copies and deletes, one undo step), **Ctrl+V** pastes the copied notes
  (`note.paste`) and the duplicate key duplicates the selected notes (`note.duplicate`). A paste
  goes to the start of what is selected (its first note, or a time selection's start), so a copy
  pasted at once lies on the notes it came from, selected, to be moved off them (they replace
  nothing there, whatever **Allow stacked notes** says); with nothing selected it goes to the
  insert mark (a cut leaves it where the notes were), else the playhead inside the clip, else right
  after the copied notes. Duplicate goes on right after the selection. The
  duplicate key is **Ctrl+B** with the **Draw-first** keymap preset and **Ctrl+D** with
  **Select-first**, the default (› Keymap presets); it can be changed like any other key.
  With no note
  selected (or, for Ctrl+V, no notes copied) the keys act on the selected clip, as elsewhere.
- **Ctrl+V after copying notes:** when notes were what was copied or cut last, Ctrl+V pastes them
  into the clip the piano roll shows, even when a click on another clip in the view took the
  other keys from it: copy notes, pick another MIDI clip, Ctrl+V. The paste gives the piano roll
  the keyboard. A clip, a time range, a track or automation copied after the notes makes Ctrl+V
  paste that again.
- The keys are Ctrl on Windows and Linux and Cmd on macOS. The window reports them (and the other
  system keys for the same thing: Shift+Delete, Ctrl+Insert and Shift+Insert on Windows, and the
  Cut, Copy and Paste keys some keyboards have) as cut, copy and paste rather than as keys; the
  keymap reads them as Ctrl+X, Ctrl+C and Ctrl+V. The window reports a paste only while the
  system clipboard holds text, so copying or cutting notes or a clip in Suhina also puts a short
  line ("Suhina: notes copied") on the system clipboard.
- The toolbar's Cut, Copy, Paste and Duplicate icon buttons (› Layout) run these same commands on
  the selected notes or a time selection's, greyed out when there are none; Ctrl+X and Ctrl+C keep working whichever
  preset is chosen.
- Copied notes keep their spacing, their keys, lengths and velocities. Paste puts the first of them
  right after the end of the selected notes; with none selected, at the insert mark, or else at the
  playhead when it is inside the clip (a looping clip maps it into its loop); else right after where
  they were copied from. Duplicate puts the copy right after the selection's end (the selection spans
  from its earliest start to its latest end). Pasted and duplicated notes are selected; the notes they
  land on stay, or go when notes do not stack.
- With a time selection, Duplicate and Paste put its notes (the selected ones, or those that start in it) one stretch on, as far in
  as they were, and the time selection goes on to that stretch with the copies selected, so the keys
  run again carry on after them. With no note in the stretch, Duplicate does nothing. **Ctrl+Z** on
  such a copy, or on a copy of selected notes, brings back what was selected before it.
- The note clipboard belongs to the open project's session, apart from the clip clipboard; notes
  copied in one MIDI clip paste into any other. It is not saved with the project.

## Velocity

- **Built:** in the velocity lane, a note's bar is grabbed anywhere over the note's width (and a
  few pixels before its start, where its stem is drawn); dragging it sets the note's velocity to
  the height of the pointer in the lane (the top is 127, the bottom 1). With several notes
  selected and the dragged one among them, the others change by the same amount, each kept within
  1 to 127. The lane shows the values while dragging; letting go is one `note.setVelocity`, one
  undo step.
- **Built ([#351](https://github.com/suhina-daw/suhina-daw/issues/351)):** **Alt+drag** up or down
  on a note (Option on macOS; Alt held when the button goes down on the note's body, with the Select or
  Draw tool) changes its velocity, one step per point, up louder; with several notes selected and
  the dragged one among them, every selected note changes by the same amount, the dragged one kept
  within 1 to 127. While dragging, the note's new velocity is shown over it ("Velocity 112"), the
  notes and their stems follow, and the note does not move; letting go is one
  `note.setVelocity` with `by`, one undo step.
- **Built ([#351](https://github.com/suhina-daw/suhina-daw/issues/351)):** a drag in the velocity
  lane that starts where no bar can be grabbed (or any drag in the lane with Alt held, for notes
  that leave no gap) draws a **line**; every stem whose note starts between the line's two ends in
  time takes the line's height at that start, whether selected or not. The stems follow while
  dragging; letting go is one `note.setVelocity` with `velocities` (one value per note), one undo
  step. A line that spans no stem does nothing.
- **Later ([#351](https://github.com/suhina-daw/suhina-daw/issues/351)):** release velocity and a
  note's probability (a per-note chance to play, [#1152](https://github.com/suhina-daw/suhina-daw/issues/1152)),
  shown as a second lane.

### Velocity range

**Built ([#1282](https://github.com/suhina-daw/suhina-daw/issues/1282)):** each note has a velocity
range (0 by default): how far above (or, negative, below) its velocity it may play, rolled each
time it starts. It reaches only as far as the velocity can go: a note of velocity 100 takes a range
from −99 to +27, one at 127 none above it. A note of velocity 100 with a range of +20 plays somewhere from 100 to
120 on each pass of a loop; a range of 0 plays exactly 100. The played velocity stays within 1 to
127. The note keeps its own velocity; the roll happens where the note starts, in the one render
path, from a pure function of the note and where it plays, so an offline render gives the same
velocities every time and matches what was heard
([ADR 0037](../decisions/0037-rolled-note-values.md)). MIDI export writes the note's own velocity.

- **The lane:** a note with a range shows it as a faint whisker beside its stem's head, from its
  velocity to the furthest it may play, with a tick at that end.
- **Dragging:** **Ctrl+drag** a stem (Cmd on macOS) sets the range: from the grabbed note's
  velocity to the pointer's height, above it a range up and below it one down; every selected note
  takes the same range. The bar follows while dragging; letting go is one `note.setVelocityRange`,
  one undo step.
- **Keys:** **Alt+Shift+Up** and **Alt+Shift+Down** raise and lower the selection's range by one
  (`pianoRoll.rangeUp`, `.rangeDown`; `note.setVelocityRange` with `by`).
- **The clip panel's figures** show, under the velocities of what the tools act on, a **Plays** row
  with the velocities they may play at once rolled, from the quietest to the loudest ("100–120"
  for a note of 100 with a range of +20; "51–100" for one of 80 with −29 and one of 100 without),
  where any of them has a range. A figure's value keeps to the room right of its name.
- **Commands:** `note.setVelocityRange {notes, range | by}`, one undo step; `note.list` gives a
  note's `velocityRange` where it has one; the project file writes `velocity_range` from version 13.
- **Import:** what another project format holds of a note's velocity range comes in once it is
  written down in that format's spec from a file of our own.

## Quantise

- **Built ([#345](https://github.com/suhina-daw/suhina-daw/issues/345), in the clip column
  [#443](https://github.com/suhina-daw/suhina-daw/issues/443), the MIDI tools column
  [#460](https://github.com/suhina-daw/suhina-daw/issues/460), the Transform tab #1222):** Ctrl+U quantises the
  selected notes, or with none selected the notes that start in a time selection (nothing when it
  holds none), or with no time selection every note of the clip, with the last settings, at
  once. The quantise controls are **Quantise** in the **Transform** tab of the clip panel's tools
  (› Note tools), on the left of the note grid: **Grid** (1/32 to 8 bars, triplets too; 1/16 at
  first), **Amount** (0 to 100 %, 100 at first) and **Move ends too** (off at first), and the
  Apply button under them that says what it quantises (**Quantise clip**, **Quantise 3 notes**). The toolbar's
  quantise icon shows them (and lights while they show); a second click goes back to the Notes
  tab. Nothing floats over the note grid.
- Escape goes back to the Notes tab. A press elsewhere does not (the tab is part of the panel, not
  a pop-up). The settings are kept for Ctrl+U until Suhina closes.
- Each start moves towards the nearest grid line by the amount: 100 % lands on the line, 50 %
  goes half way, 0 % changes nothing. A note already on a line keeps its exact start. A tie
  between two lines goes to the later one. Without ends a note keeps its length; with ends its
  end moves towards the nearest line the same way, and when that line is on or before the
  quantised start, to the first line after it, so a note never becomes zero long.
- The block's grid is its own and does not follow the piano roll's grid value (nor the control
  bar's), so snapping while drawing and quantising can differ. Bars are as long as the project's time signature
  makes them.
- The edit is `note.quantize` (see Commands), one undo step, so it also runs from the CLI and MCP.

### Clip column

- **Built (#1222):** a MIDI clip's column is its **panel**, as an audio clip's is
  ([clip panel spec](clip-panel.md)): a title row (the clip's color, a click opens the palette; its
  name, a double-click renames it; its length in beats; the **Clip / Devices** switch), then the
  **Clip part** the two kinds share: **Start** | **End** with **Set**, the **Loop** switch,
  **Position** | **Length** with **Set**, and **Scale** (root and mode, `clip.setScale`). Under
  the Clip part, what the tools act on in figures (below), at any height: in a short detail area
  their rows are left out whole from the bottom up, so the panel keeps its width (and the piano
  roll its place) while the detail area is resized. The note tools sit beside the Clip part
  (› Note tools), with the devices stacked too, as the piano roll stays along the bottom. The piano
  roll takes the rest.
- **Several clips picked** in the Arrangement: the title says how many ("2 selected") and the
  panel shows the last picked clip; its Loop switch turns every picked clip's loop on or off with
  it, all of them one undo step (one `clip.setLoop` each, with one `gesture`). With several MIDI clips picked (#1054) the piano roll edits one of them, the one with the
  focus (the last picked); the others' notes are drawn faint where they play, as ghost notes are,
  and the view runs on over them. The title's name is then a list of the picked clips, the one
  being edited lit (**Editing**); picking another gives it the focus. A strip over the ruler shows
  each picked clip as a bar in its track's color where it lies in time, with its name, and the
  edited one brightest; clips at the same time lie one above the other, in up to four rows; a
  click on a bar, or on a clip's faint note with the Select tool, gives it the focus, as a
  double-click of the right button on a faint note does. The **Focus** switch at the strip's left
  keeps the focus on the clip picked first. Keys and selections act on the focused clip: with
  notes selected the edit keys act on them, and with none selected on the clips. The least height
  grows by 16 px for each row the strip can take.
- **An audio clip's column** is its panel, in parts (Clip, Audio, Gain and Pitch) with a gain
  fader, a pitch knob with cents, the clip's tempo, Set buttons and numbers to type:
  [clip panel spec](clip-panel.md) ([#1190](https://github.com/suhina-daw/suhina-daw/issues/1190)).
- **What the tools act on, in figures**: first a heading row, as a section's title with a
  hairline under it: what the tools act on, **Whole clip**, **Selection** (in the accent while
  notes are selected) or **No notes in time** (a time selection that holds no note start; the
  tools then act on nothing), and at its right how many notes that is (`4 notes`, `3 of 12`). Under it, for the selection or, with nothing selected, the whole clip, and
  only when they say something:
  - **Pitch**: the range of the keys, by name, such as `C3` for one key or `C3–G3` for several.
  - **From** and **To**: the span in the clip's beats, as the ruler writes them (bar and beat,
    such as `2.1` and `2.3`), from the earliest start to the latest end. They describe the notes as
    they are on the grid, so a drag shows the values it would land on only when it is let go.
  - **Muted**: how many of them are muted, so a run muted with the Mute tool is visible here as
    well as on the grid.
  - **Velocity**: the range of the velocities as 1 to 127, such as `64` or `64–127`, and under it a
    bar of 1 to 127 with the range lit.
- **Built:** the panel never wraps a value onto more lines, at any height or width. A value too
  long for its place is shortened; rows that do not fit under the bottom are left out whole rather
  than drawn cut in half, and the title goes last.
- The figures are window state, like the selection itself: not part of the project, not an undo
  step, and gone when the selection is cleared or another clip is shown (› Selecting).
- **Later:** quantise while recording (record quantisation) belongs to recording, which has its own
  issue.

## Scale and key

**Built ([#347](https://github.com/suhina-daw/suhina-daw/issues/347)).** A MIDI clip can have a
scale: a root (C to B) and a mode: major, minor, harmonic minor, melodic minor, the church modes
(dorian, phrygian, lydian, mixolydian, locrian), major and minor pentatonic, and blues. The scale
belongs to the clip's content ([ADR 0001](../decisions/0001-daw-neutral-model.md) › Amendment:
clip scales) and is saved with the project; a clip has none until one is set.

- **The clip panel's Scale row** (› Clip column, `docs/spec/clip-panel.md`) sets it: a switch (a
  little keyboard, lit while the clip has a scale; "Scale switch: On"), the **root** and the
  **mode**, each a list. Off, the root and the mode show the scale the switch turns on: the one the
  clip had when it was switched off (kept while Suhina is open), or Settings › Clip editor ›
  **Default scale** (C major unless changed). The switch, a root and a mode each run
  `clip.setScale`, one undo step (Ctrl+Z takes it back); a root or a mode picked while off turns
  the scale on with it. A click on the root or the mode gives it the arrow keys until a click
  elsewhere (or Escape with its list closed): with its list closed (a second click, or Escape)
  **Up** and **Down** pick the previous and the next root or mode at once, without the list, each
  its own `clip.setScale`; with the list open they move a highlight through it and **Enter** picks
  it. The panel's other lists (the Transform tab's transformation, Quantise's grid, the clip being
  edited) take the arrows the same way, and while one has them the window's arrow keys (the piano
  roll's, the Launcher's) wait.
- **The toolbar's Rows group** (› Layout): **Fold** (› Zoom and scroll) and **Scale**, then
  **Highlight** (Highlight scale), toolbar buttons like the others, with no frame round them, each lit while on. **Scale** folds the rows to the clip's
  scale (› Zoom and scroll), turning the scale on first when the clip has none (as the clip
  panel's switch does); off again, every row shows and the clip keeps its scale. The clip panel's
  switch, root and mode set the scale without folding a row, and the switch off leaves Scale
  unlit, as there is no scale to fold to. Highlight, on unless turned off, tints the
  rows of the scale and marks its keys as below; off, the rows look as without a scale, while the
  scale still folds rows, fits notes and names the key column's rows. It is kept in Settings.
- **The rows of the keys in the scale are tinted with the clip's color** (8 % of it over the
  dark rows, the root's 14 %), in place of the white-key and black-key rows a clip without a scale
  shows, and the other rows stay dark; each key in the scale
  has a 2 px mark at the right edge of the key column. While the clip has a
  scale, each row of the key column in view is named for readers and tests: "Key E3 in scale", or
  "Key F3" for a key outside it.
- **A shared content.** Setting the scale through a clip whose content other clips also play gives
  that clip its own copy of the content first, as a note edit does (› Coordinates): the other
  clips keep theirs, and one undo takes back both. A shared pattern stays one content.
- **The project's default scale** (`project.setDefaultScale`, also in `project.info`) is the
  scale a new MIDI clip takes: one `clip.create` makes, a recorded take and a MIDI file dropped
  on a track. Clips that exist keep theirs; a new audio clip has none. The control bar's **Scale**
  field shows and sets it ([the control bar](ui-session-view.md#window-regions)), and each project
  tab has its own. Settings' **Default scale** is apart from it: it is only what a clip's switch
  turns on.
- **Fit to scale** (`note.fitToScale`, › Note tools) fits to the clip's own scale when the
  call names neither a root nor a scale; the Notes tab's button fits to the clip's scale, and for
  a clip with none sets one first (the panel's Scale sets it too, › Clip column).
- **Later:** drawing that snaps to the nearest key of the scale (a toggle);
  reading a Live Set clip's scale where the file has one.

## Ghost notes

**Built ([#348](https://github.com/suhina-daw/suhina-daw/issues/348)).** The notes of other clips
are drawn faintly behind the edited clip's own notes and cannot be edited, so a part can be
written against another (a bass line against the chords). A double-click on one with the right
button opens its clip in the editor.

- **The ghost menu** in the toolbar, after the workflow menu (› Layout), reads **Ghosts** (its arrow
  alone when the toolbar is short of room), dimmed
  while nothing is shown; its accessible label and its tooltip name what is shown ("Ghost notes
  Playing together"). Its entries, the chosen one ticked:
  - **None**: no ghost notes.
  - **Playing together** (the default): the clips that play at the same time as the edited clip.
    For an arrangement clip, every other arrangement clip, on any track, that plays during the
    edited clip's first pass (below); a clip that is turned off is left out. For a Launcher slot's
    clip, the clips in the other slots of the same scene: launching the scene starts them
    together, so each is laid out from the same launch (a looping slot clip goes on for ever, one
    that does not loop stops after its length).
  - **This track**: the other clips of the edited clip's track (the other clips on its lane for an
    arrangement clip, the other slots of its column for a slot's clip), each laid out as if it
    started together with the edited clip.
  - **Clip…**, a submenu listing every other MIDI clip of the project by its name, track and place
    ("Walk on Bass at bar 17", "Walk on Bass in scene 2"; at most 500): one picked clip, on any
    track, laid out as if it started together with the edited clip. Picking the edited clip itself
    is not offered.

  The choice is window state, kept until Suhina closes and across the clips shown: not a command,
  not saved with the project and not an undo step. A picked arrangement clip is named by its
  track and its id, so it stays picked when other clips on the lane move; a slot's clip by its
  slot. When that clip or slot holds nothing any more, nothing is shown.
- **The time mapping.** Each other clip is laid out in time through its own start, offset and loop,
  as the engine plays it: from its start it plays its content from its offset; a looping clip
  plays on to its loop's end and then round the loop for the rest of its length (an offset at or
  past the loop's end starts where it falls inside the loop). Only the part of each note that
  sounds while the edited clip plays is drawn: a note held across the edited clip's start, a
  loop's end or the other clip's end is cut there. The edited clip's own time is its **first
  pass**: from its start until its content first reaches its loop's end, or its whole length when
  it does not loop. A moment of that time maps to the content beat the edited clip plays then (its
  offset plus the beats since its start), so a looping edited clip shows what plays with its
  first time round, not every pass on top of each other. Muted notes are not drawn.
- **Drawing.** Ghost notes are drawn under the clip's own notes and over the grid's rows, as
  plain rectangles in their own track's color at 25 % opacity: no name, no edge, no velocity
  stem. The notes of a clip that does not sound (turned off, or on a muted track) are the grey
  the Arrangement draws such a clip in, at the same opacity, and so is its bar among several
  picked clips (#1393). A click, a double-click or a drag on a ghost note does what it does on the empty grid (a
  click with the Select tool clears the selection, a double-click adds a note there), apart from a
  double-click of the right button, which opens its clip, and the clicks that give one of several
  picked clips the focus (› Several clips picked). A ghost is never selected, moved or listed by
  `note.list`. For readers and
  tests each ghost in view is labelled "Ghost note E1 at beat 0 from Bass" (key, content beat,
  track), a label that only describes and senses nothing.
- **Limits.** At most 20 000 ghost notes are mapped for one clip and at most 512 of those in view
  are labelled, so a large project never draws or maps without end.
- **Later:** ghost notes for an audio clip's editor; a color or opacity setting.

## Slicing and gluing

- **Built ([#443](https://github.com/suhina-daw/suhina-daw/issues/443)):** the **Slice** tool (›
  Drawing notes) splits the notes a drawn cut line crosses, straight or slanted with Shift, and
  with the right button also deletes the shorter piece of each; `note.split` (see Commands) does
  the same for named notes at one beat or a beat each, so the CLI and MCP can split too. One stroke
  is one command, one undo step.
- **Later ([#349](https://github.com/suhina-daw/suhina-daw/issues/349)):** a command that chops the
  selection into notes of one grid step each. Joining notes of one key into one is built (`note.join`,
  Ctrl+J, › Joining, fitting, cropping and splitting), and so is legato (the Notes tab).

## Chords

- **Later ([#350](https://github.com/suhina-daw/suhina-daw/issues/350)):** a chord tool: draw one note and a chosen chord (major, minor, seventh and so on, or
  one from the clip's scale) is added on top of it. Strum and arpeggiate a selected chord: spread
  the starts of its notes over a time set by dragging (strum), or play them one after another on
  the grid (arpeggiate). Inversions move the lowest or highest note an octave.

## Note tools

- **Built (#1222; before, a MIDI tools column of their own,
  [#460](https://github.com/suhina-daw/suhina-daw/issues/460),
  [#349](https://github.com/suhina-daw/suhina-daw/issues/349)):** a MIDI clip's panel has a
  **tools part** beside its Clip part (› Clip column), shown while a MIDI clip is open and hidden by
  a click on the **MIDI tools** icon in the toolbar (› Layout). Showing or hiding it is window
  state: it is not a command, not saved with the project and not an undo step, and hiding it never
  changes the notes or the selection. `midi-tools` styles it (its background, its text, its
  width from 120 to 480 points, 128 by default, the room between its rows with `--suhina-gap`, and
  its fields' and buttons' height with `button { height }`); `slider { --suhina-appearance: knob }`
  inside it draws Transform › Quantise's amount as a knob (`docs/spec/theme-skins.md`). The figures under the Clip part (› Clip column)
  say what the tools act on, and stay while the tools are hidden.
- Its tab row has two tabs, **Notes** and **Transform** (`editor-tab`, `#tab-notes` and
  `#tab-transform`; the one shown in `text.primary` over a 2 px `accent` line). Both tabs are the
  part's width.
- The tools keep their settings (Transpose's semitones, Humanise's, the velocity tools') until
  Suhina closes, as quantise's are, and the tab and the transformation chosen too.
- **Notes** tab: Transpose, then the tools two to a row, one click each, over the notes the chip
  names, one undo step, so the same edit runs from the CLI and MCP (› Commands). At its foot the
  clip's **Swing** row ([#1221](https://github.com/suhina-daw/suhina-daw/issues/1221)): the
  **Global** switch and a slider of the swing the clip plays, the project's or its own ([swing
  spec](swing.md)); it changes the clip, whatever the tools act on.

  | Tool | Does | Command |
  |---|---|---|
  | **Transpose** (its semitones and **Apply**) | Moves the notes by the semitones in its field, −24 to +24; the field starts at 0, and **Apply** is greyed out while it is 0 | `note.move` with `semitones` |
  | **Fit to scale** | Moves each note to the nearest key of the clip's scale. A clip with no scale opens a list of the modes, each with its roots: picking one sets the clip's scale (`clip.setScale`) and fits the notes to it, two undo steps | `note.fitToScale` |
  | **Invert** | Mirrors the pitches around the middle of the selection's range | `note.invert` |
  | **Reverse** | Turns the selection round in time, inside its own span | `note.reverse` |
  | **Legato** | Makes each note last until the next one starts, at most, and the last notes until the next note after them, else the clip's end; with no note selected, the notes that start in a time selection last until its end | `note.legato` |
  | **×2**, **÷2** | Stretches or squeezes the selection in time, its starts and its lengths | `note.stretch` |

- **Transform** tab, one under another: a list of transformations, a short line on what the
  chosen one does, its settings, and at the bottom **Apply**, the part's width, which says what it
  does and to what (**Humanise 3 notes**, **Ramp clip**); a tooltip on it says the same line.
  A setting that is on or off (**Move ends too**) is a check box with
  its name after it, ticked while on, so that it does not read as a second button over Apply;
  a click anywhere on its row turns it. Where the part is too narrow for the whole name it
  shows a short one (**Ends too**) instead of cutting it; the tooltip and the
  accessible name keep the whole one.

  | Transformation | Settings | Command |
  |---|---|---|
  | **Quantise** | **Grid**, **Amount**, **Move ends too** (› Quantise) | `note.quantize` |
  | **Humanise** | **Timing ±** in milliseconds (0 to 50, 10 at first), **Velocity ±** in steps (8 at first) | `note.humanize` with `ms`, `velocity` |
  | **Randomise velocity** | **Velocity ±** (16 at first) | `note.randomizeVelocity` |
  | **Ramp velocity** | **From**, **To** (20 and 120 at first) | `note.rampVelocity` |

- **Humanise** ([#1214](https://github.com/suhina-daw/suhina-daw/issues/1214)) moves notes slightly,
  like a person playing: each start by a normally distributed draw (most small, a few larger, none
  past **Timing ±**) and each velocity the same way within **Velocity ±**, a fresh draw each time,
  so pressing it twice gives two different results. Milliseconds are counted at the project's
  tempo. Each note has a draw of its own, the notes of a chord too, and moves whole: it keeps
  its length, as a played note does, unless that would run into the next note on the same key,
  where it ends at that note's start. No start goes before the clip's start. There is no
  setting for chords: within the small limits a person's timing has, a chord's notes land a few
  milliseconds apart, as a played chord's do. Its fields keep
  their width while they are dragged, so the panel does not move. A tooltip on each setting says
  what it does.
- Ctrl+U runs Quantise with its settings while the tools are hidden too, and with the detail area
  stacked where the tools do not fit.
- **Invert** mirrors each note's key around the middle of the range the tool acts on: the lowest
  and highest key named (the selection's, or the clip's), so `C3` and `C5` swap and `C4` stays.
  **Reverse** puts the last note first inside the span from the earliest start to the latest end,
  each note keeping its length, so a rising line becomes a falling one at the same place in the
  clip. **×2** and **÷2** stretch relative to the earliest start, keeping the first note where it
  is. **Legato** moves each note's end to the start of the next note it acts on, on any key
  ([#1112](https://github.com/suhina-daw/suhina-daw/issues/1112)), never shorter than a hundredth of a
  beat. Notes that start together end together, at the next later start, and the last ones keep
  their length.
- **Later ([#350](https://github.com/suhina-daw/suhina-daw/issues/350)):** the chord tool, strum
  and arpeggiate, inversions; a length field (`note.resize`) and a legato mode that also moves
  starts.

### MPE LFO

**Built:** the clip panel's Transform tab lists **MPE LFO**. It puts a low-frequency oscillation on
one curve of each selected note (every note when none is selected; a muted note takes none),
one `note.lfoExpression`,
one undo step ([MPE](mpe.md#lfos)). It covers the time selected (`from`, `to`) or, with none and a
point of the target's curve selected (Shift and a click), the stretch from that point to the next
one (or to the note's end); otherwise the whole note. Apply says which ("…, in the time selected",
"…, after the selected point"). Outside the stretch the curve stays; Attack and Decay are parts of
the stretch. While it is chosen and MPE is on, what it would make is drawn dashed over those notes
while the pointer is away from the grid (at the tool's settings); over the grid it is not drawn,
where it would be taken for the notes' own curves. The panel shows the wave over one bar under Target and Mode.

- **Target:** Pitch, Slide or Pressure.
- **Mode:** **Keep** (the default) keeps the wave on the notes as settings riding on the curve,
  editable afterwards; **Add** writes it as points swinging around the curve already there, so a
  bend keeps its shape; **Replace** writes it as points around Base (`mode`).
- **Wave:** Sine, Square, Triangle or Random; **Shape**, -1 to 1, skews the wave: the sine and
  triangle lean toward the start (negative) or the end (positive), the square's pulse narrows or
  widens, the random wave's steps glide (positive) or jump (negative). **Reseed** picks another
  random wave.
- **Rate:** one cycle per 1, 1/2, 1/4, 1/8, 1/16, 1/32, 1/64 or 1/128 of a bar, each also
  dotted or triplet; **Time shift**, -100 to 100 % of a cycle: positive delays the start, negative
  moves the phase.
- **Amount:** how far the wave swings either way: up to 96 semitones for pitch, 0 to 127 for slide
  and pressure, negative turning it over; **Base**: the value it swings around (semitones from the
  note, or 0 to 127).
- **Attack** and **Decay**, 0 to 100 % of the note: the swing grows from nothing over the attack
  and falls back to nothing over the last part of the note given by the decay; together they are at
  most 100 %, and raising one lowers the other.

Its number fields are dragged place by place, as the clip's tempo is: the place under the pointer
is underlined, and a drag up or down steps that place (the whole part by 1, a decimal by its own
step).

Add and Replace give each note points every 1/32 of a cycle (at most every 1/256 beat), within the
curve's limit; values outside the target's range are held at its ends.

**A kept LFO** (Keep) is drawn in its note's curve, and on a selected note, with MPE on, as a bar
just above the wave and the curve's points over the stretch it covers (in a lane, at the lane's
top), or just below them (at the lane's bottom) while its amount is negative, named `LFO`. Where
a point is still on the bar's middle (a lane, a bar at the grid's edge), the knob is beside the
point. Each Apply in Keep adds one;
bars on one side whose stretches overlap stand in rows of their own, the later further out:

- **A click on the bar** picks it and opens its own panel beside the note (right of it where there is room, else left of it),
  its fields two to a row: Wave, Rate, Shape, Shift,
  Amount (semitones for pitch, 0 to 127 for a lane), Attack, Decay and, for the random wave,
  Reseed. Each change is sent at once (`note.setLfo`), so the wave is heard and drawn as it is
  edited, and a field's drag is one undo step; a double-click on a field puts it back to what the
  MPE LFO tool starts a new LFO with (Shape, Shift, Attack and Decay 0, Amount 1). **×** closes
  it, **Delete** beside it removes the LFO (`note.removeLfo`); picking another note lets it go.
  The Transform tab's MPE LFO is not changed by a pick: it stays the settings a new LFO starts
  from.
- **Dragging the bar** moves its stretch, **dragging an end** (`LFO start`, `LFO end`) moves that
  end, on the grid unless Alt is held and inside the note; **dragging the knob** in its middle
  (`LFO depth`) up or down sets how far it swings (pitch by rows, in steps of 0.05 semitone, with
  Shift ten times finer, in steps of 0.01; a lane by its height), and a double-click on the knob
  puts it back to Amount 1. Each drag is one `note.setLfo`.
- **Right-click on the bar:** **Bake into points** writes every LFO the note keeps into its curves
  (`note.bakeLfo`); **Delete LFO** removes it (`note.removeLfo`).

## Shortcuts

The piano roll's keys work after a click anywhere in a MIDI clip's detail area: the piano roll,
and the clip's panel and note tools beside it, so Ctrl+X or Ctrl+D there act on the notes and not
on the Arrangement's clips. A field being typed in takes the keys while it is edited.

Built (the first version, and keyboard editing from [#344](https://github.com/suhina-daw/suhina-daw/issues/344)):

| Keys | Does |
|---|---|
| Double-click on an empty spot | Adds a note (Select tool; › Double-click) |
| Double-click on a note | Deletes it (Select tool; › Double-click) |
| Click, Shift+click, Ctrl+click | Selects a note, adds or takes it out of the selection (a note not selected is selected as the button goes down; a selected note keeps the selection until the click ends, so it can be dragged) |
| Drag from an empty spot | Selects the notes in the rectangle |
| Drag a note | Moves the selection (time snapped by grid steps; a grabbed note off the grid moves freely to the first grid line, then snaps to a line or to its own offset from the grid, whichever is nearer, so it can be put back on the grid; pitch by semitones; folded, each note by the same number of shown rows from its own key — or from the nearest shown key in the move's direction for a hidden note — so none lands on a hidden key if a target exists) |
| Drag a note's right edge | Changes the selection's length (the grabbed end snaps as a move does: magnetically when it is off the grid) |
| Drag a note's left edge | Moves the selection's starts, keeping their ends |
| Ctrl+drag a note (Cmd on macOS) | Copies the selection to where it is let go (folded, each copy by the same number of shown rows from its note's key, as a move); Ctrl pressed or let go during a drag switches between moving and copying |
| Alt+drag a note up, down | Changes the selection's velocity (Alt held at the press) |
| Alt while drawing, or pressed during a drag | No snapping |
| Ctrl+1, Ctrl+2 | Makes the grid finer, coarser (Narrow grid, Widen grid; after a click in the piano roll) |
| Ctrl+3 | Turns the triplet grid on or off (after a click in the piano roll) |
| Ctrl+4 | Turns snapping to the grid on or off (after a click in the piano roll) |
| Drag a bar in the velocity lane | Sets its note's velocity to the pointer's height (the selection by the same amount) |
| Drag from an empty spot of the velocity lane, or Alt+drag in it | Draws a line: each stem it spans takes its height |
| Drag the velocity lane's top edge | Makes the lane taller, shorter |
| Delete, Backspace | Deletes the selected notes (after a click in the piano roll) |
| Ctrl+U | Quantises the selected notes, or every note, with the last settings |
| Ctrl+A, Escape | Selects every note, clears the selection |
| Left, Right | Moves the selection one grid step earlier, later |
| Up, Down; Shift+Up, Shift+Down | Moves the selection a semitone (folded, each note to the next row shown, so it stays in the scale: `note.move` with `keys`; a hidden note with no row in that direction stays put and is left out of `notes` and `keys`); an octave |
| Shift+Left, Shift+Right | Takes the selection's ends to the previous, the next grid line; with stacked notes off, never past the next selected note of the key (› Resizing) |
| Alt+Left, Alt+Right; Alt+Shift+Left, Alt+Shift+Right | Moves the selection, or changes its length, by a 1/128 note, off the grid (› Moving, › Resizing) |
| Ctrl+Right, Ctrl+Left | Each selected key's selection goes to its next, previous note; the notes stay (› Selecting from the keyboard) |
| Ctrl+Up, Ctrl+Down | Selects the clip's next, previous note, in time and then by key; from a chord its lowest, highest note |
| Ctrl+Shift+Right, Ctrl+Shift+Left | Moves each selected key's selection end one note later, earlier: away from where it started it grows, back towards it it shrinks |
| Ctrl+Shift+Up, Ctrl+Shift+Down | The same in the Ctrl+Up order |
| Ctrl+C, Ctrl+X, Ctrl+V | Copies, cuts, pastes notes |
| Ctrl+D, or Ctrl+B with Draw-first | Duplicates the selected notes (› Keymap presets) |
| Ctrl+Z, Ctrl+Shift+Z | Undo, redo (as everywhere) |
| Wheel, Shift+wheel | Scroll keys, scroll time |
| Ctrl+wheel; Ctrl+Shift+wheel or Alt+wheel | Zoom time; zoom key height |
| Right button held + wheel | Chooses the next or previous tool, stopping at the first and last |
| Shift+drag with Draw | Draws notes back to back, the last note's length each |
| 1, 2, 3, 4, 5, 6 | Chooses Select, Draw, Paint, Erase, Slice, Mute (after a click in the piano roll) |
| B | Switches between the Select and Draw tools (after a click in the piano roll) |
| Click, drag in the key column | Plays the key, through the track's instrument |
| Ctrl+click, Ctrl+drag in the key column | Selects the notes of that pitch, of those pitches |
| Middle-button drag | Pan |
| Drag a loop handle, the loop bar, a marker on the ruler | Moves the loop's end, the loop, the clip's start or end (on the grid; Alt free; › Layout › Ruler) |
| Drag the ruler up, down; sideways | Zooms time out, in; scrolls time |
| Z, Shift+Z | Zooms to the selected notes (the whole clip when none is selected); to the whole clip (after a click in the piano roll) |
| Ctrl+L | The clip's own loop: over the time selection (again on the same stretch: off), or with no time selection the clip's loop on or off, as a click on the ruler's loop bar (after a click in the piano roll; elsewhere Ctrl+L is the Arrangement's loop) |
| Alt+L | Legato, as the Notes tab's button: the selected notes, or every note when none is selected (after a click in the piano roll; › Other note tools) |
| Ctrl+J; Ctrl+Alt+J | Joins the selected notes on one key, over any gap between them; fits the selected notes to the time selection (› Joining, fitting, cropping and splitting) |
| Ctrl+Shift+J; Ctrl+E | Crops the clip to the time selection; splits the clip at the time selection's edges (an arrangement clip; the split key, the piano roll's while it has the keyboard) |
| Alt+Shift+Up, Alt+Shift+Down | Raises, lowers the selection's velocity range by one (› Velocity range) |
| Ctrl+drag a stem in the velocity lane | Sets the selection's velocity range to the pointer's height (› Velocity range) |
| Ctrl+Shift+E | Hides the editor (the detail area), or shows it again (`view.editor`, › Least height and closing) |

The piano roll's own keys are a scope of their own: while it has the keyboard they come before a
window key on the same key (Ctrl+E splits the piano roll's clip there and the selected arrangement
clip elsewhere), so the two are not a conflict. The keys after a click in the piano roll are keymap actions ([`docs/shortcuts.md`](../shortcuts.md)):
the `selection.*` ones the window has anyway, and `pianoRoll.selectAll`, `.deselect`, `.earlier`,
`.later`, `.up`, `.down`, `.octaveUp`, `.octaveDown`, `.shorter`, `.longer`,
`.selectNextOnKey`, `.selectPreviousOnKey`, `.selectNextNote`, `.selectPreviousNote`,
`.growSelectionOnKey`, `.shrinkSelectionOnKey`, `.growSelection`, `.shrinkSelection`, `.draw`,
`.tool1` … `.tool6`, `.gridNarrow`, `.gridWiden`, `.gridTriplet`, `.gridSnap`, `.zoomSelection`,
`.zoomClip`, `.legato`, `.loop`, `.join`, `.fitToTime`, `.crop`, `.splitNotes`, `.rangeUp` and
`.rangeDown`, which are read only
while the piano roll has the keyboard, so they can be changed like the rest. `pianoRoll.quantize`
(Ctrl+U) means nothing elsewhere, so it works whenever the piano roll shows a clip.

While the piano roll has the keyboard, only the keys listed for it run, and every other key does
nothing, even where the piano roll has no key of its own on it. The ones that run:

- the piano roll's own (`pianoRoll.*`) and the edit keys, which act on its notes there (copy,
  cut, paste, duplicate, delete);
- undo and redo, and the file and project keys (new, open, save, the next and the previous
  project);
- playback: play or stop, following the tempo map, and playing notes from the computer
  keyboard;
- the window's views and panes: Launcher and Arrangement, the detail area and the editor, the
  devices and the plug-in editor, the browser and its search, quick add, the sample map, the
  window's zoom, Settings and About.

Everything else is left alone: the selected slot's keys, the selected clips' Mute, Rename, Split,
Consolidate, Group, Ungroup and take keys, Select all clips, adding a track, the Arrangement's
tools and grid keys, its automation lanes (**A**), the gain envelope, the waveform zoom, a marker
at the playhead (**M**), the Arrangement's loop (**Ctrl+L** is the clip's own loop there), Insert MIDI clip and key mapping. So a key
pressed while editing notes never acts on the view behind them. The rule is a list of what runs,
not of what is left alone, so an action added later does nothing in the piano roll until it is
listed (`in_piano_roll` in `crates/ui/src/settings/keymap.rs`).

Later: Ctrl+G (glue), added to the keymap when built.

## Workflow modes

**Built ([#490](https://github.com/suhina-daw/suhina-daw/issues/490)).** The way the piano roll
works is a **mode**: one of the three presets below, or **Custom**. The **workflow menu** in the
piano roll's toolbar, after the Rows group, shows the mode's name (its arrow alone when the toolbar
is short of room; its accessible label is "Workflow" and the name, such as "Workflow Select-first")
and can be changed at any time, while editing; Settings › Keys › **Preset** offers the same four modes. The menu lists the four
modes, ticked as chosen, and under a divider every **workflow setting**, one row each: the
gesture in a word or two (**Click empty**, **Right-click note**, **Shift right-drag**, **Alt
right-hold**, **Duplicate**, **Double-click empty**, **Double-click note**), its value dim at the
right in a word (Selects, Nothing, Off, Ctrl+D …) and its choices one level down, so a choice is
changed and tried at once; the row's tooltip says what the setting does, and its accessible label
is the setting's full name and value ("Double-click on a note: Deletes it"). Under another
divider, **Allow stacked notes**. The settings and their choices:

| Setting | Choices | Select-first | Draw-first | Mouse-first |
|---|---|---|---|---|
| **Click on empty grid** (Select tool) | Clears the selection, Draws a note | Clears | Clears | Draws |
| **Right click on a note** | Does nothing, Deletes in Draw and Paint, Deletes in every tool | Nothing | Draw and Paint | Every tool |
| **Shift+right drag** | Does nothing, Splits notes | Nothing | Nothing | Splits |
| **Alt+right button** | Does nothing, Plays from the point | Nothing | Nothing | Plays |
| **Duplicate key** | Ctrl+D, Ctrl+B | Ctrl+D | Ctrl+B | Ctrl+D |
| **Double-click on empty grid** (Select tool) | Adds a note, Does nothing | Adds | Adds | Adds |
| **Double-click on a note** (Select tool) | Deletes it, Does nothing | Deletes | Deletes | Deletes |

- Choosing a preset fills in every setting with its column. Changing one setting, in the menu or
  in Settings › Keys › Mouse and key behavior (one row per setting), makes the mode **Custom**, with the
  other settings kept as they were. Choosing **Custom** itself changes no setting, so a preset's
  column can be the start of a mix. A Custom mix that happens to equal a preset's column stays
  Custom until the preset is chosen.
- **Duplicate key** binds the key: Ctrl+B moves the browser's key to Ctrl+Shift+B, Ctrl+D gives
  the browser Ctrl+B back. The key can still be changed in the Shortcuts list; the setting then
  reads Ctrl+B only while the duplicate action is bound to Ctrl+B.
- The mode and every setting are kept in `keymap.json` with the keys: `"preset"` names the mode
  (`"Custom"` included) and each setting has its own entry, `"workflowEmptyClick"` (`"selects"`,
  `"draws"`), `"workflowRightClick"` (`"nothing"`, `"drawAndPaint"`, `"everyTool"`),
  `"workflowShiftRight"` and `"workflowAltRight"` (`"nothing"`, `"on"`), `"workflowDuplicate"`
  (`"Ctrl+D"`, `"Ctrl+B"`), `"workflowDoubleClickEmpty"` (`"adds"`, `"nothing"`) and
  `"workflowDoubleClickNote"` (`"deletes"`, `"nothing"`). The four `"mouse*"` entries of earlier
  files are still written and read (› Keymap presets below). A setting the file leaves out is the
  preset's; a value that is not one of its choices is ignored with a warning in the status bar. A
  file whose settings are not the ones its preset fills in (an earlier file with a mouse switch
  turned off by hand) opens as **Custom** with those settings.
- Changing the mode or a setting is window state, saved with the keymap: it is not a command, not
  part of the project and not an undo step, and it never changes the notes or the selection.

## Keymap presets

**Built ([#443](https://github.com/suhina-daw/suhina-daw/issues/443), Mouse-first
[#460](https://github.com/suhina-daw/suhina-daw/issues/460)).** A preset is a workflow mode
(› Workflow modes, which gives each preset's settings); this section is about the keys and the
file.

- Choosing a preset sets the defaults of the keys it names (the duplicate key); every other key
  keeps what it has, and single keys can still be changed afterwards (› Settings in
  [`docs/shortcuts.md`](../shortcuts.md)). Choosing a preset twice sets them again, so a key that
  was changed by hand comes back to the preset's.
- The choice is saved in `keymap.json` under `"preset"`, and read back when the file is read. A
  file without it is **Select-first**; **Custom** is read and written too. A `"preset"` naming
  something else is ignored: the keymap is Select-first and the window says so in the status bar,
  so a hand-edited file never leaves Suhina with no keys.
- Files from before the workflow settings kept four switches, `"mouseLeftDraws"`,
  `"mouseRightDeletes"`, `"mouseShiftRightSplits"` and `"mouseAltRightPlays"` (`true` or `false`).
  They are still written and read, as *Click on empty grid*, *Right click on a note* (every tool),
  *Shift+right drag* and *Alt+right button*; a file without them takes Select-first's, and a
  value that is not a boolean is ignored with a warning.
- The preset names describe the habit they suit; they are not the name of anything else.

## MPE

**Built ([#930](https://github.com/suhina-daw/suhina-daw/issues/930)):** the toolbar's Rows group
has an **MPE** toggle (`piano-tool#piano-mpe`, `[checked]` while on); **Show MPE** / **Hide MPE**
in the right-click menu does the same where a narrow toolbar hides it. While it is on, the notes'
own curves ([ADR 0039](../decisions/0039-per-note-expression.md) › 6,
[MPE spec](mpe.md#note-curves-and-editing)) are shown and edited.

### Showing the curves

- **Pitch** is drawn over the grid: from the note's start at its first value, through its points,
  held to the note's end, its height the key it bends to (between the rows either side of it while
  the rows are folded). The selected notes' curves are bright, drawn in the strong text color over
  an edge of the grid's own, with a handle on every point and the name of the key the bend ends
  on. Every other note's curve shows faintly, brighter while the pointer is over the note or its
  curve. A note without a curve draws nothing.
- **Expression lanes** below the notes: **Velocity**, **Release** (release velocity),
  **Pressure** and **Slide** (timbre), each with a toggle in the column at the lane's left. The
  lanes shown share the room below the notes from the top in that order; the lane edge still makes
  the room taller or shorter. Velocity and Pressure and Slide are on when MPE is turned on, Release
  is off. With MPE off the room holds the velocity lane alone, as before.
- While the pointer is over a point, or a point is dragged or added, its value is shown beside it:
  a pitch in semitones with its sign and two decimals (`+4.00 st`), a lane value from 0 to 127.

### Bent notes

**Settings › Clip editor › MPE › Pitch bends drawn as** chooses how a note with a pitch curve is
drawn: **Bent notes** (the default) or **Lines** (as above); **Bent note thickness** how much of a
row the band takes: Thin (30 %), Medium (50 %, the default) or Full row. The right-click menu has the same
choice while MPE is on (**Draw bends as lines** / **Draw bends as bent notes**). The curve is the
same either way: the two are two ways of working on it.

- **Drawn:** the note is a band along its pitch curve, its thickness's share of a row but
  no more than 8 points at Medium (Thin and Full row in proportion), so a bend and its LFO stay
  readable on rows zoomed tall, in the
  note's own fill (selected, muted and faded as a note is), with its name at its start. The
  row it starts in stays faint behind it, so the pitch the bend starts from is seen. While
  MPE is on, a note without a bend is a straight band of the same thickness along the middle of its
  row, its row faint behind it, so the notes being shaped are drawn alike; with MPE off it fills its
  row, as notes do. Zoomed so far
  out that a cycle of a kept LFO's wave would be narrower than 24 points (and than four bands),
  the wave is drawn that wide: as deep, with its fade in and out and its delay, only slower, so
  it reads as the wave it is seen as zoomed in (lanes too). Its speed is the LFO's own when it
  plays. A note keeping a pitch LFO shows the middle its wave swings around, its curve
  without the LFO, as a dashed green line over the wave, edged in the window's background so it
  shows on the note (`piano-pitch-center`). Where a
  selected note's bend ends off its own key, a short green bar at that pitch, left of the key's
  name on the key column, marks it. This holds
  with MPE off too; with MPE on, the thin pitch line is not drawn over a bent note.
- **Pressed as the note:** a press on the band, or on the faint row behind it, is a press on the
  note: it selects it, a drag moves the note with its bend, a drag of its first or last 5 points
  resizes it, the erase and mute tools act on it, and the right-click menu is the note's.
- **Its points:** with MPE on and the note selected, its points are handles on the band, edited
  as in › Editing points, and a double-click on the band adds a point at the pitch under the
  pointer. A click on the band selects the note and adds nothing.
- **Its bends:** each segment that rises or falls has a diamond handle in its middle
  (`Bend curve`). Press the diamond and drag up or down to curve the bend. The drag can leave
  the diamond at once. Shift and a drag moves the segment. A double-click makes it straight again.

### Editing points

Points are edited on the selected notes' curves. A press on another note selects it as usual.
When the button is released, the curve and its handles stay where the drag left them.
Points follow the piano roll's grid (when it snaps) and, for pitch, whole semitones; a lane's
values go in steps of 1 of 127. **Alt** frees both: a point goes exactly where the pointer is. A
dense curve (an LFO's) shows its handles thinned out, at least 9 points apart, besides the first,
the last, the one under the pointer and the selected ones.

- A **click on a curve's line** adds a point there, on the line, at the value the line has there
  (Lines; a bent note's band is the note, › Bent notes).
- A **double-click** on the empty grid or on a selected note, within the time of a selected note,
  adds a point to the selected note whose row is nearest, at the pitch under the pointer. In a lane,
  a double-click in a selected note's time adds a point at the value under the pointer. A curve's
  first point after the note's start also gets one at its start at the neutral value (the note's
  own pitch, no pressure, the middle of slide), so the change starts from the note.
- A **click on a point** removes that point alone, also when the points left are all at the
  neutral value; the curve goes with its last point.
- **Dragging a point** moves it. Dragged past a neighbour, on either side, the neighbour goes; dragged
  back before the button is released, the neighbour is there again. **Shift** keeps
  the drag to the axis it first moved along, and a vertical drag with Shift moves a tenth as far,
  for fine values. A point taken up or down off a flat stretch (the point before it has its value)
  gets a hold point a grid step before it at the value it had, so the bend is local and a grid step
  long, not a slope from the point before; **Alt** (points free of the grid) leaves the hold out. Of
  points close together a press takes the one nearest it, and a point on the grid's left edge
  is the point's, not the keys'.
- **A drag on a line** starts on the visible line, including an arc already shaped and the wave of
  a kept LFO (and, for pitch, the dashed middle it swings around). It curves
  the segment as an automation segment's does: up bulges it toward
  higher values, down toward lower ones. **Alt and a double-click on a line** makes it straight
  again. A flat segment does not curve.
- **Shift and a drag on a line** moves the segment up or down: both its points by the same amount.
- **Shift and a click on a point** adds it to the selected points or takes it out; **Ctrl+A**
  (Cmd+A) while MPE is on and one note is selected selects every point of the curve last edited
  (pitch unless a lane was). Dragging a selected point moves every selected point by the same
  time and value, each kept inside the note and its range.
- **Ctrl and a vertical drag in a lane** (Cmd on macOS) scales the pressure or slide curves of the
  selected notes together, each value multiplied by the same factor, kept from 0 to 1.
- **Right-click on a point**: **Edit value…** sets it from the keyboard (semitones, or 0 to 127),
  **Delete point**. **Right-click on a selected note or its curve**: **Clear expression** removes
  every curve of the selected notes.

### Drawing

With the **Draw** tool and MPE on, a drag over a selected note's time draws its pitch freehand:
one point where the pointer is, at most one every 1/64 beat, replacing the points the stroke passes
over. In a lane it draws that lane's curve. Alt draws steps as wide as the grid.

### Commands

Each edit is one command and one undo step: `note.setExpression` replaces one curve of one note
(each point `[offset, value]` or `[offset, value, curvature]`); `note.clearExpression` removes
every curve of `notes`; `note.scaleExpression` multiplies one kind's values in `notes` by
`factor`, each kept in its range (not pitch); `note.setReleaseVelocity` sets release velocity
(`notes` with `velocity`, 1 to 127, or `velocities`, one per note).

**Later ([#930](https://github.com/suhina-daw/suhina-daw/issues/930)):** keyboard and
accessibility paths to the points; built-in instruments playing saved curves
([#928](https://github.com/suhina-daw/suhina-daw/issues/928)).

## Commands

Every edit is a command (AGENTS.md rule 6), so the piano roll, the CLI and MCP make the same
edits. A command names a clip by `clip`, its id from `project.clips` or `project.launcher`, which
stays the same when the clip or the clips around it move
([ADR 0025](../decisions/0025-object-identity.md)); the piano roll names the clip it shows that
way. The older form, `track` with `index` (an arrangement clip's place on its track) or `scene`
(the clip in the track's slot of that scene, from 0, or `{"id": n}` with the scene's id), still
works and is deprecated, except that a slot's clip may still be named by its `scene`. The clip must be a MIDI clip: an audio clip, an
empty slot or a clip that does not exist is an error. Notes are named by their **index** in the clip's notes, as `note.list` returns them, or
by their **id**, `{"id": n}`, which names a note wherever it is now, after another writer has
added, deleted or moved notes (#1182; [ADR 0025](../decisions/0025-object-identity.md) › Decided
since). The two can be mixed in one list. Edits keep the order (`note.add` appends, `note.delete`
removes and the later notes move up), so the indices of notes an edit did not delete stay valid;
a note changed or moved keeps its id, and a note an edit makes (added, pasted, duplicated, a
split's second half) is a new one, whose id the result gives as `ids`. Ids live while the project
is open: the file holds none, and a project opened again has new ones. Each command is one undo
step and changes nothing when it fails.

The piano roll keeps its selection on the notes it was on: when another writer (an agent, a
script, undo) adds or deletes notes before them, the selection moves with them, and a selected
note another writer deletes leaves it.

| Command | Params | Does |
|---|---|---|
| `note.list` | `clip` (or `track` with `index` or `scene`) | The clip's notes: index, id, time, length, key, velocity (1 to 127) |
| `note.add` | clip, `notes`: a list of `{time, length, key, velocity?}`, `replace?` | Adds notes (velocity 100 when left out); returns their indices and ids |
| `note.delete` | clip, `notes`: a list of indices or `{"id": n}` | Deletes them; returns their indices and ids |
| `note.move` | clip, `notes`, `beats?`, `semitones?` or `keys?`, `replace?` | Moves them in time and in pitch (`keys`: the key each note goes to, one per entry of `notes`); returns their indices and ids. With `replace: true` here and on the commands marked so, when the command changes a note, the notes it places overlap no other note of their key afterwards: a note covered whole is removed, one covered in part is cut back, and the result lists the removed notes as `replaced`, by their indices before the command |
| `note.resize` | clip, `notes`, `length?`, `by?`, `startBy?` or `lengths?`, `replace?` | Sets their length, changes it by `by` beats, moves each start by `startBy` beats and keeps each end (the left edge), or sets one length per entry of `notes`; one of the four |
| `note.setVelocity` | clip, `notes`, `velocity?`, `by?` or `velocities?` | Sets their velocity, changes it by `by` (each kept within 1 to 127), or gives each note its own: `velocities` is one value, 1 to 127, per entry of `notes`, in the same order (a repeated index takes its last); one of the three |
| `note.quantize` | clip, `notes?`, `grid`, `amount?`, `ends?`, `replace?` | Moves the starts (with `ends: true` the ends too) of the notes, or of every note when `notes` is left out, towards the nearest line of `grid` (as `launcher.setQuantization` takes it, such as `"1/16"` or `"1/8T"`; not `none`) by `amount` percent, 0 to 100 (default 100); returns the indices and how many moved |
| `clip.quantize` | `clip` (or the selected clip), `grid?`, `amount?`, `ends?` | Every note of one clip through `note.quantize`: the grid, amount and ends as the piano roll's defaults when left out (`1/16`, 100%, starts only), and its notes replace as the default `replace` does. The Launchkey's Quantise button runs it |
| `note.setMuted` | clip, `notes`, `muted?` | Mutes them (`muted: true`) or unmutes them (`false`); with `muted` left out each note is flipped. Returns the indices and their state |
| `note.humanize` | clip, `notes?`, `time?`, `velocity?`, `seed?` | Moves each note's start by up to `time` beats (0 to 1, default 0.02) and its velocity by up to `velocity` MIDI steps (0 to 127, default 8), each a fresh random draw; `seed` makes the same call repeatable; returns the indices |
| `note.fitToScale` | clip, `notes?`, `root?`, `scale?` | Moves each note to the nearest key of `scale` (`major`, `minor`, `harmonicMinor`, `melodicMinor`, `dorian`, `phrygian`, `lydian`, `mixolydian`, `locrian`, `majorPentatonic`, `minorPentatonic`, `blues`; default `major`) over `root` (a key name such as `"C"`, `"F#"`, or 0 to 11; default `"C"`); with neither `root` nor `scale`, the clip's own scale when it has one; a tie goes to the lower key; returns the indices and how many moved |
| `note.invert` | clip, `notes?` | Mirrors the keys around the middle of the range the notes cover: each key becomes the lowest key plus the highest minus itself, so those two swap and every key stays in the range; returns the indices |
| `note.reverse` | clip, `notes?` | Turns the notes round in time inside their own span (the earliest start to the latest end): each note's start becomes `span start + span end − its end`, its length unchanged; returns the indices |
| `note.legato` | clip, `notes?`, `until?`, `replace?` | Makes each note last until the next of the notes it acts on starts, on any key; when nothing follows, until the beat `until` if that is after its start, or else it stays as it is; notes that start together end together; never shorter than a hundredth of a beat; returns the indices and how many changed |
| `note.stretch` | clip, `notes?`, `factor` | Stretches the notes in time about the earliest of their starts (`0.01` to `100`): starts and lengths are multiplied, the first start unchanged. `2` is the **×2** button, `0.5` the **÷2** one; returns the indices |
| `note.randomizeVelocity` | clip, `notes?`, `amount?`, `seed?` | Moves each velocity by up to `amount` MIDI steps (0 to 127, default 16), each kept within 1 to 127; `seed` makes the same call repeatable; returns the indices |
| `note.rampVelocity` | clip, `notes?`, `from`, `to` | Sets the velocities from `from` to `to` (1 to 127) across the notes in time order, evenly spaced; one note takes `to`; returns the indices |
| `note.copy` | clip, `notes` | Copies them to the note clipboard; changes nothing and is no undo step |
| `note.cut` | clip, `notes` | Copies them and deletes them |
| `note.paste` | clip, `time?`, `replace?` | Adds the copied notes, the first at `time` (default: right after the copied notes); returns their indices and ids |
| `note.duplicate` | clip, `notes`, `beats?`, `semitones?` or `keys?`, `replace?` | Adds a copy right after the notes' end; with `beats` or `semitones`, that far from the notes instead (`keys`: the key each copy goes to, one per entry of `notes`, as a copy through folded rows) (a copy made by dragging; the copies keep length, velocity and mute). Returns the copies' indices and ids |
| `note.makeRoom` | clip, `notes` | Makes room under the named notes as `replace` does (a note of their key covered whole goes, one partly covered is cut); a named note no longer in the clip is left out; returns the removed notes as `replaced`. The piano roll sends it when notes edited while selected are let go |
| `note.split` | clip, `notes`, `at`, `times` or `ats`, `keepLonger?` | Splits each named note that spans the beat `at` (or its own entry of `times`, one per entry of `notes`) into two there; with `ats` each note is cut at every one of those beats it spans (not with `keepLonger`); a note that starts or ends at its beat is left alone; the first half keeps the note's id; returns the indices and ids of the second halves. With `keepLonger` each note keeps only its longer piece (the first when they are as long), in its place, and `trimmed` lists them |
| `clip.scale` | clip | The clip's scale, `{ "root": "D", "mode": "dorian" }` or `null`, and the project's `default_scale` the same way; changes nothing |
| `clip.setScale` | clip, `root?`, `mode?`, `off?` | Sets the clip's scale: `root` (a key name such as `"C"`, `"F#"` or `"Bb"`, or 0 to 11) and `mode` (one of the names `note.fitToScale` takes as `scale`), the one left out kept from the scale the clip has (C, major when it has none); `off: true` clears it, and is an error with `root` or `mode`; one of them is needed. A content other clips play is copied for this clip first (› Scale and key). Returns the scale and whether it changed; the same scale again changes nothing and is no undo step |
| `project.setDefaultScale` | `root?`, `mode?`, `off?` | The same for the scale new MIDI clips take; clips that exist keep theirs |
| `clip.setLoop` | clip, `loop?`, `start?`, `end?` | With `loop` alone: `true` turns the loop on (keeping the loop the clip has, else from 0 over its length), `false` off. With `start` and `end` (content beats, end after start), sets the loop and turns it on; while the clip loops, one of them alone moves that end. `loop: false` with `start` or `end` is an error. Any clip, MIDI or audio |
| `clip.setLength` | clip, `length` | How long the clip plays, in beats (above 0, at most 120 000). An arrangement clip keeps its start and may not run into the next clip on its lane (the nearest that starts after it); fades are shortened to fit. Any clip |
| `clip.double` | clip | Doubles a MIDI clip's content in one undo step: its length, a whole-clip loop extended to the new length (the loop start stays), and every note again in the second half, shifted by the old length. A note whose copy would pass 120 000 beats, a clip that would hold more than 100 000 notes, a loop whose end is not the clip's content end, and an arrangement clip that would run into the next are refused before anything changes. A clip that does not loop keeps playing once, now twice as long. The Launchkey's Function + Pad Up runs it |
| `clip.setStart` | clip, `offset` | The start marker, in content beats (0 to 120 000). A clip that does not loop keeps its end marker, so its length changes by as much (and an arrangement clip may not run into the next clip); a looping clip keeps its length, and the marker must be before the loop's end. Any clip |
| `preview.noteOn` | `track`, `key` or `keys`, `velocity?`, `length?`, `add?` | Plays `key`, or the keys of `keys` together (1 to 128, each 0 to 127, counted once), through the track's instrument until `preview.noteOff`, or for `length` beats at the project's tempo (1/64 to 64); with `add: true` alongside the keys already sounding on the track, which go on, otherwise in their place (transport kind: the project and the undo history are untouched) |
| `preview.noteOff` | `track`, `key?` | Releases the preview note of `key` on that track, or every held preview note when `key` is left out |

Limits, so a hostile input cannot break the project or exhaust memory: time from 0 to 120 000 beats
(the engine's furthest start), length above 0 and at most 120 000 beats, keys 0 to 127, velocity 1
to 127 for a set value, at most 10 000 notes named or added in one command and 100 000 notes in a
clip. A move or resize that would take any note out of these limits fails as a whole; the piano
roll limits its drags beforehand so a drag never fails. A list of indices that repeats one counts
it once. `startBy` and a duplicate's `beats` are within ±120 000, `semitones` within ±127, and a
start that would land before 0, a length at or under 0, a key outside 0 to 127, or a `velocities`
list not as long as `notes` (or with a value outside 1 to 127) fails the whole command. A split names at most 10 000 notes and adds at most one note per named note, so it can
never grow a clip past the 100 000 notes it holds; `at` is a beat from 0 to 120 000. The
`clip.setLoop`, `clip.setLength`, `clip.double` and `clip.setStart` commands take a clip the same
way (`clip`, or `track` with `index` or `scene`); `clip.double` is MIDI only and the others take
MIDI or audio. They refuse a value that is not a finite number in its range, an end not after its
start, and a clip that does not exist; each is one undo step and changes nothing when it fails.

## Open

- **A looping clip shows no end marker** in the ruler, as built: its loop's end is where the
  content ends, and how long it plays is set on the arrangement (or with `clip.setLength`).
  Showing a second end marker for the arrangement length is the maintainer's call
  ([#353](https://github.com/suhina-daw/suhina-daw/issues/353)).
- **A longer clip never runs into the next one**, as built: `clip.setLength` and `clip.setStart`
  refuse a length that reaches past the next clip on the lane, and the ruler stops its drags
  there. Replacing or shortening the next clip, as a moved clip does (› Over other clips in
  [arrangement editing](arrangement-editing.md)), is the alternative; the maintainer decides
  ([#353](https://github.com/suhina-daw/suhina-daw/issues/353)).
- **Dragging the ruler down zooms in**, up zooms out, as built; the other direction is one sign
  ([#353](https://github.com/suhina-daw/suhina-daw/issues/353)).

- **Alt+wheel over a note:** today it zooms the key rows. Proposed: over a note it changes that
  note's velocity (every selected note when the note under the pointer is selected) and over the
  empty grid it keeps zooming the rows, as the Arrangement view's clip gain does. Not built: the
  maintainer decides ([#443](https://github.com/suhina-daw/suhina-daw/issues/443)).
- **The toolbar size default: Large (125 %), as built.** Normal (100 %) was considered, and the
  maintainer decides ([#460](https://github.com/suhina-daw/suhina-daw/issues/460)); changing it is
  one constant and the default in Settings, and an existing `settings.txt` keeps the value it
  stored.
- **Mute is the sixth tool**, after Slice, with the number key **6**. Another order (Mute before
  Slice) changes the labels of `pianoRoll.tool5` and `pianoRoll.tool6` and the icons; the
  maintainer decides ([#460](https://github.com/suhina-daw/suhina-daw/issues/460)).
- **Double-click on a note in Select deletes it** in every preset, as built before; making
  **Does nothing** the default for Mouse-first (whose right button deletes) is the maintainer's
  call ([#490](https://github.com/suhina-daw/suhina-daw/issues/490)).
- **The preset names** (**Select-first**, **Draw-first** and **Mouse-first**) describe the habit;
  the maintainer may
  rename them ([#443](https://github.com/suhina-daw/suhina-daw/issues/443),
  [#460](https://github.com/suhina-daw/suhina-daw/issues/460)).
- Envelopes and Expression tabs (per-note pitch bend, pressure, timbre; clip automation): a
  separate spec.
- Audio clip editor (sample view, warp markers): a separate spec.
- MIDI recording into a clip, overdub and step input: belongs to recording.
