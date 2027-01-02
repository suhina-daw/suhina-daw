---
description: Functional spec of the main window and the Launcher view: regions, clip slots, scenes, launch keys and their mapping mode, I/O, mixer, browser
read_when: Launcher view, main window layout, clip slot behaviour, scene launch, launch keys, mapping mode, Map button, Ctrl+M, mixer section, browser structure, device chain, plug-in Configure button
type: spec
status: draft
last_verified: 2026-12-26
covers:
  - crates/session/src/commands/surface.rs
  - crates/ui/src/session/session_view.rs
  - crates/ui/src/session/mixer_strip.rs
  - crates/ui/src/session/mixer_io.rs
  - crates/ui/src/settings/view_settings.rs
  - crates/ui/tests/mixer_strip.rs
  - crates/ui/src/interaction/color_picker.rs
  - crates/ui/tests/track_color.rs
  - crates/ui/src/interaction/grid.rs
  - crates/ui/src/session/slot_launch.rs
  - crates/ui/src/session/launch_keys.rs
  - crates/ui/tests/launch_keys.rs
  - crates/ui/src/app.rs
  - crates/ui/src/kit/widgets.rs
  - crates/ui/src/detail/detail_view.rs
  - crates/ui/src/settings/keymap.rs
  - crates/ui/src/detail/follow_view.rs
  - crates/engine/src/cpu.rs
---

# UI: main window and Launcher view

Functional spec, written from using Live 12.4.6 (Suite, Windows) with a self-authored set. Only
structure and behaviour; colors, sizes and look come from [`docs/design/brief.md`](../design/brief.md).
Items marked **(to observe)** still need checking in Live.

## Window regions

