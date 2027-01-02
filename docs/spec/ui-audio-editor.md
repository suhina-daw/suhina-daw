---
description: Functional spec of the audio editor in the detail area: what a double-clicked audio clip shows (its whole file across the content's beats under a bar, beat and sixteenth ruler, the played part lit, the loop's edges), the waveform color, zoom and scroll, and editing warp markers (add, place on transients, drag, remove with a double-click or Delete, reset warp)
read_when: audio editor, audio clip editor, waveform view, big waveform, detail area waveform, double-click audio clip, warp markers, add warp marker, move warp marker, delete warp marker, warp markers at transients, reset warp, align snares, clip.warpMarkers, clip.transients, audio ruler, audio grid, waveform color
type: spec
status: draft
last_verified: 2026-12-30
covers:
  - crates/ui/src/detail/audio_editor.rs
  - crates/ui/src/detail/audio_editor_notes.rs
  - crates/ui/src/app/detail_area.rs
  - crates/session/src/clip_audio.rs
  - crates/session/src/commands/clip.rs
  - crates/ui/src/detail/detail_view/clip_panel.rs
  - crates/engine/src/ahead.rs
---

# UI: audio editor

Functional spec of the view the detail area shows for a selected audio clip, in the place where a
MIDI clip shows its piano roll. Suhina's own design, written in our own words under the clean-room
rules (`CONTRIBUTING.md` › Clean-room).

**What is built.** The audio shown large under a ruler, its warp markers added (one at a time or
on every transient), moved and removed on it, and a dialog that resets the warp. A click on the
ruler moves playback there and one on the waveform sets where it starts, the playhead showing on
the marker lane while the transport runs (an arrangement clip).

## Where it opens

- A double-click on an audio clip (arrangement or launcher slot) opens the detail area on it, as
  it does a MIDI clip's piano roll ([clip editor spec](ui-clip-editor.md) › Where it opens). A
  click only selects, so a hidden editor stays hidden.
- The clip's column ([clip panel spec](clip-panel.md)) is at its left, the editor fills the rest,
  in a frame inset a few points from the area's right edge, so the file's end reads as the end of
  the editor.
- The **Clip / Devices** switch, the stacked devices and *Devices beside piano roll* act as they
  do for a MIDI clip: the editor is the clip's side of the switch.
- An audio clip on a track whose plug-in edits clips (ARA) keeps that plug-in's editor in this
  place ([ARA spec](ara-hosting.md)).
- The area is resized with its splitter like any clip editor, and pulled to the top with Escape
  twice. Its least height is the header, the ruler, the marker lane and about 90 points of
  waveform.

## What it shows

The horizontal axis is the clip's **content beats**: where the warp markers are, so a marker sits
in the same place whichever clip plays the file. It runs from content beat 0 (or the start of what
the clip plays, or the file's start, whichever is first) to the file's end (or the end of what the
clip plays): the ruler stays put and the file moves along it, so dragging the first warp marker
later moves the start of the audio with it and leaves silence before it. The file is drawn once, from its first sample to
its last, at the zoom below. Each pixel column reads the stretch of the file the warp markers put
there, as [waveforms](waveforms.md) draws any waveform (peaks with RMS, two lanes for a stereo file
when tall enough, samples close up, the dB scale setting).

### The header and the tabs

A bar along the top (20 points), over the ruler:

- At its left, the file's name, its sample rate and its channels (`clip.wav  44.1 kHz · 2 Ch`),
  cut at the tabs when long. On the Notes tab the note tools and the clipboard buttons stand
  before it ([The Notes tab](#the-notes-tab)), and the name starts after them.
- In its middle, three tabs drawn as the Clip / Devices switch is (`editor-tab`, `[checked]` for
  the one on show): **Sample**, the warp markers, the time selection and the play start (the rest
  of this spec), **Envelopes**, the clip's gain envelope, and **Notes**, the notes of the struck
  chords in the file ([The Notes tab](#the-notes-tab)).
- At its right, the editor's tools, from the right: the grid's value now (`1/32`, `1/1024`,
  `1 Bar`; *Editor grid* to a screen reader), a click on which opens the grid's entries as the
  right-click menu holds them; **Snap**, lit while marks snap to the grid; **Reset…**, the Reset
  warp dialog; **Fit**, which fits the file to the area; and **Transients** (*Add warp markers at
  transients*), which pins a warp marker on every note start of the file, where its sound is
  (`clip.addWarpMarkersAtTransients`, one undo step). They take the tabs' look. In a header too
  narrow for them all, the ones that would reach the tabs are left out, Transients first; the
  right-click menu and the keys still do what they do.

**Envelopes** is the clip's *Edit gain envelope*, the same switch as the button on the clip in the
Arrangement (and Alt+E): opening one opens the other, closing one closes the other, and with the
clip shown in both the envelope is edited in both at once, its points and the edit under way
shared (their widgets are told apart by where they are drawn). It draws the clip's gain envelope
over the waveform and edits it there as on the clip in the Arrangement ([clip panel spec](clip-panel.md) › Gain envelope): a click on its line adds a
point, a drag moves one, a double-click puts it at 0 dB, Alt and a click (or Delete over it)
removes it, Shift and a drag of the line moves all of it; each is one `clip.setEnvelope`. The
points are content beats, so the editor's ruler, zoom and grid are the envelope's. On this tab the
waveform is the envelope's: a drag there edits it instead of painting the time selection, and a
click there does not move the play start; the marker lane keeps its warp markers.

### The Notes tab

**Experimental.** **Notes** shows the notes found in the struck chords of the clip's file,
edits them one by one or several together, and adds notes to a chord ([chord notes](audio-chord-notes.md) has the method, the commands and the
limits). Under the editor's own ruler, with its zoom, scroll and grid, it draws the file's
waveform in a strip (a quarter of the height, at most 44 points), so a chord is seen where it is
struck, and under the strip key rows as the piano roll's are (white and black keys, a line under
every C).

- **The rows are every key, as in the piano roll**, each as high as the next, with a key column
  46 points wide down the left edge, drawn as the piano roll's is (the *Piano key style* and *Piano key
  names* settings; the key under the pointer is lit). The wheel over the rows or the keys
  scrolls them up and down; with Alt held, or Ctrl and Shift, it makes the rows higher or lower
  around the pointer (6 to 160 points); with Shift held, and a sideways wheel, it scrolls along
  the file, and Ctrl and the wheel zooms the time as on the other tabs. A drag with the middle
  button takes the rows with it both ways. When a clip comes on show, and when a search first
  gives it notes, its notes are put in the middle, in rows 12 points high, or lower where that
  shows more of them (no lower than 9); with no notes the middle is C2 to C3. After that the
  rows stay where they are put, so a note dragged up or down goes over rows that keep still.
  While a note or the selecting rectangle is dragged to the rows' top or bottom edge, they
  scroll that way.
- **A click on a key of the column** picks the notes that sound on that key; with Shift held, as
  well as those picked before.
- **The tools** stand at the header's left end, as the piano roll draws its own, each with its
  key: **Select** (1), **Draw** (2), **Erase** (4) and **Mute** (6); B switches between Select
  and Draw. With **Draw**, one click on an empty row adds a note there, as the double-click does
  with Select, and a note is picked and dragged as with Select. With **Erase**, a click on a note
  silences a found note and takes an added one away. With **Mute**, a click on a note silences
  it, or brings a silent one back. Erase and Mute drag no note, and a double-click does its own
  thing with Select only.
- **Cut, Copy, Paste and Duplicate** stand after the tools, with their keys. Copy keeps the
  picked notes for the tab (their keys, levels and lengths, and how far each starts after the
  first). Cut copies them, then silences the found ones and takes the added ones away. Paste
  adds the copied notes so that the first starts at the time selection's start, else at the
  play start, else where it was copied from; Duplicate adds copies of the picked notes from the
  grid line after the last of them ends. A pasted note is an added note: it is made from the
  found note nearest in pitch of the chord struck last before it, so a paste goes into any chord
  of the clip, and one further than 24 semitones from every found note of its chord, or in a
  chord that has 16 added notes, is left out (the rows say so). The new notes are picked. Each
  of these is one undo step (`clip.setNotes`). The copied notes are kept by the tab, not on the
  system clipboard (which gets a line that says chord notes were copied), so they are pasted
  into another clip that has chords as well, and are gone when Suhina is closed.
- **The grid's value** stands at the header's right end, as on the Sample tab, and a click on it
  opens the grid's entries.
- In a header too narrow for them all, the buttons that would reach the tabs are left out, from
  the right; their keys and the menus still do what they do.

- **Find notes**, at the header's right end beside the grid, searches the
  painted time selection, else what the clip plays of its file (`clip.findNotes`, at most 120
  seconds). Every strike in the searched range becomes a chord of its own, so a loop of four
  chords gives four. While it searches, the rows say *Finding notes… N %* and the tool is
  **Cancel** (`clip.cancelNoteSearch`). When the search is done its chords are put on the clip
  in place of the ones the clip had in that range (`clip.takeNotes`, one undo step). If the user
  visits another clip, taking waits until the original clip is back on screen. The rows report
  when a search stops at the chord or duration limit. With no
  notes yet the rows say *Click Find notes to find the notes of the clip, or drag across a part
  of it first*, and have **Find notes** under those words as well, where it is looked for first.
- **A step that gives no notes says so in the rows**, in the place of those words: a search that
  found nothing (*No notes:* and the reason), one stopped because the clip or its audio changed
  under it (*The search stopped:* and the reason), Find notes on a selection shorter than a tenth
  of a second (*Nothing to search: select at least a tenth of a second*), and a search or its
  notes that the session refused (*The search did not start: the status bar says why*, *The
  found notes were not put on the clip: the status bar says why*; the status bar has the
  command's answer). The words stay until the next search of that clip.
- **A drag across the strip** paints the time selection, as on the Sample tab; while the clip has
  no notes a drag across the rows paints it too. A click on the strip or on an empty row clears
  it and, for an arrangement clip, moves the play start there on the grid (`transport.setStart`),
  as a click on the Sample tab's waveform does. A file dropped there adds nothing, as anywhere on
  the detail area.
- **The play start and the playhead** are drawn as on the Sample tab, down the strip and the rows:
  the line where playback starts next, and while the transport runs the line where it is, so a
  note is seen as it is heard.
- **A found note** is a bar in the clip's color from its chord's strike for as long as the note
  sounds, on the row of the key it sounds on now, with that key's name in it when the row is high
  enough. A note that rings on past the next strike is drawn on over the chords it rings in, and
  an edit changes it there too. A line marks every chord's strike, and one the end of the last
  chord.
- **Notes are picked as in the piano roll.** A click on a note picks it alone; with Shift held it
  is picked as well, or let go when it was picked. A drag from an empty row draws a rectangle
  that picks every note it reaches (with Shift held, as well as those picked before). A click on
  an empty row picks nothing. A picked note is lit as a selected note of the piano roll is. A
  search, an undo and anything else that gives a chord other notes picks nothing.
- **A note touched is heard.** A click on a note, and the press that starts a drag of it, plays
  that note alone through the preview (`clip.hearNote`), and a drag up or down plays it again on
  each key it comes to (with Alt held, every half a key), at the pitch it would have there: the
  move is heard before the button is let go. An added note is heard as the note it is made from,
  at its own pitch. Nothing is heard without an audio output; the status bar then says so.
- **A drag of a note up or down** moves it in whole semitones (`clip.setNotes` with `semitones`,
  one undo step when the button is let go), at most 24 from where it was found; with Alt held, in
  cents. A note that is not picked is picked alone by the press; the drag moves every note
  picked by as much, as far as all of them can go. A moved note leaves an outline on the row it
  was found on. The pointer over a note, or holding it, shows its name beside it, where it is
  moved to (`C3 to C#3 (+1 st)`) and, for a note made shorter or longer, how long it sounds
  (`0.40 s of 1.00`).
- **A drag of a note's right end** (its last 6 points, where the pointer turns into the resize
  arrows) makes the note shorter or longer: the end follows the pointer on the grid, with Alt
  held freely, no shorter than 0.02 seconds and no longer than 20 seconds or to the file's end
  (`clip.setNotes` with `length`, one undo step when the button is let go). Every note picked is
  made shorter or longer by as much. A note made shorter fades out before its new end; one made
  longer decays more slowly and may ring past its chord's end; the other notes ring on as they
  were. A note whose length is changed leaves an outline as long as it was found.
- **A double-click on an empty row** adds a note there (`clip.addNote`, one undo step), in the
  chord struck last before the pointer: the chord's found note nearest in pitch is played once
  more on that row's key, from the grid line before the pointer (off the grid: from the pointer),
  for as long as that note was found. The new note is picked. A row more than 24 semitones from
  every found note of the chord takes none, nor does a chord that has 16 added notes, and the
  rows say so. An added note is drawn as a found one, with a plus before its key's name; it is
  dragged up and down and by its end as a found note is, and a drag along the time moves where
  it starts, on the grid (Alt: freely).
- **A double-click on a note** silences a found note, and brings a silent one back
  (`clip.setNotes` with `gain`); a silent note is drawn as an outline. On an added note it takes
  the note away (`clip.removeNote`).
- **A right-click on a note** offers **Mute** or **Unmute**, **As long as it was found** (grayed
  where no length is changed), **Back to where it was found** (grayed where no found note is
  edited; it gives back the pitch, the level and the length) and, on one found note, **No note
  sounds here**, which searches that chord again without that key, so its sound is shared among
  the notes left; on a chord's last note it forgets the chord. On an added note the last entry is
  **Remove**. Above them the menu has **Cut**, **Copy** and **Duplicate**, with their keys. A
  note that is not picked is picked alone by the click. With several notes picked
  the menu says how many (*3 notes*), its entries change them all as one undo step, and with an
  added note among them the last entry is **Remove the added notes**.
- **A right-click on an empty row** offers **Add a note here**, as the double-click does,
  **Paste here**, which adds the copied notes from the grid line before the pointer (grayed
  while nothing is copied), and
  **Find a note on** that row's key **in this chord**, which says a note of the file sounds on
  that key too: the chord struck last before the pointer is searched again with it.
- **The piano roll's keys act on the picked notes** while the editor has the keyboard, which a
  press anywhere in it gives it. They never reach the clip behind the editor: Ctrl+X on the tab
  cuts notes, not the clip in the Arrangement.

  | Key | Effect |
  |---|---|
  | **Ctrl+C**, **Ctrl+X**, **Ctrl+V**, **Ctrl+D** | Copy, cut, paste and duplicate, as the buttons do. Ctrl+V comes to the tab while the notes copied there are what was copied last; after something else is copied it pastes that, where it goes |
  | **Up**, **Down** | The picked notes a semitone up or down, as far as all of them can go, and the first of them is heard where it now sounds; **Shift** with them, an octave |
  | **Left**, **Right** | The picked added notes to the grid line before or after; **Alt** with them, 0.01 seconds. A found note sounds from its chord's strike and stays, and the rows say so when only found notes are picked |
  | **Shift+Left**, **Shift+Right** | The picked notes shorter or longer, the first one's end to the grid line before or after; **Alt** with them, 0.01 seconds |
  | **0** | Silences the picked notes, or brings them back when every one of them is silent |
  | **Delete** | Silences the found notes picked and takes the added ones away |
  | **Ctrl+A** | Picks every note |
  | **Ctrl+Up**, **Ctrl+Down** | Picks the next or the previous note, in time and then from the lowest key |
  | **Esc** | Picks nothing |
  | **Z**, **Shift+Z** | The rows as high as shows the picked notes, or with Shift (or none picked) all of them, those notes in the middle |
  | **1**, **2**, **4**, **6**, **B** | The tools |

  Each change is one undo step (`clip.setNotes`). A key moves the rows so that a note it moved
  out of sight is seen. Where a key can do nothing the rows say why (*No note is picked: click
  one, or drag across several*, *No notes are copied: pick notes and copy them first*, *The
  picked notes go no further that way*). The keys are the keymap's, so a key changed in Settings
  is changed here too.
- **Clear**, beside Find notes while the clip has notes, forgets them and plays the file as it was
  (`clip.clearNotes`). It also cancels a pending search for this clip. An older search cannot
  put the notes back after Clear.
- While Reverse is on, the tab explains how to return to the forward recording to edit notes.
  Replacing a selected added note clears its selection even if the new note has the same index.

To a screen reader the rows are *Chord notes*, a note of the first chord *Chord note C3* and its
right end *End of chord note C3*, a note of a later chord *Chord note C3, chord 2* and *End of
chord note C3, chord 2*, an added note by the key it sounds on, *Added note G3* and *End of
added note G3*, the key column *Chord note keys*, the lines *Play start at beat 1.000* and
*Playhead at beat 1.000*, the note tools and clipboard buttons by their names and keys (*Draw
(2)*, *Copy (Ctrl+C)*), the grid *Editor grid: 1/16*, the
tools *Find notes*, *Cancel the note search* and *Clear the found notes*, the button under the
hint *Find the notes of this clip*, and what the rows say is read as its words.

### The ruler

A strip along the top (28 points) that counts where you are in the audio, so a sound can be put
on a beat:

- **Bars** are numbered from 1 (content beat 0 is the start of bar 1), every few bars when they
  would crowd; **beats** are numbered `bar.beat` once beats are 60 points apart, and
  **sixteenths** `bar.beat.sixteenth` once sixteenths are 60 points apart: one level at a time,
  with room around its numbers.
- **The grid** has lines at the finest power-of-two note value from a 4096th note to a half
  note, then one bar, two, four and so on, whose lines are at least the grid width's spacing
  apart (half as far again as the piano roll's: 18 points for Narrow, so a fitted file is on 32nds): it gets finer as the view zooms in, down to a sample or two of the
  wave, much finer than the piano roll's. Its value now (`1/32`, `1/1024`, `1 Bar`) is written in
  the ruler's right corner.
  A bar's line is the strongest, a beat's weaker, the rest faint; they run down the waveform as
  well as along the ruler, across the axis (before the file's start too), under the waveform in an ink that reads on the
  panel; nothing of the grid is drawn over the waveform, where a drag paints the time selection.
- **The grid's value** is the editor's own, as the piano roll's is its own: Adaptive at the
  Narrow width (the lines follow the zoom) until another is picked, in the header (› The header and the tabs: the grid's value, Snap) or
  with the piano roll's keys while the editor has the keyboard (it, or the clip's panel, was
  pressed last): **Ctrl+1** finer, **Ctrl+2** coarser, **Ctrl+3** triplets, **Ctrl+4** snapping on
  or off. The status bar says the grid picked. A fixed value too fine for the zoom is drawn and
  snapped to coarser, so lines are never closer than 10 points. With snapping off (or Alt held)
  marks go where the pointer is. The Arrangement's grid is left alone.
- **Under the pointer**, a thin line down the waveform and, on the ruler, where it is as
  `bar.beat.sixteenth`, both following the pointer exactly: nothing jumps from one transient or
  grid line to the next as it moves, and over the waveform nothing on the marker lane answers it.

The numbers and the strip take the theme's `label` and `detail-fill`; the lines are drawn from the panel's color.

### The loop row

A strip under the ruler (10 points) with the clip's loop as a bar, an arrow pointing in at each
end, in the clip's color; with the loop off the bar is gray over the part the clip plays. The
loop's edges also run as lines down the marker lane and the waveform.

| Gesture | Effect |
|---|---|
| A click on the bar | Selects it: the time selection becomes the loop and the bar is lit (`piano-time-selection`'s accent), the pointer a four-way arrow over it to drag it. It never switches the loop: the clip panel's **Loop** button does. A click beside the bar does nothing |
| A drag of the bar's end (the pointer a two-way arrow within 10 points of it, outside the bar or in, in at most a third of the bar's width) | Moves that end, on the grid (Alt: free), at least a grid step from the other (`clip.setLoop` with `start` and `end`) |
| A drag of the bar (the pointer the four-way move arrow between its ends) | Moves the whole loop, its length kept, on the grid (Alt: free) |

Under the bar, in the row's lower half, the clip's **start marker**: a triangle pointing right
where playback of the clip begins. A drag moves it on the grid (Alt: free), from 0 to just before
the loop's end, or the end of what the clip plays (`clip.setStart`). The part before it (and
before the loop's start, when that is earlier) and after the loop's end is dimmed.

The bar, the start marker and the dimmed part are drawn where a drag has them until the button is
let go. The start marker goes with the loop: at the loop's start (as Ctrl+L leaves it) it follows
the loop's start; inside the loop it moves with a drag of the whole bar by as much; before the
loop (a lead-in) it stays. When it moves, that is a second command (`clip.setStart`) and a second
undo step.

### The marker lane

A strip under the ruler (14 points) that holds:

- **Warp markers**: a flag (a small block pointing down) for each marker of a warped clip, in the
  clip's color, with its line down the waveform; the marker the pointer is on, the ones picked and
  the ones being dragged are drawn in the title ink, their line wider, and the pointer is a two-way
  arrow over a marker and while one is dragged. With two or more picked, a band in the title ink runs along the lane from the first of them to the last, a bar along its top joining their flags. The flag takes hold of the marker; the line does
  only with *Drag warp markers by their line* on (off by default), so a drag beside a line paints
  the time selection.
- **Transients**: a small gray mark where each note of the file starts that has no marker on it:
  a suggested place for a marker. Candidates are found from the sound's spectrum (SuperFlux spectral
  flux: a rise of each frequency's level over the loudest of it and its neighbours 10 ms before),
  and a candidate is a note when the pitches sounding change across it (the powers of semitone
  bands, octaves told apart, 45 ms either side) or its level rises at least 11 dB (a drum, a
  chord struck again). So a note that starts with no jump in level, as in a legato arpeggio,
  counts, while the wobble of a held chord, as a piano's, or a swell does not. Each is moved onto
  the attack the level finds within 25 ms of it, and they are at least 100 ms apart. Zoomed out so far that
  those on show would be closer than 12 points on average, each is a thin line on the lane
  instead of a mark, and a double-click on the lane goes on the grid: a marker put down there
  could not be told from the next. With the
  pointer on the lane, the one a double-click there would put a marker on is lit, with the
  outline of a marker's flag over it and a faint line down the waveform. They are found once per file.
- **Play start and playhead**: where playback starts next (an arrangement clip; a click on the
  waveform moves it) and, while the transport runs, the playhead, each a small mark on the lane
  with its line down the waveform, in the clip's content through its start, rate and loop, as the
  piano roll shows them.

### The rest

- **The part the clip plays** is lit: from its start (the offset) to its loop's end, or to where
  its length reaches. What it does not play is dimmed.
- **Loop**: a line in the clip's color at each edge of the loop.
- **Warp markers** (› The marker lane): a clip that is not warped has none, and says *Warp is
  off*: turn Warp on in the clip panel.
- **The time selection**: tinted over the waveform, with its edges and a bar along the ruler's
  lower edge (› Selecting time).
- The waveform is drawn through the clip's gain envelope (a point being dragged included), as the
  Arrangement draws the clip, so it shows what is heard; the clip's gain and fades are not
  applied.
- A file whose waveform is not there yet says *The audio is not loaded*; one with no length says
  so too. Warp markers that stand still in the file or go back (a project from elsewhere; the
  engine plays them) are drawn as they play, and the file's place on the beats is read through
  those of them that rise, so such a clip is still shown and edited.

### Waveform color

The waveform follows **Settings › Clip editor › Audio editor › Audio editor waveform color**, its
own setting: the Arrangement's *Waveform and note color* chooses an ink for drawing over a clip's
colored body, which this view has none of.

| Setting | The editor's waveform |
|---|---|
| Track color (the default) | The clip's color: its own when it has one, else its track's, as the Arrangement colors the clip |
| Theme | The theme's `clip-waveform` `color` where a theme gives one; else a neutral ink that reads on the editor's panel |

## Warp markers

Markers can be edited while the clip is warped (Warp on, two markers or more). Each edit is one
command and one undo step, and the clip is heard with it at once.

| Gesture | Effect | Command |
|---|---|---|
| Double-click on the waveform | Pins a marker on the grid line nearest the double-click (Alt: exactly there), where the sound is, so nothing moves yet | `clip.addWarpMarker` |
| Double-click on the marker lane | The same, onto the transient suggested nearest the pointer when one is within 8 points (lit while the pointer is on the lane), else on the grid line nearest it (Alt: exactly where the double-click is, past any transient) | `clip.addWarpMarker` |
| Drag a marker by its flag on the marker lane (or by its line down the waveform, with Settings › Clip editor › Audio editor › *Drag warp markers by their line* on) | Moves the marker, on the grid (Alt: free), and the sound pinned to it with it, so what plays between it and its neighbours stretches or squeezes. The waveform is drawn moving while it is dragged and the ruler says the beat it is at | `clip.moveWarpMarker` |
| Double-click a marker | Takes it away; the audio between its neighbours then runs evenly. A warped clip keeps two | `clip.removeWarpMarker` |
| Click a marker | Picks it alone (lit while picked); with **Ctrl** or **Shift** held, adds it to the markers picked, or takes it out when it is one. Painting a time selection picks the markers inside it; a click on the waveform away from the markers picks none | |
| Drag a picked marker while others are picked | Moves them all by as much, each with its sound; none passes a marker that is not picked. One undo step | `clip.moveWarpMarkers` |
| **Delete** | Takes away the markers picked (one undo step), or the one under the pointer when none is; nothing when that would leave fewer than the two a warped clip keeps. On the Notes tab: silences the found notes picked and takes the added ones away | `clip.removeWarpMarker`, `clip.removeWarpMarkers`, `clip.setNotes` |
| **Transients** in the header | Pins a marker on every note start of the file (the transients the marker lane suggests), each where its sound plays, so nothing moves yet; a transient near a marker keeps that marker. One undo step | `clip.addWarpMarkersAtTransients` |

A marker never passes its neighbours (it stops a 64th of a beat short of them). A marker dragged
past the editor's edge goes on following the pointer, and moves when the button is let go there.
A marker let go is drawn where it was let go until the project has the move, so the sound never
flashes back to where the drag began.

**The keyboard.** While the editor has the keyboard (it, or the clip's panel, was pressed last),
the edit keys act on its markers or on nothing, never on the clip behind it, as in the piano roll:
Delete removes a marker as above, the loop key (**Ctrl+L**, the piano roll's) loops the clip
(› Selecting time), and Duplicate and Mute do nothing. Copy, Cut and Paste do nothing while the
editor has a time selection of its own; without one they go on to the Arrangement, so a click in
the editor to set the play start and then Ctrl+V pastes a time selection copied from the tracks
there, each part on its own track, and Ctrl+C or Ctrl+X acts on the Arrangement's time selection. A press in
another view, or the Clip / Devices switch on Devices, gives the keyboard back to that view, also
while the editor shows no waveform (its audio not loaded). While the Reset warp dialog is open the
keys do nothing, as behind the window's other dialogs (› Reset warp).

**The end of the audio.** Moving a marker moves where the audio ends in beats (dragging the last
one later stretches the whole file longer). The clip keeps its start and length, and the end its
right edge can be drawn out to in the Arrangement (`clip.trim`) follows the audio's end: a clip
whose audio was stretched past it is drawn out over the rest with a drag, without setting its length
first. A reset follows it the same way, and so does Warp turned on or off. Where the audio ends is
read as the engine plays the clip: by its warp markers when warped, else at the project's tempo,
wherever the clip lies on the song's tempo map (unwarped audio plays at its file's speed, and only
its start and end follow the map). The audio of a clip that other clips play too is copied for
it first, so theirs keeps its end.

**Note starts found once.** The editor finds the note starts of the file on a thread of its own and
gives them to the commands that place markers on them (`clip.addWarpMarkersAtTransients`,
`clip.quantizeWarpMarkers`) as `transients`, seconds in the file, so a long file is not analysed
again while the window waits. Transients, Ctrl+U or the menu's items, used while the note starts
are still being found, wait for them, the status bar saying *Finding where the notes start…*, and
are sent once they are there, in the project they were made in (one switched away from drops
them); the window never analyses the file on its own thread. One that waits names its clip by id,
not by its slot, so it edits that clip wherever it is then, and never another clip moved into the
slot meanwhile. A reset of the clip's warp (› Reset warp) drops those still waiting for that clip, so
they do not put markers back after it; and while a dialog holds the window's actions, they wait on
and are sent once it closes. Left out, the command analyses the
file itself (the CLI and agents).
A list given is checked: at most 100 000 numbers, each 0 or more; it is sorted, each second kept
once, and seconds past the end of the audio are left out. `clip.resetWarp` takes the same list and
checks it, but does not need it: its `detect` reads the tempo from the beat of the sound's level,
not from where notes start.

To put a snare
on a beat: zoom in until the grid has lines near it, double-click on the snare's start to pin it,
and drag the marker to the beat.

### Reading the markers and the note starts

Two commands read and change nothing, for a script or an agent that wants to see before it edits:

- `clip.warpMarkers {clip | track + index | track + scene}`: `{clip, warped, markers}`, the
  clip's warp markers as `[content beat, seconds in the file]` pairs in beat order, as the
  commands that change them answer. A clip whose warp is off answers with the markers it keeps
  (they play again when Warp is turned on) and `warped: false`. A clip with more than 100 000
  markers is refused, as by the commands that edit them.
- `clip.transients {…, transients?}`: `{clip, transients}`, the note starts of the clip's file
  (the ones Transients pins markers on), each as `{seconds, beat, at}`: the second in the file,
  the content beat that sound is on as the clip plays now (by its warp markers, else at the
  project's tempo), and `at`, the song position where an arrangement clip first plays it (the
  loop followed), `null` for a slot's clip and for a note start the clip never plays. No marker
  is added. `transients` is the list found before, as for the commands above.

Cutting an arrangement clip at its note starts is `clip.splitAtTransients`
([arrangement editing](arrangement-editing.md#splitting)).

## Several clips

With several audio clips picked in the Arrangement (a multitrack, say), the editor shows the one
picked last; the header's name is then a list, **N samples selected**, of every picked clip, and
picking one shows it (`view.focusClip`, as the panel's *Editing* list). A warp marker edit made on
the clip shown (adding, moving, removing, several picked markers moved or removed together, from a
drag, a double-click, Delete or the right-click menu) is made at the same beats on every picked
clip as long as it and warped, one undo step for all (each clip's own command in one gesture): a
clip without a marker on the beat moved gets one there first, pinned where its sound is, so its
sound moves with the others'; a removal is made only where the clip has that marker and keeps two.
A move goes to every such clip or to none: when it would take one of their markers onto or past its
neighbour (closer than a 64th of a beat), or a marker one of them needs first would lie before its
file's start, it is made on the clip shown alone, so no clip is left with a marker added for a move
it then refused.
So a band recorded together is put in time with the metronome by warping its drums. Clips of
another length are left alone. Quantize and markers at transients act on the clip shown, from its
own sound.

## Selecting time and playing from a point

| Gesture | Effect |
|---|---|
| A click on the waveform or the marker lane (not on a marker) | An arrangement clip: the play start marker moves there, on the grid (Alt: free), as a click in a clip's body in the Arrangement does: the next start begins there, and while playing, playback goes on where it is (`transport.setStart`, #657). At once, as there: a double-click's first click moves it too. The time selection goes |
| A drag on the waveform or the marker lane (not on a marker) | Paints the time selection, on the grid (Alt: free) |
| Shift and a click | Carries the time selection's nearer end to the point |
| **Ctrl+A** | Select all, the piano roll's key: the time selection becomes the whole file, every warp marker picked with it; on the Notes tab every note is picked instead |
| **Ctrl+U** | Quantise, the piano roll's key: each transient in the time selection (none: the part of the file the clip plays, from its start marker to its end or loop end) gets a warp marker where it plays, then every marker there moves towards the nearest line of the quantise grid by the quantise amount, its sound with it (`clip.quantizeWarpMarkers`, one undo step). Two that would land on one line: a new one is left out, one the clip had stays, and every marker that would move onto or past one that stays (outside the selection, or kept) goes back to its own beat, while the moves that still fit are made. The grid (the piano roll's quantise grids, 1/16 to start) and the amount (100 % to start; 75, 50 and 25 %) are set in the right-click menu's *Quantize settings* |
| **Ctrl+L** | Loops the clip over the time selection and starts it there, so the clip plays that stretch round and round over its whole length (`clip.setLoop` with `start` and `end`, then `clip.setStart` at the loop's start: two undo steps); a selection that begins before the clip's first beat (a warp marker can put the file's start there) loops from beat 0. Pressed again over the same loop, turns it off. With no time selection it turns the clip's loop on or off (`clip.setLoop`); a selection too short to be a loop (under a thousandth of a beat, or wholly before beat 0) leaves the loop as it is, and *Loop selection* in the right-click menu is grayed for it |

### Reset warp

The **Reset…** button in the header (*Reset warp…* to a screen reader) opens a dialog that says how many markers the clip has and
asks:

- **Keep warp markers**: closes it and changes nothing (so do Escape and its Close button);
- **Reset to clip tempo**: replaces the markers with two, one at each end of the audio, at the
  tempo the clip has (the project's for a clip that was not warped, which then counts as a tempo set
  by hand), so the audio runs evenly again
  (`clip.resetWarp`);
- **Find tempo again**: the same, at the tempo found in the file's metadata, then its name, then
  its sound (`clip.resetWarp` with `detect`); with none found it changes nothing and says so.

Either reset turns warp on, keeps the clip's start, length and loop where they are, and is one undo
step.

## Right-click menu

A right click on the waveform, the marker lane or a marker opens a menu at the pointer, compact
and in the same order as the piano roll's: each item with its key at its right end, grayed where it
has nothing to act on (rather than left out, so the items stay where the hand expects them). Each
runs a command (one undo step) or changes the view; the point clicked is where the items that need
one act (on the grid, Alt held when the menu opened: free).

| Item | Does |
|---|---|
| **Delete** | The picked markers, or the marker the menu was opened on, as the Delete key (`clip.removeWarpMarker`, `clip.removeWarpMarkers`); grayed when that would leave fewer than two |
| **Quantize** | As Ctrl+U (`clip.quantizeWarpMarkers`); grayed for a clip that is not warped |
| **Quantize settings: 1/16, 100 %** | A submenu of the quantise grids and the amounts (100, 75, 50, 25 %), the name saying the ones chosen |
| **Add warp marker here** | A marker at the point clicked, where its sound is (`clip.addWarpMarker`); on the marker lane, on the transient suggested near it, as a double-click there |
| **Add warp markers at transients** | A marker on every note start of the file, as the header's Transients (`clip.addWarpMarkersAtTransients`) |
| **Reset warp…** | The Reset warp dialog (› Reset warp) |
| **Loop selection** | With a time selection: loops the clip over it and starts it there, as Ctrl+L |
| **Set clip start here** | The clip's start marker to the point clicked (`clip.setStart`) |
| **Set loop start here**, **Set loop end here** | A looping clip: that end of its loop to the point clicked, kept a grid step from the other, the start never before beat 0 (a loop shorter than a step from beat 0: its start at 0); grayed where the point is not before the end (after the start) by half that (`clip.setLoop`) |
| **Split clip here** | An arrangement clip: cut in two where the point clicked first plays (`clip.split`): in a looping clip, a beat of the loop before the start marker where the loop comes round to it |
| **Zoom to fit** | The file fitted to the area again, as Fit |
| The grid's entries | Snap, the adaptive widths, the fixed values and triplets, as the header's grid list and the piano roll's keys (Ctrl+1 to Ctrl+4) |

Cut, copy, paste and duplicate of the audio in a time selection, warp from a point (re-warping
the audio after it), a clip's first beat for audio, normalizing, cropping the file and turning
audio into MIDI need commands of their own and are not in the menu yet.

## Zoom and scroll

| Gesture | Effect |
|---|---|
| Opening a clip | The file is fitted to the area, with 8 points left at each end |
| Ctrl and the wheel (or a pinch) | Zoom, the beat under the pointer staying under it |
| The wheel | Scroll along the file. Over the Notes tab's rows and keys it scrolls the rows up and down, and a sideways wheel (or Shift and the wheel) scrolls along the file ([The Notes tab](#the-notes-tab)) |
| A drag with the middle button held | Drags the view along the file, as in the piano roll and the other views |
| **Fit** in the header, or a double-click on the ruler | Fit the file again |
| A click on the ruler | Playback jumps there, as a click on the Arrangement's ruler does: to where that point first plays in the arrangement (in a looping clip, a beat of the loop before the start marker where the loop comes round to it; one the clip never plays, its start or end), on the grid (Alt: free), while playing at the next launch boundary (`transport.jump`); an arrangement clip only. At once, with no wait for a second click: a double-click's first click jumps too |
| A drag on the ruler | Down zooms in and up zooms out, matching Arrangement, the beat where the drag began staying put. Dragging back to the starting height restores the initial zoom even after reaching a zoom limit. Dragging sideways scrolls. The pointer is a magnifier over the ruler and hidden while the button is held, as on the piano roll's ruler |

Zoom stays between 0.05 and 20 000 points per beat, scroll between the file's two ends. Another
clip starts fitted. The zoom and scroll are the view's and are not saved with the project.

## Later

- A marker dragged near a transient snapping to it, and Alt-drag to move a marker's sound without
  its neighbours stretching.
- Vertical zoom of the waveform.
- On the Notes tab, a found note's start edited.