Launcher and Arrangement remain separate views. Optional theme-owned Launcher density
sets track/return/scene widths and header/slot heights through `skin.session` and
canonical native CSS; omitted values preserve the default sizes below. Painting,
scrolling and clip/file drop targets share these dimensions. The existing mixer-height
divider remains independent. See [theme skins](theme-skins.md#launcher-density-and-meter-materials).
The existing knob/field preference applies to the Launcher pan face as well as compact
volume: a knob uses the same native pan input area and command. A narrow themed pan
area shows the dial alone; a wider one keeps the value beside it.
`pan { appearance: knob; }` or `field` can override that preference
as portable theme data in either view. `native` restores the global preference.

From top to bottom:

1. **Menu bar:** File, Edit, Create, View, Playback, Navigate, Options, Help. (Suhina has File,
   Edit, View, Projects, Options and Help so far; components.md lists what is built.)
2. **Control bar**, left to right:
   - external sync and tempo: sync toggle, tap tempo, tempo field, nudge, time signature
   - groove amount, metronome, global launch quantisation (the Arrangement view's grid is apart from it: [arrangement editing](arrangement-editing.md) › The grid). **Suhina:** the
     metronome's button, here and in the main strip, is held and dragged for its level: a
     slider opens above it, or below where there is no room above, and shows the level (−60 to
     +6 dB), which the drag moves from what it is, as far as the pointer goes on the slider
     (Shift: ten times finer); its right-click menu, in both
     places, picks the click's sound under **Sound** and a bar's first beat's under **Bar sound**,
     each in a submenu per family (the library's own folders among them), and where it plays
     under **Plays** ([metronome](metronome.md))
   - key and scale. **Suhina:** the **Scale** field, after the time signature, shows the active
     project's default scale (such as "C major", "F# blues" or *No scale*); a click opens the
     **Root** and **Mode** submenus and **No scale**. Each pick runs `project.setDefaultScale`,
     one undo step; new MIDI clips take it and control surfaces sync to it. Each project tab has
     its own.
   - transport: arrangement position, play, stop, record, overdub, automation arm, loop region
     start, punch, loop, loop length. **Suhina:** play starts from the play start marker, or
     from the selected Arrangement clip as Settings › Arrangement › Time and play › Play from says, and stop
     returns to it or stays, as Settings › Arrangement › Time and play › Stop says
     ([arrangement editing](arrangement-editing.md) › Play position)
   - **Suhina:** record, right of stop, records the armed tracks into the arrangement, and a
     Count-in menu right of the launch quantisation; an armed track's empty slots show a record
     button ([recording](recording.md) › In the window)
    - draw mode, computer-keyboard MIDI, MIDI and audio activity, sample rate, CPU load
      (**Suhina:** computer-keyboard MIDI is the button with a small piano right of the time signature,
      lit while two rows of letters play the armed tracks, with the octave of A beside the piano ("C3");
      Ctrl+K does the same (`view.computerKeyboard`, #944). The CPU load is built, left of the view switch; `launcher.state`
      reports it as `cpu`; the rest is not). Left of the CPU load, the program's RAM
      (its resident memory, in MB or GB), shown always; **Suhina:** the number adds
      the resident memory every plug-in host process reports to the engine once
      a second, so the readout is what Suhina and its hosts use together
    - view switches (Launcher / Arrangement). **Suhina:** the last control at the right end
      of the bar, with the CPU load and the RAM left of it. In a window too narrow for all
      of them the RAM, then the CPU load, is left out rather than overlap the position
      readout; the order stays
3. **Main area**, left to right:
   - **Browser** (collapsible, resizable width). Observed in Live: a search field; a sidebar of
     collections (user color tags), library categories and places (user folders); a results
     tree; tags and an item count below it. **Suhina's structure** (see the design brief):
     search with a shortcut; category filters as buttons (all, samples, MIDI, instruments,
     effects, presets, plug-ins); a sidebar of places only (Pinned, Recent, Folders, add folder);
     a file tree with expandable folders, type icons and length or duration; color tags as dots
     on rows; a preview strip with play, waveform, playhead, duration, BPM and key; tags and the
     selection count at the bottom. **Suhina:** how it behaves (places, search, preview,
     dragging into the project) is in [`browser.md`](browser.md).
   - **Groove pool** under the browser (collapsible).
   - **Launcher view** (or Arrangement view; Tab switches).
4. **Detail area width** (collapsible), across the full width: the selected track's device chain, or
   the selected clip's editor. **Suhina:** Settings › Devices › **Detail area width** puts it
   **Beside the browser** (the default: it starts right of the browser, which runs down to the
   status bar) or **Full width** (it spans the whole window, under the browser too, which ends
   above it); with the device chain stacked in a column beside the view the layout does not
   apply. A splitter above it sets its height; under the
   Arrangement view, while the piano roll shows a clip, the splitter pulls it all the way up
   ([clip editor](ui-clip-editor.md) › Pulled to the top).
5. **Info view** in the bottom left corner: help text for whatever is under the pointer.
6. **Status bar:** messages, the selected track's name and a mini overview.

Suhina keeps one 28 px [status bar](status-bar.md) and has no separate info view; where
this list and `docs/design/components.md` differ, components.md describes Suhina.

## Launcher view

A theme can opt slot columns into state-keyed `track.body` SVG/PNG artwork
using `track-column { track-artwork: on; }`. The image stays
behind cells; empty slots retain the texture, with native stop marks and hover
feedback. Launch, selection, mapping and drop geometry are unchanged. Omission or
`off` retains native slot fills. See [theme skins](theme-skins.md).

A grid. **Columns are tracks** in project order, the FX tracks at the end ([their place](fx-tracks.md)) after a gap,
then the main track at the far right. **Rows are scenes.** The main track's column holds the scene
launch buttons, numbered from 1; an extra empty area below the last scene accepts drops to
create a new scene or track.

The wheel scrolls the view (Shift and the wheel, or a sideways swipe, along the tracks).
Holding the middle mouse button over the slots, the headers or the mixer moves the view with
the pointer both ways, as in the Arrangement, with a grabbing cursor; nothing under it is
clicked, launched or selected (#920).

### Track header

**Suhina:** the whole header is the track color, with the name in a text color that reads on
it, so tracks are told apart at a glance; the channel strip under the column carries the same
color (Mixer › the channel strip), and the Arrangement headers have it as a band down their edge
(Track color below). Clicking selects the
track; dragging a selected header moves the selected roots together in project order. The
middle half of a group or folder header accepts them inside, whether open or folded, with an
outline; its outer quarters mean before/after and show an insertion line. Ordinary headers
use two halves ([arrangement editing](arrangement-editing.md) › Audio group nesting); right-clicking opens its menu (rename, color, group, ungroup, move into group, move out
of group, **Insert audio track** and **Insert MIDI track** after it, **Insert FX track**,
delete). The track's channel strip and a return's column, which has no slots, open the same menu
on a right-click and select the track on a click. A track inside groups has its name stepped in 4 px per level; a group's name
follows a fold arrow, and a folded group hides the columns of the tracks inside it.
The disclosure button uses the title strip's full height; hover reveals its surface and
keyboard focus outlines it. Its small glyph stays fixed, and the tooltip also describes
double-clicking the header. Double-clicking a group or folder header toggles its fold state.
Empty source containers disappear after a move, with the conditional group-processing
confirmation described in [Audio group nesting](arrangement-editing.md#audio-group-nesting).
An ordinary track header
double-click selects the track and shows its devices in the detail area, opening the detail
area if it was hidden ([clip editor](ui-clip-editor.md) › Where it opens); renaming stays in the
menu.
Dropping a device or file from the browser on the empty area right of the last track creates a
new track; the area also has **+ MIDI track**, **+ Audio track** and **+ Return track** buttons
(the view scrolls far enough past the last track for them to keep their width however many
tracks there are), and a right-click there offers the three inserts ([browser](browser.md) ›
Files). A file dropped on a slot or below the stop row becomes a clip in that slot (scenes are
added below when needed); a device dropped on a column joins the track's chain. Samples and MIDI
files dragged from the system's file manager land the same way ([browser](browser.md) › Files
from the system).

The column header shows the track type before its name: a miniature keyboard for MIDI, a waveform for audio, and both for mixed-content tracks. This remains visible when the mixer is collapsed. Groups retain their fold arrow and returns do not receive a MIDI/audio marker. The marker is read-only; clicking or dragging the header still selects or moves the track.

### Clip slots

Each cell is a slot for one clip.

| Slot state | Shows | Click |
|---|---|---|
| Empty, with stop button | stop control | stops the track at the next quantisation point |
| Empty, without stop button | nothing; **Suhina:** a double-click creates an empty clip of the track's kind (`clip.create`) | nothing (**Suhina:** selects it) |
| Clip, stopped | a play triangle in the track color, clip name, launch control | on the launch control: launches the clip (**Suhina:** and selects it); on the name: selects it |
| Clip, queued | launch control in a pending (blinking) state until the quantisation point | as stopped |
| Clip, playing | a stop square in the track color, progress through the clip | on the launch control: **Suhina:** a trigger clip (one that listens for no release) stops at the next quantisation point; a gate, toggle or repeat clip relaunches, its release keeps its own meaning; on the name: selects it |
| Clip, recording | recording state | |

**Launching and selecting** (public manual, Launcher view › clips and launch settings). A clip's
launch control is at the left edge of its slot; the rest of the slot, its name, selects the clip
without launching it. A selected clip shows in the detail area. Launching a clip with its launch
control also selects it, unless the user turns that off (a launch setting, on by default); with it
off, launching leaves the selection and the detail area as they were. With a clip selected, Enter
launches it and the arrow keys move the selection to the slot above, below, or in the next track.
Shift-click and Ctrl-click add clips to the selection.

**Suhina:** the launch control is the slot's mark and the padding around it (the first 18 px);
the name selects. Selecting a clip selects its track too, and selecting a track by its header ends
the clip's selection. The selected slot is drawn like a selected arrangement clip: filled with the selection color,
its own color down its leading edge ([arrangement editing](arrangement-editing.md#selection-color)).
A selected track's header takes the same color, and its whole column a light tint of it. The setting is
Settings › Launcher and mixer › **Select on launch** (On by default, saved as
`select_on_launch`). Enter is the action `selection.launch`; the arrows are `selection.up`,
`selection.down`, `selection.left` and `selection.right` (all rebindable,
[shortcuts](../shortcuts.md)); left and right move to the next track with clip slots (groups and
return tracks are skipped) and keep the scene, up and down stay in the track. With no slot
selected and a track picked they are [its volume and pan](arrangement-editing.md#the-arrow-keys-on-a-track).

**Several slots** (#1317). Ctrl-click (Cmd) adds a slot to the selection or takes it out,
Shift-click selects the rectangle from the slot clicked before it to the clicked one, across the
tracks as the view shows them and down the scenes, and a drag that starts on an empty slot draws
such a rectangle. Its columns, and the places a block moves or pastes by, are the tracks' columns
the view shows: a group's own column is never in it, nor a track folded away in a group (the
commands take the view's order as `columns`). Empty slots inside it are part of it, so the block keeps its shape; Escape lets
go of them. The selected slots are drawn as the one selected slot is, and the detail area shows
the slot clicked last. A press on one of them keeps them all, so a drag from a selected clip
carries the whole block, drawn while carried as shadows (each clip faded in its color, with its name) in the slots it would land in: dropped, it moves so the clip carried lands where it was dropped, the
others keeping their places, and replaces the clips there; with Ctrl (Cmd) held it is copied
(`clip.moveSlot` with `slots`, and `copy`, one undo step). A block that would go past the last
track or scene, or put a clip on a track that cannot play it, is refused with a message and
nothing moves. Ctrl+C copies the selected slots' clips with their places in the block
(`clip.copy` with `slots`), Ctrl+V pastes the block with its top-left on the selected slot,
replacing the clips it covers (`clip.paste`), Ctrl+X copies and deletes them, Ctrl+D copies the
block right below itself, and Delete deletes them (`clip.delete` with `slots`), each in one undo
step.

**Suhina:** a clip's launch control launches when the mouse button goes down on it, not when the
click ends, and going up is the release a clip in gate or repeat mode listens for
([clip launching](clip-launching.md#launch-settings)). Right-clicking a clip opens the slot's menu
with its launch settings under it: **Launch mode** (Trigger, Gate, Toggle, Repeat), **Launch
quantisation** (Global, None, 8 bars … 1/32) and **Legato**, each an undoable edit.

Double-clicking an empty slot (with or without a stop button) on a track that holds clips makes an
empty clip of the track's kind there — MIDI on a notes track, an "Audio clip" with no file yet on
one that plays audio (**Suhina:** while Settings › Arrangement › **Double-click makes a clip** is On,
the default; Off, the double-click does nothing, and the Arrangement's lanes follow the same
setting), one bar long and looping (`clip.create`, one undo step; [arrangement editing](arrangement-editing.md)
› Making an empty clip), and selects it, so the detail area shows it; a first click on a slot with
a stop button still stops the track. Groups and returns do nothing on a double-click. Editing the
notes of a MIDI clip waits for the piano roll (#200); the empty audio clip plays silence until a
sample lands on its slot. Double-clicking a clip opens it. Dropping a file or clip on a slot puts
the clip there; on an empty audio track the track takes the clip's name **(observed in the corpus)**.

Below the last scene each track has a **stop all clips** button for that track, and the main
column has **stop all clips** for the whole set, and under it **+ Scene**, which adds an empty
scene after the last one (`scene.insert`): the way to a first scene too, when a project has none
(an imported one) and so no scene's menu to insert one from. The new row gives every track an
empty slot, a track that had no column in the launcher included.

**Suhina:** a click on a track's slot also selects it (a group's slots only launch; with
**Select on launch** off, a click on an occupied slot's launch control launches without selecting),
and selecting a slot, empty or not, selects its track too, so the detail area shows that track and
auto-arm (Settings › MIDI) arms it (#834). A right-click selects it and opens its menu: on a
clip, first the color palette, **More colors** and **Track color**, as an arrangement clip's menu
has them (`clip.setColorMany` and `clip.setColor` with the clip's id, one undo step;
[Track colors](color-picker.md)), then **Copy**, which copies its clip (`clip.copy {track,
scene}`), **Paste** puts the copied clip in it (`clip.paste {track, scene}`), greyed out while
nothing has been copied, and **Delete** takes its clip off, MIDI or audio (`clip.delete {track,
scene}`, one undo step), greyed out on an empty slot (#842). Ctrl+C and Ctrl+V do the same on the selected slot
([shortcuts](../shortcuts.md)); Ctrl+X and Ctrl+D act on arrangement clips only and say so in the
Launcher view. **Suhina:** the Delete key (or Backspace) takes a selected slot's clip off its
slot (`clip.delete` with the slot's track and scene); one undo puts it back, and the detail area
falls back to the track's devices.

### Between the views

The window shows one view at a time, so a clip goes from the Arrangement view to a slot, or from
a slot to the arrangement, in two ways. **Suhina** decisions, our own design:

- **Copy and paste.** Copy an arrangement clip (Ctrl+C, or Copy in its right-click menu), switch
  with Tab, select a slot and paste (Ctrl+V, or Paste in the slot's menu). The other way, copy a
  slot's clip, switch, select a clip or a track and paste: it lands as an arrangement paste does
  ([arrangement editing](arrangement-editing.md) › Copy, cut and paste).
- **Dragging.** While a clip is dragged, holding it over the other view's name in the control bar
  for half a second switches the view, and the drag goes on there: let go over a slot and the clip
  is copied into it; over a track's lane and it is copied there, at the beat under the pointer on
  the grid (Alt for free), stacking when the setting for its kind says so. **Suhina:** Tab does the
  same while a clip is dragged — or a press is held on it, before the pointer has moved — the view
  switches at once, and the drag goes on there as a carry (#1063). A press held on a slot's clip
  selects the slot at once, as the click will, and takes the focus off the tracks. A clip deleted
  while its press or drag is held carries nothing, an undo or redo lets a carry go, and so does
  switching projects, a clip's drag included. A slot's clip dragged to another slot in the
  Launcher view **moves** — the target's slot takes it and
  the source's empties; the two slots **swap** when the target has a clip, so nothing is lost
  (`clip.moveSlot`, one undo step). Ctrl (Cmd on macOS) held on the drop copies instead. A label
  beside the pointer says where it will go ("Move Fill to Drums, scene 5", "Swap Fill and Beat A
  in Drums, scene 5", "Copy …" with Ctrl); Escape, or letting go anywhere else (a
  header, the empty space, the clip's own slot), does nothing.
- **Always a copy.** A clip that crosses views is copied, never moved: the arrangement and the
  launcher are separate places, and the original stays where it was. The drop runs `clip.copy`
  from where the clip came from, then `clip.paste`, so the dropped clip is also the copied clip
  for Ctrl+V. The paste is one undo step.
- **What travels.** The clip's content (its own copy), gain, warping, loop, offset, length and
  fades. In a slot its start is 0; on the arrangement it starts where it was dropped.

### Scene launch (main track column)

One launch control per scene with its number or name. Launching a scene launches every clip in
its row and stops tracks whose slot in that row is empty with a stop button. Scenes can carry a
tempo and time signature that apply when launched. **Suhina:** while a row plays, its button
stops the row: every track whose slot in that row has a clip stops at the next quantisation
point (`scene.stop`); a track whose slot in the row is empty keeps playing.

**Suhina:** the launch button shows a play glyph at its left — the stop square while the row
plays — then the scene's name, its tempo and time signature when it has them (`Drop 128 3/4`),
with the number on the right. Right-clicking it opens the scene menu:
labeled fields for the name, tempo (BPM) and time signature (`3/4`). Empty tempo and meter
fields show **No change**. The labels stay visible while editing. Each field is
applied with Enter. The commands below are **Insert scene below**, **Duplicate scene** and **Delete scene**
(greyed out for the only scene). Every entry is a `scene.*` command, undone with Ctrl+Z. The
control bar shows the time signature playing, and its position counts bars in it; a launched
scene can change it. Dragging or typing into the control bar's time signature changes the project's
([tempo map](tempo-map.md#editing-in-the-window)).

**Suhina: several scenes at once.** Ctrl+click (Cmd on macOS) on a scene's button selects the scene or
takes it out of the selection, and Shift+click selects the run from the scene clicked before; neither
launches. Selected scenes are outlined as selected slots are. Delete, or **Delete 3 scenes** in the
menu of one of them, deletes them all with the clips in their rows, in one undo step
(`scene.delete {scenes}`). One scene always stays: with every scene selected the menu's entry is
greyed out and the key says why. A plain click launches the scene as before and clears the
selection, and so do Escape and selecting a slot or a track.

### Control surfaces

A surface program reports the part of the Launcher it shows with `surface.setWindow`: its first
track and scene, and the tracks and scenes it has room for. Its track numbers count Launcher
columns, so the outline follows the tracks by identity through a reordered list, a presentation
folder, or a folded group. The view outlines those visible slots with a 2 px `control-surface`
line, colored by the surface's place among the surfaces: red for the first, yellow for the
second, blue for the third, green for the fourth, pink for the fifth and orange for the sixth,
repeating after the sixth. Each color is a base-sheet variable (`--control-surface-1` to
`--control-surface-6`) or a `control-surface[kind]` rule, which a theme may change. The outline is
clipped to the tracks and scenes there are, so the APC40 MkII's 8×5 box follows its Bank Select
arrows and the Launchkey 61 MK4's 8×2 box follows its Pad Bank. A reordered track or presentation
folder between two of the window's columns breaks the outline into separate visible runs; it never
encloses a track the surface does not control. At most 16 surfaces report a window; a seventeenth
is refused. It is not saved and records no undo step. It draws nothing while a surface has not
reported a window, after the surface clears it with `surface.clearWindow` because its device left,
or when its program stops.
The Clip/Dev and Detail View actions queue for the window's next frame, at most eight at a
time; a further action is refused rather than silently lost.

### Launch keys

**Suhina:** a computer key or a MIDI note can launch a slot, a scene or a track's stop button
([clip launching](clip-launching.md#launching-from-keys-and-notes)), kept as one of the
project's controller mappings. This mode is the controller mappings' mapping mode
([MIDI mapping › Mapping mode](midi-mapping.md#mapping-mode)), which grows to knobs and faders
when controllers are built; keys keep working as below.

- **Mapping mode.** **Map** at the right end of the title bar, after the view names, or
  Ctrl+M (`view.mappingMode`) turns it on and shows the Launcher view; **Map** is lit while
  it is on.
  Every slot (empty ones too), scene launch button and track stop button gets a tint, and a
  control with keys mapped to it shows them in small text at its right edge (`Q`, `Note 36`).
  A click picks a control (an outline) and launches nothing; clicking it again drops it.
- **Mapping a key.** With a control picked, the next key pressed without Ctrl, Alt, Shift or Cmd
  is mapped to it (`mapping.add`), one undo step; a key mapped elsewhere moves here.
  Delete or Backspace removes the picked control's keys (`mapping.remove`). Escape, Ctrl+M
  or **Map** again leaves the mode; so does showing the Arrangement view. With nothing picked,
  keys do what they always do.
- **Mapping a MIDI note.** With a control picked, the next note on from any MIDI input port is
  mapped to it the same way, and shows as `Note 36`, or `Ch 10 Note 36` off channel 1. While
  the mode is on, notes from the input ports map or do nothing: they do not play the armed
  tracks and a mapped pad does not launch.
- **Playing from pads.** Outside the mapping mode a mapped note on is the press and its note
  off the release, in either view and whether or not the window has the keyboard; the note
  does not play the armed tracks
  ([clip launching](clip-launching.md#launching-from-keys-and-notes) point 5).
- **Playing.** Outside the mapping mode a mapped key going down is the press (`clip.launch`,
  `scene.launch`, `track.stop`) and going up the release (`clip.release`, for a clip in gate or
  repeat mode). Holding a key down does not press it again.
- **Keys that are also shortcuts.** A mapped key wins over a shortcut on the same key while the
  Launcher view is shown, no text field has the keyboard and no dialog or Settings is open;
  anywhere else the shortcut works as before. A key pressed with Ctrl, Alt, Shift or Cmd is
  always a shortcut, so Ctrl+Z still undoes when Z is mapped.
- **Releases are never lost.** A key held when the window loses focus, or when one of the
  conditions above ends (a text field takes the keyboard, the Arrangement view is shown), is
  released then, so a gate clip does not play on.

### I/O section (below the grid, per track, toggleable)

- Audio tracks: the audio input's block on the track's strip, above the on/solo/cue/arm row:
  **Audio From** (the caption) with the source's dropdown — "No input", a channel, or a stereo
  pair of the audio input device that Settings › Audio chose, the same list the track menu
  shows — and the **Monitor** buttons **In / Auto / Off** with the one the project has lit.
  They show from the mixer height where the track's name and output rows appear in full
  ([components](../design/components.md) › Height steps). A pick is the same command the menu
  runs (`track.setAudioInput`, one undo step); clicking the monitor button that is already on
  runs nothing.
- **The I/O button** (*I/O*, at the right end of Main's strip top, lit while on) shows or hides
  an I/O section on every strip, under its name. Turning it on grows
  a lower mixer to 320 (`IO_MIXER_HEIGHT`: the whole section and a fader as long as at the
  default height), over the slots if need be but never over the header, and keeps the height it
  had; turning it off puts that height back. A height dragged or double-clicked on the mixer's
  top line while it shows stays when it is turned off. A mixer still too low for the whole
  section (a small window) shows it from the name row's height up (`IO_AT`); the section then
  scrolls (wheel or drag over it, every strip together) and the fader shrinks. The section takes
  the audio block's place while it shows. Settings keeps it on or off, and the height to go back
  to (`session_mixer_io`, `session_mixer_io_restore`). Every chooser in
  it is a drop-down whose list opens under the field; a tap opens it. Captions in capitals, top to bottom:
  - MIDI tracks: **MIDI From**: the port (*All ins*, each input port, a chosen port that is not
    there as *(not connected)*, *No input*), and under it the channel (*All channels*, Ch 1–16);
    **Monitor** In / Auto / Off (the track's MIDI monitoring, `track.setMidiInput`); **MIDI To**:
    *No output*, then *Tracks* (every other track that plays notes; one whose own MIDI To leads
    back here grayed; the track itself grayed, *this track*), then *Ports* (the output ports),
    and under it the channel. Picks run `track.setMidiInput` and `track.setMidiOutput`
    ([MIDI output](midi-output.md)), one undo step each. Another track as a MIDI source is not
    in the model yet.
  - Audio tracks: **Audio From** (the same source list as the block above), under it *Mono* or
    *Stereo*, read-only (part of the source's choice); **Monitor**; **Audio To** (*Main*, a
    group or a [bus](buses.md), `track.setOutput`), the field under it empty.
  - Group, bus and return tracks: **Audio To** only.
  - Main: **Out**, the audio device it plays out of, read-only (Settings › Audio chooses it).
- MIDI tracks without the I/O section: their MIDI From and MIDI To are in the track's menu and
  the Arrangement header's I/O row.
- Main: cue out and main out. A click on Main's header or strip selects it, and the detail area
  shows its devices; a double-click also opens a hidden detail area on them, as on a track's
  (#1800); a device or plug-in dropped on its column goes onto it (`device.add`,
  `device.addPlugin` with `track: "main"`), as on a track's. Its devices run over the whole mix
  and its volume comes after them (#687).

### Sends (toggleable)

One field for each send the track was given; none until one is added.

**Built:** sends form a horizontal row below the track on/solo/cue/arm buttons. Two
labelled fields fit side by side; further destinations continue to the right. Scrolling over
this row moves it horizontally without scrolling the Launcher grid or changing a send level.
The pre/post choice is in each field's right-click menu; a dot marks a pre-fader send.
Behaviour and commands: [sends and returns](sends-and-returns.md).

### Mixer (toggleable, resizable height)

Launcher strips and their name surfaces use the theme’s Track liquid coating, including returns;
Main uses the same coating over its neutral surface. Vertical faders have a dark unfilled rail,
a numbered dB scale from −∞ to +6 dB and a 20 × 26 px shaped handle, alongside wider stereo meters (14 px).
From left to right, the meter, scale and fader form one centered group.
Pan spans the strip width. Launcher columns retain their original widths; their sends form a
single horizontal row below the toggle buttons, with two fields visible and independent horizontal scrolling to further destinations. Sends show their return letter and dB value. Pan and sends share their drawing with Arrangement.
A dark index across the light handle marks the gain. The rail stays dark and unfilled.
The same fader and meter layout is used on tracks, returns and Main.

The same strips also appear under the timeline ([the Arrangement view's mixer](arrangement-mixer.md)).

Per track, top to bottom: pan, volume with numeric field and meter ([level
meters](level-meters.md)), track on/off (shows the
track number), solo, cue (headphones: the track is also heard on the cue output, headphones,
`track.setCue`; [spec](cue-output.md)), arm (MIDI and audio tracks). Pan and volume are dragged
up or down and double-clicked to reset; the change is heard while dragging, and one drag is one
undo step (`track.setPan`, `track.setVolume` with a `gesture`, ended on mouse up). The Arrangement view's track
headers work the same. **Solo:** while any track is soloed, only the
soloed tracks are heard, with the groups they play into, the tracks inside a soloed group, and
the return tracks (so effects stay audible); mute still wins. A click solos one track and ends
the other solos; with a modifier (Ctrl) it adds to them (`track.setSolo`, `exclusive`). **Arm:**
an armed track's instrument plays what the MIDI controllers play; a click arms one track and
disarms the others, Ctrl adds (`track.setArm`, `exclusive`; [ADR 0017](../decisions/0017-inputs-and-latency.md)).
A track that plays audio is armed to hear its audio input (`track.setAudioInput`, monitoring Auto). MIDI tracks without an instrument show no
volume, pan or sends, only the MIDI meter. The height of this section is a saved view setting
**(observed: `ViewStateSessionMixerVolumeSectionHeight`)**.

**Suhina: the channel strip.** Our own design. Each track, group and return column ends in a
vertical channel strip under its slots, and the strip shows more the taller the mixer is:

- **Resizing.** The line between the slots and the mixer is dragged up or down (the pointer shows
  a vertical resize); a double-click on it gives the default height back. The least height keeps
  the toggles and a compact volume; the mixer grows up to just under the stop buttons under the
  last scene (the slots stay in view), and always at least to its default height. With more than
  the 8 scenes a new project has it grows as far as with 8, so adding scenes never makes it lower:
  that many rows and the stop row stay in view, and the slots scroll. The height is kept in
  Settings (`session_mixer_height`) and is the same for every project.
- **Width.** Returns are as wide as the tracks. Settings › Launcher and mixer › **FX track
  width** (`return_width`) makes them narrower, down to 84 points, in both views. In the Launcher,
  where they stay in view at the right, many returns are narrower by themselves, down to 84 points,
  so they take no more than half the view from the tracks.
- **Selecting.** A click on a strip where it has no control selects its track. Beside the pan's
  knob in a tall strip is such a place: the knob alone is the pan's, and turning it leaves the
  selection as it is.
- **Always shown**, at every height: the track on button (showing the track number, or the
  return's letter, lit while the track is on; a muted track's has a red edge and a crossed-out
  speaker, unless a solo makes the track heard; an Arrangement header, gray while muted, has the
  speaker without the red), solo, cue, arm (on tracks that play notes or audio), and a volume control. At
  the least height the volume is a compact value across the strip, dragged up or down.
- **As it grows**, it adds in this order: a vertical **volume fader** with the track's level meter
  beside it and its dB value over it (the fader replaces the compact value); the full-width **pan** field
  with its value; the **send** fields; the track's **name** at the bottom; at the top the track's
  **output**; at the tallest heights a scrollable list of the track's **devices and
  plug-ins**; and on a track that plays audio the **input's block** above the on/solo/cue/arm
  row (Audio From and the monitor's In / Auto / Off buttons, [I/O](#io-section-below-the-grid-per-track-toggleable)).
  Shrinking drops them in the reverse
  order. Height the strip has beyond what its parts need goes to the fader, and once the device
  list shows, to the list after the fader is tall enough. Every strip reserves the same 26 px footer below the toggles when sends are shown, keeping faders and toggles aligned across tracks, returns and Main.
- **The fader** is dragged up or down (Shift for finer), and the wheel over it moves it a dB at
  a time; every frame of a drag is heard, and the drag is one undo step (`track.setVolume` with
  `tracks` and a `gesture`). It stops at the default
  volume on its way, and a double-click sets it there, as on the Arrangement headers
  ([default volume](arrangement-editing.md)).
- **The crossfader** sits in Main's toggle row beside the metronome: a horizontal A–B bar,
  dragged, wheeled or double-clicked back to center (`mixer.setCrossfader`, one gesture). Each
  track, group and return strip has an **A/B/off** button at the right of its pan row, shown while
  the track has a side or the pointer is on the pan; a click
  cycles the side (`track.setCrossfadeAssign`, one undo step). The blend and the group rule are
  in [the crossfader](crossfader.md).
- **The output** reads "→ Main" only for the main output; otherwise it names the actual
  destination channel, including imported routes into regular or return tracks and channels
  without a visible track. A muted destination is marked "(muted)". A click opens a menu
  of Main and the project's group tracks (a group does not list itself); picking one routes the
  track there (`track.setOutput`, one undo step). A route that would make a loop is refused with a
  message and changes nothing. The Arrangement view's track headers have the same dropdown.
  Choosing an input and monitoring here is planned with the I/O section.
- **The device list.** One row per device in chain order, its name dimmed while it is off; the
  wheel scrolls it when it holds more than fits. A click selects the track and shows its devices
  in the detail area, opening the detail area if it was hidden; the clicked row stays lit.
  A row dragged up or down its own list moves the device there (`device.move`), a line showing
  where it goes, and with Ctrl it is copied there (`device.moveMany` with `to` and `copy`), the
  copies picked; dragged onto another track it moves there, with Ctrl it is copied (one of several
  picked takes them all along, in their order, `device.moveMany`), and that track
  is selected with its chain shown, so the editor opened next is the moved or copied device's.
  They stay picked there, so the next key acts on them, and an undo or a redo keeps them picked
  wherever it puts them; a drag that is refused leaves them picked where they are.
  The **Inserts** heading dragged onto another track, or its strip, takes every device of the list
  there the same way: moved, or with Ctrl copied, in one undo step. Onto a track that plays no notes
  (an audio track, a bus, a group, an FX track or Main) only the effects go; the instrument and the
  MIDI effects stay, and the label beside the pointer counts the effects. With Ctrl over the
  strip's own list the effects are copied to the place under the pointer: a track holds one
  instrument. The heading's buttons are no part of the grip, and a press alone carries nothing.
  With **Insert numbers** on (Settings › Launcher and mixer, and the mixer's menu in the status bar;
  `mixer_insert_numbers`, off by default) each row, and each line of the heading's menu, has the
  device's place in the chain, from 1, before its name.
  Main's list behaves the same: its wheel, clicks, double-clicks and drags act on the main
  channel's devices (`track: "main"`), and Delete removes the picked ones (#683, #690).
- **A double-click on the strip** itself (its background or its name, not a fader, knob,
  button or device row) does the same for the whole track: it selects the track and shows its
  devices in the detail area, opening the detail area if it was hidden. A single click there
  selects the track alone.
- The main column shows the main output's meter where a track's meter stands.
- **The color band** down the strip's left edge, at every mixer height, is the track color;
  its name row is filled with it too. A click on the band opens the color palette (Track
  color).

The pan and the volume are dragged up or down, and the wheel over either changes it a step at a
time (1 dB, or 0.02 of pan; Shift is finer) instead of scrolling the view. With Settings ›
Launcher and mixer › **Mixer controls** on Knob, the volume is drawn as a knob beside the pan
knob, and its value stays beside them
([arrangement editing](arrangement-editing.md) › Volume, pan, mute and solo).

### Track color

**Suhina:** a track's color shows over an area large enough to tell tracks apart: the Launcher
column's header and the strip's name row are filled with it, the strip has a band down its left edge,
and an Arrangement header a band down its left edge, the header's full height. A muted track's
color is dimmed. Text drawn on the color is the light or the dark text color of the theme,
whichever stands out more from it.

The color is picked from one palette, Suhina's 24 track colors (the same in every theme,
which draws a track's color but never chooses it), wherever a color is
offered: a click on a track's color band (the strip's in the Launcher view, the header's in the
Arrangement) opens it as a popup, the track's right-click menu has it as before, and a color
tag's right-click menu in the browser has it before the free color choice. Picking a swatch runs
`track.setColor` with that color, one undo step, and closes the popup; picking the color the
track already has runs nothing. A color of any value (from an imported project, or set with
`track.setColor` from the CLI or MCP) shows as it is; the palette marks none of its swatches then.

The palette's **More colors** button and **F2** open the same non-modal color window,
with saved colors and precise controls. It stays open while the DAW
is used and edits the selected tracks live, one Undo step per drag or choice
([Track colors](color-picker.md)).

## Detail area: a selected clip

A selected clip in a slot shows its properties as an arrangement clip does
([components](../design/components.md) › Clip properties), with **Scene** (its number) in place
of Start: track, scene, length, loop, then gain, fade-in and fade-out for an audio clip
(`clip.setFades {track, scene, …}` sets them, [clip launching](clip-launching.md) › Clip fades)
or the note count for a MIDI clip; the track's device chain follows. A slot that is emptied, or a
track that is deleted, shows the track's devices or nothing. Editing the properties there is
planned.

## Detail area: follow action

**Suhina** (own design): a selected slot clip shows its follow action
([clip launching](clip-launching.md) › Follow actions) first in the detail area, in a column at
the left of a row or at the top of the stacked column, with the rest of the detail beside or
under it. Launching a clip on a track selects it; clicking a track's header selects the track
instead and hides the section (Ctrl-click adds a header to the selection or takes it out,
Shift-click takes the columns from the header selected last to this one, and both work on the
channel strip's background too: the same selection as
the Arrangement view's headers, which Delete, Ctrl+C, Ctrl+X, Ctrl+V, Ctrl+D and Ctrl+G act on;
the detail area shows the header clicked; #208); the Arrangement view shows only its own selection. Top to bottom:

| Control | What it does |
|---|---|
| **Follow action** title with an **On / Off** switch | turns the follow action on or off (`enabled`); off, the rest reads as inactive but can still be changed |
| **Time** | the follow time in bars.beats (bars.beats.sixteenths when it has a part of a beat), dragged up or down in sixteenths (Shift for finer), a double-click sets one bar; dimmed while linked |
| **Linked** switch | on: the follow time is the clip's length (`linked`) |
| **Action A** dropdown | nothing, stop, again, previous, next, first, last, any, other, or **Jump to scene N** for each scene |
| **Chance A** | 0 to 100, dragged; its share shows as a fill; a double-click sets 100 |
| **Action B**, **Chance B** | as A; a double-click sets chance B to 0 |

Every change runs `clip.setFollowAction` with only what changed, one undo step each. Typing a
time or a chance is planned, as for every value field.

## Detail area: device chain

Devices left to right in chain order. Each device has a header (on/off switch, name, fold,
options) and its controls. Instruments come first on MIDI tracks; effects follow. After the last
panel, a narrow **+** slot scrolls with the chain at the panels' height: a click opens quick add
for that track with devices only (instruments, effects, MIDI effects and presets, no samples or
MIDI files: [browser](browser.md) › Quick add), and a drop on it or anywhere in the empty area
at the end adds the device to the chain in its usual place: audio effects at the end, instruments
and MIDI effects among their roles. An empty chain keeps its hint and accepts drops.
Plug-ins show their name and an option to open their own window. Suhina shows where the plug-in
stands (loading, running, missing, crashed) and a
button that opens or closes its editor, or restarts it after a crash, and a **Configure** button
that opens its parameter manager: which parameters its panel shows, and whether each continuous
one is a slider or a knob ([components](../design/components.md) › Device panel). With the setting Plug-ins › Editors ›
Device view, the editor opens inside the panel under that line: in a row the device grows as wide as the
editor and the panel as tall as the tallest open editor; stacked, the device grows as tall as
its editor, which is cut off at the column's right edge; what does not fit is cut off at the
panel's edge, and the editor goes with its track (shown only while the track is).

Suhina SDK effects display their declared stock parameter controls and optional authored canvas.
Canvas backgrounds, embedded images and custom parameter controls are described by the
[custom panel contract](sdk-custom-ui.md). The horizontal device card uses the declared canvas
width by default; `viewport_size` overrides the preferred body width and height in both chain
orientations. Constrained views scroll the contents. Custom controls use the same parameter commands,
undo history and smoothing as stock controls.

A chain wider than the area has a scroll bar along its bottom, over the panels: drag its thumb, click
its track to bring the thumb there, or turn the wheel sideways (Shift and the wheel). A press on the
bar scrolls the chain, and does not pick the device panel under it.

## Shortcuts (to observe and list)

Tab (Launcher/Arrangement), Ctrl+D (duplicate), Ctrl+T / Ctrl+Shift+T / Ctrl+Alt+T (insert audio /
MIDI / return track), Ctrl+Shift+F (add a Faust device), Ctrl+I (insert scene), Ctrl+Shift+I (capture and insert scene), Space
(play/stop), Enter (launch selected), arrow keys (move selection), 0 (deactivate) **(to observe:
full list)**.

**Suhina:** its keys and how to change them are in [shortcuts](../shortcuts.md); Ctrl+T and
Ctrl+Shift+T add an audio or a MIDI track below the selected track, in its group (after the last
regular track when none is selected).

## Open

- Clip editor (piano roll, sample editor): separate spec.
- Arrangement view: separate spec.
- Hot-swapping a device or sample from the browser ([browser](browser.md) › Not decided yet).
