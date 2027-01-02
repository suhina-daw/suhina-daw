---
description: How arrangement clips behave when moved (along a lane, to another track, over other clips), how audio clips fade in and out, how a group's tracks fold away, where playback starts and stops (the play start marker), how clips are split and consolidated, and named markers on the timeline
read_when: start marker, clip offset, loop start, moving clips, clip.move, overlapping clips, clip stacking, trimming, splitting, clip.split, clip.splitAtTransients, split at transients, slice a loop, split at playhead, cut a clip, consolidate, clip.consolidate, join clips, render a range, bounce, allow sample stacking, allow MIDI stacking, fades, fade-in, fade-out, clip.setFades, fade handles, fade shape, fade curve, curve handle, inShape, outShape, inCurve, outCurve, linear, equal_power, fast, slow, s_curve, FadeShape, FadeCurve, play position, play start marker, ruler click, transport.setPosition, stop returns, playhead, grid, grid lines, snapping, snap to grid, launcher.setQuantization, quantisation, Alt, off the grid, markers, locators, marker row, marker.add, marker.move, marker.rename, marker.delete, marker.jump, project.markers, fold, folded group, unfold, group triangle, group lane, volume, pan, mute, solo, mixer controls, knob, the wheel over a value, deselect, click on empty space, clip note preview, short lane
type: spec
status: draft
last_verified: 2026-12-31
covers:
  - crates/session/src/commands.rs
  - crates/session/src/colors.rs
  - crates/ui/src/arrangement/timeline.rs
  - crates/ui/src/arrangement/arrangement_view.rs
  - crates/ui/src/arrangement/automation_lanes.rs
  - crates/ui/src/kit/selection.rs
  - crates/ui/src/interaction/timeline_grid.rs
  - crates/model/src/lib.rs
  - crates/model/src/overlap.rs
  - crates/engine/src/audio.rs
  - crates/engine/src/fade_cost_tests.rs
  - crates/engine/src/launcher.rs
  - crates/engine/src/loop_tests.rs
  - apps/suhina-cli/src/play.rs
  - crates/ui/src/interaction/menus.rs
  - crates/ui/src/interaction/color_picker.rs
  - crates/ui/src/interaction/drop.rs
  - crates/session/src/files.rs
  - crates/project-file/src/lib.rs
  - crates/ui/src/settings.rs
  - crates/ui/src/settings/keymap.rs
  - crates/session/src/editing.rs
  - crates/engine/src/track_render.rs
  - crates/ui/src/app.rs
  - crates/session/src/lib.rs
---

# Arrangement editing

### Pasting and pane-local scrolling

A click in an empty track lane sets the paste destination to that track and beat. With no clip
selected and no spot clicked, a paste on the selected track goes to the play start marker; a copy
from several tracks (a time selection's included) goes back to its own tracks from the play start
marker, the copied span's start there, so each part keeps its place in the span, an empty stretch
before a track's first clip included. A paste never goes to the playhead, which moves on while
the transport plays.
Settings > Arrangement > Replace clip defaults off (paste after the selected clip).
When enabled, pasting onto a selected clip removes that whole destination clip and
places the copy at its start, as one undoable `clip.paste` command with `replace` set
to the destination clip id. Command clients may also use an unambiguous clip name; missing, ambiguous or other-track targets fail without changing the project. Other clips follow the existing stacking setting.
Creation-only theme colors never recolor pasted or consolidated clips.
Horizontal scrolling over the track-control pane stays in that pane; only scrolling
over the timeline moves the arrangement horizontally. Vertical lane scrolling stays linked.

How arrangement clips behave when they are moved. The familiar behaviour (observed in Live 12.4,
which this follows) is that a clip placed over others **replaces** what it covers. Some users come
from pattern-based DAWs where clips **stack** and all play; two settings allow that.

`arrangement.audioOverlaps {track?}` lists the pairs of audio clips that sound together on one
track: their spans share time, by their start and end. Clips that only touch (one ends within
1e-9 beats of where the next starts, as the sub-rows count it) do not overlap, and clips that play
notes are left out. Each pair has the track, the shared span (`start`, `end`, in beats), `kind`
(`partial`, or `contained` when one clip lies within the other) and both clips with their `id`
(what `clip.move` and the other clip commands take, ADR 0025), `track`, `index` and name; at most 10 000 pairs, `truncated` saying when
there were more. ARA's first version refuses such overlaps for the clips it edits
([ADR 0033](../decisions/0033-ara-hosting.md)); ordinary stacking is unaffected.

## Elapsed time

When a tempo map is available and the fixed rows still fit in half the space below the rulers, a clock ruler
below the tracks shares the bar ruler's horizontal scroll and zoom. Its ticks follow the tempo
map, including ramps. The readout follows playback or the start position, and follows the
pointer over the ticks. Hours appear after an hour, and the detailed readout includes
milliseconds. The project length appears alongside the position when there is room.
Hover for both values. The clock ruler never seeks or changes the selection. Pulling the
editor up to show just the edited track hides the clock so the whole lane stays visible.

## One drag at a time

The view runs one drag at a time (#1158): a clip moved, a clip's edge, a fade or its curve, a clip's
gain, a header's volume, pan or send, the main volume, a track header moved, a marker, the loop
brace, time painted on the lanes or the ruler, a selection rectangle, a clip drawn with the Draw
tool, on take lanes a comp, an area, pieces moved, a piece's edge and a crossfade or its bend,
and on automation lanes a point (or a segment's two points), a point made by a press on the line,
a curve bent, a box or a range painted, and lane headers moved. None starts while another is under
way. A range painted on a lane and dragged off it onto the clips goes on as a time selection: the
one drag hands over to the other.

**Escape** lets go of the drag under way. What its release would have done is not done: the clip
stays where it was, the edge, fade, marker, loop and track keep their places, no clip is drawn and
no comp is made; an automation point, curve or lane header stays where it was, and a box or range
selects nothing new. A point a press on an automation line made stays, where the press put it. What the drag already did as it went stays: time painted so far stays selected,
and a single track's volume, pan or send, or the main volume, stays at the value heard last (a
selection of tracks moves only on release, so it does not move). That Escape is the drag's alone: it does not count
toward Escape twice (`docs/spec/ui-clip-editor.md` › Pulled to the top). The rest of the press
does nothing: it starts no drag, a clip held is carried to no other view, and its release adds no
automation point; the next press starts a new drag.

A drag whose release the view never saw (the button let go while the view was not drawn, after Tab
to the Launcher view, or with its handle scrolled out of sight) ends without doing anything once
every button is up, whichever view is shown then.

## Tools

With Settings › Arrangement › **Toolbar** on (off by default, #991), a row of tools runs along the
top of the view, in the piano roll's look: **Select**, **Range**, **Split**, **Erase**, **Draw** and
**Mute**. The tool chosen decides what a press on a clip or a lane does:

| Tool | Key | What it does |
|---|---|---|
| Select | 1 | moves, trims and selects clips, as the view does without a toolbar |
| Range | 2 | a drag selects time across the tracks it crosses, from anywhere on a clip or a lane |
| Split | 3 | a click cuts the clip where it is clicked, on the grid (Alt: free), as `clip.split` |
| Erase | 4 | a click deletes the clip (`clip.delete`) |
| Draw | 5 | a drag on a lane makes an empty clip as long as the drag, on the grid (`clip.create` with `length`) |
| Mute | 6 | a click mutes the clip, or unmutes it (`clip.setEnabled`) |

Edges and fades are dragged with Select only. Off, the view works as Select always.

**Focus.** The Arrangement and the piano roll are areas of their own: a press in one gives it the
keyboard. The tool keys (1 to 6) choose the piano roll's tools while it has the keyboard and the
Arrangement's while the Arrangement has it; with the toolbar on, the Arrangement draws a thin
outline in the accent color while it has the keyboard.

## Moving a clip

`clip.move {track, index, start, toTrack?, stack?}` moves one arrangement clip to `start` (beats,
at least 0), on its own track or on `toTrack`, which must take the clip's kind: a MIDI clip goes
to a track that plays notes, an audio clip to an audio track. A clip that moves to another track
plays through that track's instrument and effects. The track's automation under the clip moves
with it ([automation spec › Automation under clips](automation.md#automation-under-clips)). The
move is one undo step.

In the Arrangement view a clip is moved by dragging it, along its lane or onto another; it lands
on the nearest line of [the grid](#the-grid), or where it is let go with Alt held (at the end of
the drag; the clip is drawn where it will land while it is dragged).

## The grid

The Arrangement view has one grid, drawn as vertical lines across the lanes, and on through the
empty space under the last track, where files are dropped, and used by everything that snaps. The lanes
scroll on 120 points past the last track however tall the tracks are, so that space can always be reached. It is the Arrangement's own, apart from the control bar's **Quantize**
box, which only sets when launched clips start ([clip launching](clip-launching.md) › Launch
quantisation). It works as the piano roll's grid does ([clip editor](ui-clip-editor.md) › Grid
and snapping) and is chosen from the same menu, at the right end of the Arrangement's toolbar,
and at the end of the right-click menus for clips, lanes, takes, automation, the ruler,
markers, the loop brace, track headers, their send controls and the header corner, all in the menu itself (no submenu): **Snap to grid**, an **adaptive** grid (Widest, Wide, Medium, Narrow, Narrowest:
its lines follow the zoom) or a **fixed** value (`8 bars` … `1 bar`, `1/2` … `1/32`), **Narrow
grid**, **Widen grid** and **Triplet grid**. A menu taller than the window scrolls: the wheel and its
bar move it, and the arrow keys bring the entry they go to into view. Picking here never changes the **Quantize** box, and the box never changes this grid. While the Arrangement has the keyboard (it was
clicked last), Ctrl+1 makes the grid finer, Ctrl+2 coarser, Ctrl+3 turns triplets on or off and
Ctrl+4 snapping; with the piano roll clicked last the same keys change its grid. Note values are
quarter-note beats (`1/16` is a quarter of a beat, a triplet two thirds of that note), and bars are
the time signature's bar. The grid is the window's, not saved in the project file and not an undo
step; it starts on Settings › Arrangement › **Default grid** (`arrangement_grid`, `1/4` unless
changed), at start and in each project opened or made in a new tab (each tab keeps its own grid
after that), and changing that setting sets it again. With snapping off its lines are still drawn and nothing snaps, as if
Alt were held.

**Lines follow the zoom.** A line is drawn at every step of the value, starting again at every bar
line, and bar lines are stronger than the lines between them. Lines are never drawn closer than
**8 points**: where they would be, the grid coarsens until they are at least that far apart. A
straight note value doubles (`1/16` to `1/8` to `1/4`) up to the beat; a triplet finer than a beat
goes straight to the beat, so lines stay on the bar; from the beat it goes to the bar, then 2, 4,
8 bars and so on. A value of a bar or more is never drawn finer than it is. So with `1/16`, zoomed
in, a beat has four lines; zoomed out, lines fall on beats, then on bars.

A surface can zoom too: `view.zoomHorizontalIn` and `view.zoomHorizontalOut` queue the
Arrangement's timeline zoom around the playhead, and `view.zoomVerticalIn` and
`view.zoomVerticalOut` change the selected track's lane height, as the Launchkey's Transport
encoders do.

**Zoom range.** Ctrl and the wheel zoom between 4 000 points a beat and 1 point a beat, or further
out when the project needs it: always far enough to see it whole, from its start to its last
clip's end and the 16 bars after it (songs laid end to end, say).

**What snaps.** Everything placed in the view goes to the nearest line of the grid as it is drawn
at that zoom (never before the start): a clip moved by dragging ([moving a clip](#moving-a-clip)),
samples and MIDI files dragged from the browser onto a lane or the empty space below the tracks
([browser](browser.md) › Dragging into the project), fade handles ([fades](#fades)) and ruler
clicks ([play position](#play-position)), and automation points added or dragged in an
automation lane. With **Alt** held, each of them goes exactly where the pointer is instead (off the
grid). So in 3/4 with a `1/2` grid, whose lines are at beats 0, 2, 3, 5, 6 …, an automation point
goes to beat 3, not 4.

**One grid for every timeline.** The arrangement, its automation lanes and the piano roll
([clip editor](ui-clip-editor.md) › Grid and snapping) draw and snap with the same code,
`TimelineGrid` in `crates/ui/src/interaction/timeline_grid.rs` (#734). Each view keeps its own grid
value (the Arrangement's grid menu here, the piano roll's there) and its own least spacing between
lines; only the arithmetic is shared.

## Selecting clips

A click on a clip selects it alone; **Ctrl** (Cmd) adds a clip to the selection or takes it out,
and **Shift** takes the rectangle from the clip clicked last to this one: the lanes between them,
as the view draws them, a stacked lane's rows of overlapping clips each counted as a row of its
own (so a rectangle between two clips of a stack's lower row takes that row, not the clips above
them), by the time from the earlier start to the later end, every clip that touches it (#694). Ctrl+A selects every clip
in the arrangement and the time from the first clip's start to the last clip's end over all the tracks; with a track header clicked last (the headers have the keys), it selects every track instead, the return tracks left out, in the Launcher view too, and the view does not scroll. Pressing a clip that is part of the selection keeps the selection, so a drag can
start there; pressing one that is not selects that clip alone. A dragged clip keeps its exact start until it has moved half a grid step sideways, so one off the grid keeps its place going to another track; from there on it lands on the grid (Alt: free). Dragging a clip of the selection
moves all of it by the same beats, at once (`clip.moveMany {clips, beats, toTrack?, tracksBy?,
toNewTrack?, stack?}`, one undo step, so no moved clip replaces another on the way). Dragged up
or down, a selection on one track goes to the track under the pointer, and a selection on several
tracks moves each clip by as many tracks from its own (`tracksBy`), refused where a clip would
land on a track that cannot hold it. A clip an ARA plug-in (Melodyne) edits, going to another
track, asks first: **Keep edits** takes its edits along and puts the plug-in on that track when it
has none, **Copy as new** starts it there without them (`araEdits`, ADR 0033). Dropped on the empty space under the tracks, outlined there
as **New track** while carried, the clips (moved or copied) go to a new track of their kind made
after the last (`toNewTrack`), in the same undo step.

A click on an empty spot of a lane, or on the empty space under the tracks, clears the clip
selection, the time selection (the one a click on the loop brace makes over every track among
them) and the take pieces picked (a double-click there still makes a clip, › Making an empty
clip). The track
selection stays, so the detail area shows the selected track's devices (or its hint); it does not
close or hide the detail area ([clip editor](ui-clip-editor.md) › Least height and closing).

A clip on a lane tall enough for a name bar (36 px) shows what it holds under its name: a MIDI clip
a line per note, an audio clip its waveform ([components](../design/components.md) › MIDI marks).
On a lower lane, down to the least 20 px, the strip is too thin for either to read, so the clip
shows its name in the body instead (› Clip edges).

In the track headers the same keys work on tracks: a click selects one, Ctrl adds or takes one out,
Shift takes the run of headers between the last one clicked and this one. Ctrl+G groups those.
A time selection goes over to the tracks so picked, keeping its span: a stretch picked (the loop
brace's, say) moves from track to track with clicks on their headers. The edit keys still follow
the header click, the newer act: Delete, like the keys below, acts on the tracks, not on what plays
in the span, until a time selection is painted again.
After a header click Delete removes the selected tracks, not a clip (a clip on the track stays
selected for the detail area until another is picked) and not a device picked before it: the
header click lets go of that pick, and a device picked after it takes Delete again. A click on a
clip or a lane gives Delete back to the clips. In the Launcher view a header click does the same for its track (#690). After a
header click **Ctrl+C**, **Ctrl+X**, **Ctrl+V** and **Ctrl+D** copy, cut, paste and duplicate the
selected tracks, in their order, one undo step each (Tracks, #919). A time selection painted
afterwards, in the lanes or on the ruler, or a click in a lane takes these keys back from the
tracks: they then act on the painted time, until a header is clicked again (#1199). The
header shows its track's color strongly (60 % over the panel); a selected track's is filled
with the selection color every selected header and clip shares, with an outline, its own color
staying in the band down its edge ([Selection color](#selection-color)). Every track has a color of its own: one saved without
(a project from before tracks stored theirs) is given Suhina's fixed color for its place when
the project is opened (orange, yellow, light blue, violet in turn, the same in every theme),
which is not an edit, so a copy of it, a group's color and every view show the same. A track
keeps its color when tracks are added, removed or moved. A new
track gets a color stored as it is made, by Settings › Arrangement › Tracks › **New track
color**: *By clip type* gives an audio track Suhina's audio color (orange `#FF9939`) and every
other track its MIDI color (light blue `#57C0FF`); *One color* gives every new track the MIDI
color. A new clip takes its track's color, or with **New clip color** › *By clip type* the
MIDI or audio color for its content. These colors are Suhina's own, never the theme's, and the
CLI and MCP give them too. A track's color is saved as `"color": "#RRGGBB"`, the final color.
*Not yet:* a palette slot for a color picked from a palette (#1025), saved beside `color` as a
key of its own, so that the files read today keep reading. A track never takes its color from its place, so tracks made one after
another can share a color.

## Clip colors

A clip is drawn in its color: the name bar along its top in full color, the body a lighter
shade of it, its notes or waveform in ink that reads on it (dark on a light color). A clip with
no color of its own (`Clip::color` is `None`) shows its track's, so a new clip takes the
track's color and follows it. Moved to another track, a clip keeps the color it showed
(`clip.move` and `clip.moveMany` take `color`). The track menu's *Assign track color to all
clips* (`clip.setColor {track, color: "none"}`) hands every clip of the track back to the
track's color; *Assign track name to clips* (`track.renameClips`) names them after the track. The track
headers are tinted with their track's color; a selected one takes the selection color.

A clip on a lane at least 36 px tall has a name bar along its top. By default (Settings ›
Arrangement › *Moving a clip*: **Name bar**, `clip_drag = name_bar`) a drag from the name bar
moves the clip (a hand cursor) and a drag from its body below paints a time selection (a text
cursor) over the tracks it crosses. **Lower half** (`clip_drag = halves`) splits the clip in two
instead: its upper half paints time and its lower half moves it. An empty spot of a lane is split
in two either way: its upper half paints time, its lower half draws a rectangle that picks whole
clips and paints no time. A clip on a lane under 36 px moves from its lower half. Either drag
held past the lanes' edge (left, right, top or bottom) scrolls them that way on every frame, the
further past the faster (up to 30 px a frame), and its start stays where the drag began. The
rectangle picks every clip it reaches, also those that were out of view when it began (#691).

A click on a clip's name bar picks the whole clip. A click in its body picks it too and sets the
play start where it was clicked, on the grid (Alt: free), as a click on an empty spot of a lane
does; a thin line (the insert marker) shows it in that lane while the play start is there, also
while the transport plays and the playhead moves on. A clip picked this way is not lit but
outlined, so the clip the detail area shows and Delete takes is plain to see; a clip picked whole
is lit. The grid's lines show through a clip's body in its own color, under the waveform: a
tenth of the way from the body to its ink between beats, a fifth on the bars, enough to place an
edit or an envelope point by eye against the lanes' grid (Settings › Arrangement › *Grid in clips*, `clip_grid = on | off`,
on by default). With *Ctrl+drag selects time
over clips* on, a plain drag moves clips and Ctrl paints time.
Ctrl (Cmd) held as the drag begins copies the clips instead (Shift when Ctrl selects time):
they stay, and copies with contents of their own go where they are dropped (`clip.moveMany`
with `copy`), the cursor showing the copy sign; while dragging, the originals stay drawn and the
copies show where they will land. Dragging a selection draws every clip of it where it goes. A time selection is drawn in the
selection color ([Selection color](#selection-color)) over its tracks' rows, under their clips,
and over the stretch of each clip's body under it, the clips' name bars keeping their own color;
the grid's lines are drawn over the fill in an ink that reads on it,
with a line at each edge and a bar along the ruler; the take and automation lanes under the tracks
are lit in `time-selection`'s color. With Selection color › Clip's own color, and in one row
of a stack, it is drawn in the accent over the clips instead.

Stacked clips keep their sub-rows: a clip of a stack deleted or moved away leaves the others
where they were, an empty row between them staying until the rows above it empty too. A new clip
inside the span a clip had on the same track (a split's parts) takes that clip's row (#703).

**Waveform zoom.** A thin slider at the outer edge of the header column's top corner, by the
ruler, draws every audio clip's waveform in the Arrangement larger, ×1 … ×16: one zoom for all
tracks, the display only, never the sound or a clip's gain. Drag it up or down (thirty points
double it), scroll over it a step at a time (×1.25), double-click it for ×1; Ctrl+Alt+Up and
Ctrl+Alt+Down step it too. It is kept as a setting (Settings › Arrangement › *Waveform zoom*,
`waveform_zoom`, the factor).

**Swing.** On the same lower line of the corner, opposite the waveform zoom, a **Swing** slider
sets the project's swing, 0 to 100 %, which every MIDI clip without a swing of its own plays with
([swing spec](swing.md); `transport.setSwing`). It is left out when the corner is too narrow for it
beside the zoom.

The **Hide FX tracks** button in the header column's top corner, by the ruler, takes the FX
tracks' rows out of the view and **Show FX tracks** brings them back; it is kept as a setting
(Settings › Arrangement › FX tracks, `arrangement_returns`). Main's row stays. While the project has a bus,
**Hide buses** and **Show buses** beside it do the same for the buses' rows (Settings › Arrangement › Bus tracks, `arrangement_buses`). How many FX tracks a new
blank project starts with, none, 2, 4 or 6, is Settings › Arrangement › FX in new projects (`new_project_returns`, #898,
[ADR 0010](../decisions/0010-project-files.md) › 8).
The FX tracks at the end, along the bottom ([their place](fx-tracks.md)), have a track's header: volume and pan, the on switch and solo,
the menu, automation lanes under them (shown with the header's button), a click to select them
(the detail area shows their devices) and a top edge that sets their height (tall enough for
volume and pan by default): the fixed rows sit along the bottom, so they grow upward, as the
pointer goes. In a short view they take at most half the room under the rulers: Main's row and
lanes keep the bottom, and the wheel over the returns scrolls them in the room above it (#1798).
The main track's row has a volume bar that a drag sets (`mixer.setMainVolume`, heard
while dragging, one undo step), and its top edge sets its height the same way. A click on its
header selects Main, so the detail area shows its devices, and a double-click also opens a hidden
detail area on them, as a track's header does (#1800); devices dropped on the row go onto it;
and its envelope button shows Main's automation lanes under the row (its volume, pan and mute,
and its devices' parameters), which play (#687, [ADR 0004](../decisions/0004-built-in-devices.md) ›
Amendment: a chain on the main channel). Commands on devices and lanes name Main `"main"`.

## Clip edges

With several clips selected, an edge dragged on one of them moves the same edge of every selected
clip by as much, each within its own limits (`clip.trimMany`), and every one is drawn at its new
length while the drag goes on, not only once it is let go. A fade's length dragged on one of them
moves every selected audio clip's fade by as much, and its curve handle gives every selected
audio clip's fade on that side the same curve (`clip.shiftFades` with `curve`), all as one undo
step. A moved or trimmed selection is drawn where it went until the project has it, so it does
not show its old place for a frame or two after the button comes up; while the selection is
moved, the clips' fade handles and edges go with them (with the copy key held they stay on the
clips, which stay).

A clip's left and right edges are handles (below the fade handles of an audio clip). Dragging one
moves that edge on the grid (Alt: free, as for every other drag) and the clip is drawn at its new
length as it goes; it never gets shorter than a grid step (a 16th of a beat with Alt or no grid).
Let go, it is
`clip.trim {track, index, start?, end?}`:

- The left edge moves the content with it, so what plays stays where it was; it goes no earlier
  than the content's start.
- A clip that does not loop ends at most where its audio ends; a MIDI clip can be made as long as
  wanted, its content growing with it.
- A looping clip goes on as far as its edge is dragged, its loop repeating: its right edge into
  later passes, its left edge back into earlier ones (to the song's start). Its repeats are
  drawn as the clip itself, in its color, one color all along; where each pass starts it has a
  small notch at its top edge and a continuous vertical line in the leading edge's shade, so the repeats read as
  blocks even in an empty clip (#700). A MIDI clip's notes, and an audio clip's waveform, are drawn in
  every pass, also while an edge is dragged: the passes a left edge is dragged back over show as
  the clip will play them, their notes, waveform and pass marks, before the button is let go.
- On a lane too low for a name bar (under 36 px), a clip shows its name in its body, the track's
  name when the clip has none, and neither notes nor a waveform: the strip is too thin for them to
  read. On a taller lane the name stays in its bar, and a MIDI clip's notes, a row per pitch the clip
  uses (the keys between take no room), give way once the strip under the name leaves a row under
  a point (rows under 2 points let the 2-point notes overlap a little). Only the pitch rows decide:
  however far the view zooms out in time, the notes stay drawn, running together into a band where
  they are dense, so a clip with notes never looks empty. An audio clip keeps its waveform. One or
  the other is drawn, never the name over faint notes.
- The right edge is one handle over the clip's full height; there is no separate loop handle
  at the corner (#700). The loop is turned on in the clip column (› Clip column in
  [ui-clip-editor.md](ui-clip-editor.md)) or with `clip.setLoop`, and a looping clip's edge then
  draws out its repeats.

With Shift held, or Ctrl and Alt (Settings › Arrangement › *Ctrl+Alt-drag on an edge stretches
audio*, on by default), an
audio clip's edge stretches its audio to the new length, its pitch kept: `clip.stretch {track, index, start?, end?}` scales the clip's warp markers and its gain
envelope (an unwarped clip is warped first) and gives the clip a content of its own when another
clip plays the same, as the content's length in beats changes. The clip is drawn stretched while
the edge is dragged and stays drawn so once let go, until the project has the new length: drawn
unstretched in its new extent for those frames, its waveform flashed at its old scale. With the setting on, the pointer resting on an audio clip's edge shows a tooltip that says so:
*Drag to trim the clip. Shift-drag stretches its audio with the edge* (#1185).

**Each audio clip is its own.** Its gain, gain envelope, transpose, warp and warp markers are the
clip's: a duplicate, a pasted copy and a split's parts start with the same and change apart, and
the gain field on a clip changes that clip only ([clip panel](clip-panel.md),
[ADR 0035](../decisions/0035-clip-gain-envelope.md)). The gain envelope is drawn on the clip's
waveform while the clip panel's Envelope switch is on (› Gain envelope there).

A time selection over a clip and empty time, consolidated (Ctrl+J), becomes one clip over the
whole span, its empty part silent.

## Fitting the timeline

Right-click the bar ruler and choose **Show all clips** to fit the song horizontally without
moving playback or the start marker. While stopped, double-clicking the bar ruler also fits
the song and restores the marker to its position before the first click. During playback
the first click sends the seek immediately, subject to launch quantization. The second
click of a double-click does nothing during playback. Both clicks must land on the same control,
even when the window receives both clicks in one frame. In that case, while stopped, the ruler
fits the song without moving the marker at all. A click on the brace and a click on the ruler
each act separately. These clicks and the fitting menu also work on a time-signature change line.

## Time selection

A drag with Shift, in a lane or on the ruler, goes on from the time selection there is: it holds the time and the tracks of both. A time selection is a span of beats over some tracks; the keys then act on what plays inside it,
not on whole clips. It is made by:

- a drag from an empty spot of a lane (the rectangle's tracks and beats);
- a sideways drag on the ruler selects that time over every track. A vertical drag instead zooms
  around the beat at the press, down to zoom in and up to zoom out. A magnifier follows the pointer
  during zoom. The first direction holds
  until release, so zooming leaves the selection and play start alone;
- over a clip, as Settings › Arrangement › *Moving a clip* and *Ctrl+drag selects time over
  clips* say: off (the default) a drag from the clip's body selects time and the clip moves by
  its name bar (with **Lower half**, from its upper and lower half); on, a drag with Ctrl held
  selects time anywhere and a plain drag moves the clip.

Its edges are on the grid (Alt: free). A click on a clip, or moving one, ends it, so clicked
clips act whole again (Ctrl+A, Shift and Ctrl clicks still pick whole clips).

With a time selection:

| Key | Command | What it does |
|---|---|---|
| Delete | `range.delete` | Removes what plays inside, the tracks' automation inside too (its values at the edges kept); clips crossing an edge keep their parts outside it, and the gap stays. |
| Ctrl+X | `range.cut` | Copies what plays inside, cut to it, and removes it. |
| Ctrl+C | `range.copy` | Copies what plays inside, cut to it, with the tracks' automation over the whole span; Ctrl+V puts it back on its own tracks from the play start marker. |
| Ctrl+V | `clip.paste {start}` | A copy from several tracks goes back to its own tracks, from the play start marker. |
| Ctrl+E | `range.split` | Splits the clips at both edges: the span becomes clips of its own. |
| Ctrl+D | `range.duplicate` | Puts a copy right after the span on the same tracks, the tracks' automation over the whole span with it; the selection moves onto the copy. |
| Ctrl+J | `clip.consolidate` | Consolidates the span on each of its tracks. |

Each takes `{tracks, start, end}` and is one undo step. A span painted in one row of a stack lights
that row only, and every key above acts on that row's clips alone, the other rows left as they are
(#701): the window names them in `clips` (clip ids), which each `range.*` command and
`clip.consolidate` take. Ctrl+D's copy there replaces only that row's clips it covers (the window
names the row's clips under the copy in `clips` too), landing over the other rows' clips without
changing them (over a take it replaces what it covers, as anywhere). Like a copied clip, it
stacks, replacing nothing, when the stacking setting for the kind of every clip it copies is on
(`stack`). In one row of a stack the tracks' automation is not cleared or laid over the whole
span: Delete leaves it, and copies carry the automation under the row's clips only. Closing the gap (deleting the time
itself) is not built yet.

## Duplicating and deleting

`clip.duplicate {clips, stack?}` places copies of the named clips right after them as one block:
each copy is moved by the span from the first clip's start to the last one's end, over every
track at once, so the copies keep their places among each other and never land on the clips they
copy (one clip goes right after itself; #1206). They replace what they cover unless stacked, as a moved clip does (the window stacks when the setting for the
clip's kind is on); `clip.delete {clips}` removes them. Both take a list of `{ track, index }` as
`project.clips` lists them, at least one, and make one undo step for the whole list
(`clip.delete` also takes one clip as `{track, index}`, or a slot's clip as `{track, scene}`). In the
Arrangement view a clip's right-click menu has both, and Mute, and they act on the whole
selection when the click fell inside it, else on the one clip. The keys Ctrl+D and Delete do the
same for the selection. Points selected on an automation lane are deleted by Delete before any
clip; selecting a clip ends a selection of points, and selecting points ends the clips' selection
([automation](automation.md#in-the-arrangement-view)).

### Linked copies

A duplicate is independent: the first edit through a clip whose content another clip also plays
gives it its own copy of the content (copy on write, ADR 0001). A **linked copy** keeps one content
on purpose (#1414): `clip.duplicate {clips, linked: true}` (the menu's **Duplicate linked**)
places copies that play the clips' content and marks the content linked, so an edit to the notes
or audio through any of them, or through the original, changes them all, with no copy on write.
A clip of a linked content that another arrangement clip plays too shows a mark of two chain
links in its lower right corner, and its name reads ", linked" to a screen reader.

`clip.unlink {clips}` (the menu's **Unlink**, shown on a linked copy) gives each named linked clip
its own copy of the content as it is now; the other clips stay linked. A content left with one
clip is no longer linked. A clip that is not linked is left as it is. One undo step.

`clip.link {clips}` (the menu's **Link**, shown when the clips the menu acts on play the same
notes or audio, every lane and the length alike, from contents of their own) makes them play the
first clip's content, marked linked; a content no clip, slot or take plays any more goes. Clips
that play different material are refused, so no edit is lost. One undo step.

An ordinary duplicate, a paste and a drag copy of a linked clip are independent at once: they get
a content of their own, so they never join the link unasked. A split's parts keep playing the
content from where it was cut, so they stay linked copies. Placement properties (start,
length, offset, loop, fades, gain envelope, color) stay each clip's own, as for any clip. The
project file keeps `linked` on the content ([format](suhina-format.md) › Parts). An imported
`.flp` pattern placed several times comes in linked ([FLP mapping](flp-model-mapping.md)).

## Automation lanes

Under a track, the lanes of its automation, shown and hidden with the envelope button on its
header; a track's row grows by their height, and the next track moves down. Their gestures are
in the [automation spec](automation.md#in-the-arrangement-view).

## Making an empty clip

`clip.create {track, scene? | start?, length?, stack?}` makes an empty clip, one bar long, named
after its kind (a "MIDI clip" or an "Audio clip"), on a track that holds clips: MIDI on a track
that plays notes, an "Audio clip" with no file yet on a track that plays audio and not notes; an
audio clip so far plays silence until a sample is dropped on its slot or lane. A group or a return
is refused. It goes either in clip slot `scene` (from 0, an existing scene; the slot must be
empty), where it loops over its length, or at beat `start` in the arrangement (0 up to the
engine's last beat), where it replaces what it covers unless stacked, as a pasted clip does.
`length` is in beats, one bar by default (four beats in 4/4, three in 3/4): in the arrangement the
bar of the time signature at `start`, so after a time-signature change it is that bar's length; in
a slot the bar of the start signature. It is more than 0. It is one undo step and returns the
track and the scene, or the start and the clip's index as `project.clips` counts it.

In the Arrangement view a double-click on an empty spot of a lane that holds clips makes one a bar
long, starting at the grid line before the pointer (with Alt, exactly at the pointer), and selects
it; it stacks when the stacking setting for the track's kind is on (MIDI stacking, or audio
stacking). A double-click on a clip is the clip's own. In the Launcher view a double-click on an
empty slot makes one there ([Launcher view](ui-session-view.md) › Clip slots).

Both double-clicks follow one setting, Settings › Arrangement › **Double-click makes a clip** (On by
default, saved as `double_click_clip`). Off, a double-click on an empty spot of a lane, or on an
empty slot, does nothing: no clip, and the selection stays as the first click left it.
`clip.create` sent any other way (the command line, MCP) is not affected.

## Copy, cut and paste

`clip.copy {clips}` keeps a copy of the clips named in `clips` and what they play; `clip.cut` also
deletes them; `clip.paste {track, start, stack?}` places the copies on a track that takes their
kind, replacing what they cover unless stacked. The earliest copied clip lands on `start` and the
others keep their distance from it, so a copied run pastes as a run. The pasted clips play their own
copy of the content, so editing one does not change the other. The window's keys paste after the
selected clip, or at the playhead on the selected track ([shortcuts](../shortcuts.md)), and stack
when the stacking setting for the clip's kind is on, like a moved clip. A clip's right-click menu
has Copy.

The clipboard is shared with the clip slots ([clip launching](clip-launching.md) › Clips between
the arrangement and the slots): `clip.copy {track, scene}` copies a slot's clip, which pastes
onto the arrangement like any other, and `clip.paste {track, scene}` puts the copied
arrangement clip into a slot; a slot holds one clip, so with several copied that paste is an
error. Copying with `clips` and `scene` together, or neither, is an error, and so is pasting with
`start` and `scene` together, or neither; `start` is at most 120000 beats.

**Dragging into a slot, and back.** A clip dragged in the Arrangement view and held over
**Launcher** in the control bar for half a second switches the view; let go over a slot and the
clip is copied into it, the arrangement left as it was. A slot's clip dragged and held over
**Arrangement** lands on the lane under the pointer, at the beat on the grid, as a copy that
replaces what it covers unless stacked. Both are `clip.copy` then `clip.paste`
([Launcher view](ui-session-view.md) › Between the views).

## Clips off

`clip.setEnabled {clips, enabled}` turns clips on or off: an off clip plays nothing and does not
sound in a render, so it works as a clip mute. An off clip, and every clip on a muted track, is
drawn grey whatever its color, so it never reads as a darker shade of a clip that plays (#1393):
the user-agent sheet's `arrangement clip[muted]` background (`#A9A6A0`, `#BDBAB4` with
`[selected]`), which a theme restyles with a rule of its own; the rule is the Arrangement's, so a
deactivated Launcher clip keeps its own look
([theme skins](theme-skins.md) › The user-agent sheet). Its color stays in the project and comes
back when it plays again; while it is grey it stays down the clip's leading edge, so the clip is
still known by it, and its notes and waveform step back. The two kinds of muted clip differ:

- **A clip turned off itself** is grey to its name bar, with a mute mark (a ring crossed by a
  slash) before its name, in the name's ink on the bar as it is drawn (a theme's `clip-name`
  background and color included). The mark tells it from a clip whose color is grey. A clip
  too low for a name bar shows its name in its body, and the mark goes before that name on its
  line, the name starting after it, so a low lane tells the two kinds apart too; a clip too small
  to hold it has none.
- **A clip that plays on a muted track** keeps its color in its name bar, as it has it when the
  track plays, and has no mark: the track's header says the track is off.

A muted clip never shows as playing. The 0 key turns the selection off,
or back on when nothing in it plays; a clip's menu says Mute or Unmute for the clip it fell on.
## Splitting

`clip.split {track, index, at}` cuts an arrangement clip in two at song position `at` (beats from
the beginning), which must be inside the clip (not on its edges). It is one undo step and returns
both parts' indices (`first`, `second`).

- **Both parts play the same content** (one content in the pool, as before the cut), so editing
  the notes of one changes the other, as for a duplicated clip; the audio's gain, envelope, pitch
  and warp are each part's own (#742), and each part plays its own stretch of the envelope.
- **The second part carries on from where the clip was at the cut:** its start marker
  (`offset`) is the content position the clip had reached there, following the loop (a clip
  whose start marker is at or past the loop end starts at the loop start) and, for a transposed
  audio clip that is not warped, the faster or slower speed it moves through its file at
  (`2^(transpose / 12)` content beats per beat). Loop, warp markers, warp mode, gain, envelope and
  transpose are the clip's, and both parts keep them as they were.
- **Fades:** the first part keeps the fade-in and the second the fade-out, each with its shape
  and curve; there is no fade at the cut (a zero-length fade, so only the engine's 2 ms click
  guard is there). A fade longer than its part shrinks to fit it, as when a clip is shortened.
- **Notes across the cut end there.** A note that starts before the cut belongs to the first
  part and is cut at its end; the second part does not start it again (notes are not picked up
  mid-way, as when playback starts inside a clip). Notes that start at or after the cut play in
  the second part.

**The renders before and after a split are the same,** sample for sample, for a MIDI clip with
no note across the cut. An audio clip differs only around the cut: within the click guard on
both sides (2 ms), and for a warped clip, whose second part starts its time-stretcher at the cut
without the audio before it, very slightly for its first moments, as when playback starts there
(Play position).

`clip.splitAtTransients {clip | track + index, transients?}` cuts an arrangement audio clip at
every song position inside it where a note start of its file plays (the note starts
`clip.transients` lists, [audio editor](ui-audio-editor.md#reading-the-markers-and-the-note-starts)):
a looping clip is cut each time the loop comes round to one. Every cut is the cut of `clip.split`,
all of them one undo step, and no warp marker is added. It answers `{clips, ats}` as `clip.split`
with `ats` does: the parts' clip ids in order, the first the clip itself, and the song positions
cut at. A clip none of whose note starts plays inside it is left as it is (`ats` empty, `clips`
the clip alone). At most 1024 cuts are made: a clip with more is refused, and a shorter clip is
split instead. A slot's clip and a clip without audio are refused.

In the Arrangement view **Ctrl+E** splits the selected clip where its body was clicked (the
play start marker that click put there, on the grid; Alt: free), playing or stopped, never at
the playhead (#1186); when the clip was picked without a click inside it (by its name bar, a
rectangle, Ctrl+A), nothing happens and a hint in the status bar asks for one. A clip's right-click
menu has **Split here**, which cuts where the clip was right-clicked, on the grid clips snap to
at that zoom (Alt held while right-clicking: exactly there).

## Consolidating

`clip.consolidate {track, start, end}` turns the range `start … end` (beats) on one track into
one new clip there. It is one undo step and returns the clip's `index`, and for audio the `file`
written.

- **What is in the range:** the enabled clips on the track's lane that overlap it, or with
  `clips` (clip ids) only those: a time selection painted in one row of a stack consolidates that
  row's clips and leaves the other rows as they are. A clip reaching in from before or past the
  range counts with the part inside it; clips outside are unchanged. As with a split, a note that starts before the range is left out.
- **MIDI clips** are joined: the new clip's content holds every note the clips play inside the
  range, where it sounds (after start markers, loops and clip ends are applied), each cut where
  its clip ends or the range ends. Gaps between clips are silent.
- **Audio clips** are rendered: the track's clips play through the engine's renderer
  (`suhina_engine::render_track`, the same `process` as playback) with their own gain, fades,
  warping and transpose, but no devices, no track volume, pan or mute and no other track, at
  unity gain, straight through: the arrangement's loop region does not wrap it. Gaps are silent. The audio is written as a 32-bit float stereo WAV file to a
  folder **`Consolidated`** next to the project file, named after the track and the bar the range
  starts on (`3 Audio bar 5.wav`; ` 2`, ` 3` … are added when that file exists), at the highest
  sample rate of the files rendered. The new clip plays that file unwarped, at gain 0 dB, without
  fades. A project that has not been saved has no folder for it, so the command asks to save it
  first. Undo removes the clip but leaves the file on disk.
- **The new clip** starts at `start`, is `end − start` long, has its start marker at 0, no loop
  and no fades, and replaces what the range held (the clips under it are shortened, split or
  removed as for a clip placed there, whatever the stacking settings). Its content is named
  after the first clip's.
- **Refused:** a range that is empty, negative, past 120 000 beats or longer than an hour of
  audio from the earliest clip in it; a range with no clips; MIDI and audio clips together; a
  clip that plays on other tracks (a shared pattern); an audio clip that has a live ARA editor
  (render its ARA stage to audio first, so its edits are printed before it is joined).

The render of the project before and after a consolidation is the same, apart from the click
guard at the range's edges when audio is playing there, since the new clip starts and ends
there. An audio clip consolidated plays at the tempo it was rendered at.

In the Arrangement view **Ctrl+J** consolidates the selected clips on the track of the clip
clicked last: the range runs from the first one's start to the last one's end, so the clips
between them and any stacked over them are joined too. Selected clips on other tracks are left
as they are. A clip's right-click menu has **Consolidate**. Consolidating a single clip makes its
loop, start marker, fades and warping one plain clip. With a time selection, Ctrl+J consolidates
the selected time on each of its tracks instead ([Time selection](#time-selection)).

## Reverse

**Reverse audio** in an audio clip's menu, and the **Reverse** switch beside **Warp** in the clip
panel, play a clip backwards (`clip.reverse`); the same again plays it forwards.

- The audio is written backwards to a new 32-bit float WAV in the `Reversed` folder next to the
  project file (`<name> reversed.wav`), so the project has to be saved first. The source file is
  never changed, and a clip reversed again goes back to it, also after the project is saved and
  opened again. With the source file gone, the reversed one is reversed instead.
- What sits on the content's beats turns with the audio: warp markers, the gain envelope, the loop
  and the start marker. The clip plays the same part, backwards, in the same place with the same
  length. Fades stay at the clip's edges. A gain point past the file's end is not kept: the
  envelope is cut at the end, at the level it has there.
- Two loops cannot be said backwards, and a clip with one is refused: a start marker before the
  loop (the lead-in would be lost), and a loop that ends past the file's end (it would get
  shorter).
- An arrangement clip that ran past the end of its file would now start with that silence: it
  starts where the sound does instead, and is that much shorter.
- With several clips in the menu, each audio clip turns round; the panel's switch leaves all the
  picked audio clips the way the shown one is switched to. Linked copies turn together. Either is
  one undo step.
- A clip edited by an ARA plug-in is refused; consolidate it first. So is a clip on a frozen
  track. A refusal leaves no new file.

## Fades

An audio clip on the arrangement has a **fade-in** and a **fade-out**, each a length in beats
(`Clip::fade_in`, `Clip::fade_out` in the model; 0 is no fade). Both are at least 0 and together
at most the clip's length; a project that breaks this does not validate
(`ValidationError::BadFades`), so a renderer refuses it instead of guessing.

Each fade also has a **shape** and a **curve** (`Clip::fade_in_curve`, `Clip::fade_out_curve`:
a `FadeCurve` of a `FadeShape` and a number). The default is linear with curve 0 at both ends,
so a project without them sounds as it did before shapes existed.

`clip.setFades {track, index, in?, out?, inShape?, outShape?, inCurve?, outCurve?}` sets any of
them, lengths in beats; one undo step. It refuses a negative length, fades together longer than
the clip, an unknown shape, a curve outside −1 … +1, a MIDI clip, and a call with none of them.
With `scene` instead of `index` it sets the fades of the clip in that track's launcher slot
([clip launching](clip-launching.md) › Clip fades).
`project.clips` lists each clip's `fade_in` and `fade_out` and their shapes and curves
(`fade_in_shape`, `fade_in_curve`, `fade_out_shape`, `fade_out_curve`).

**Shapes.** Over a fade, `t` runs from 0 at its silent end to 1 at full level: `t = beats /
fade_in` for the fade-in, and `t = (length − frame − beats) / fade_out` for the fade-out, where
`frame` is the length of one frame in beats. A fade-out is therefore the mirror image of a
fade-in with the same shape. The shape gives the gain `s(t)`:

| Shape | `s(t)` | At ½ | Character |
|---|---|---|---|
| `linear` | `t` | 0.5 (−6 dB) | Straight line in amplitude |
| `equal_power` | `sin(π t / 2)` | 0.707 (−3 dB) | A fade-out and a fade-in of the same length over each other keep the power constant |
| `fast` | `1 − (1 − t)²` | 0.75 | Rises quickly, then levels off |
| `slow` | `t²` | 0.25 (−12 dB) | Stays low, then rises |
| `s_curve` | `t² (3 − 2t)` | 0.5 | Flat at both ends, steepest in the middle |

**Curve.** The curve `c`, −1 … +1, bends the shape: `gain = s(t)^(4^(−c))`. At 0 the gain is the
shape exactly; +1 raises it to the power ¼ (a faster start, a logarithmic feel), −1 to the power 4
(a slower start, an exponential feel). Every shape and curve gives 0 at `t = 0` and 1 at `t = 1`,
and rises in between.

On the frame `beats` into a clip of `length` beats the clip's gain is

```text
fade_in_gain  = gain(fade_in_curve, min(1, beats / fade_in))                      (1 when fade_in is 0)
fade_out_gain = gain(fade_out_curve, min(1, (length - frame - beats) / fade_out)) (1 when fade_out is 0)
gain          = fade_in_gain × fade_out_gain × click guard
```

The fade-in counts the time before the frame and the fade-out the time after it, so the first and
the last frame are both silent. The click guard is the engine's 2 ms linear ramp at both ends of
every audio clip, counted the same way, and the fades multiply with it rather than replacing it. The engine works it out per frame from the clip's
start and end in frames (`audio::Fades`), so fades are sample-accurate and the same in offline
renders and real-time playback, unwarped (direct reader) or warped (time-stretched): the envelope
is applied after the stretcher. A fade follows the tempo, since it is in beats: through a tempo
change its length in time is what the [tempo map](tempo-map.md) makes of its beats. Fades belong to
arrangement clips; a launched clip plays with the click guard only.

When a clip is shortened or split because another clip is placed over it (below), its fades are
fitted to what is left: a split clip's first part keeps the fade-in and the second part the
fade-out, and fades longer together than the part shrink in proportion.

In the Arrangement view an audio clip shows its fades as a line over the waveform, from the
clip's bottom corner to where the fade ends at the top, following the fade's shape and curve,
and the waveform is scaled by the fades.
While the clip is hovered or selected, a small square **handle** sits at its top-left corner
(fade-in) and top-right corner (fade-out); with a fade, the handle sits where the fade ends. A
horizontal drag sets the fade with its end on [the grid](#the-grid) (Alt held: free), up to the other fade;
the clip's own edge and the other fade snap like grid lines, so a clip that does not start or
end on the grid can be faded over its whole length; the clip shows the fade while it is dragged, and letting go runs `clip.setFades`. A
double-click on a handle removes that fade. A right-click on a handle opens a menu of the shapes,
with the fade's shape checked (the handles stay while it is open, on a clip that is not selected
too, and where a short fade-in's handle lies over the Edit gain envelope button the handle takes
the click); choosing one runs `clip.setFades`. Under them **Reset fade** takes
the fade away and sets its shape and curve back to the defaults (linear, 0), one `clip.setFades`. A fade at least 21 px wide has a
second, round **curve handle** on its line half-way through the fade. Dragging it up or down
moves it with the pointer: the curve becomes the one whose line passes through the handle (up
for +, down for −), until it reaches −1 or +1, the line following live, and letting go runs
`clip.setFades`; a double-click sets the curve back to 0. The view draws the fades per pixel
with `t` in beats (`length − beats` for the fade-out), without the one-frame term above, which
is less than a pixel at any zoom. Measurements are in
[components](../design/components.md) › Arrangement view.

### What fades cost the audio thread

The engine works out each frame's gain inside a fade from its shape and curve: a curve other
than 0 is one `powf` per frame (its exponent is worked out once per clip), equal power one `sin`.
Past the fade nothing is computed. Measured 2026-10-13 on a 4-core Xeon at 2.8 GHz (a cloud
container), release build, `crates/engine/src/fade_cost_tests.rs`: 64 audio tracks of 16
back-to-back clips, each faded in over its first half and out over its second, so every frame of
every track is inside a fade. 512-frame blocks at 48 kHz, budget 10.67 ms; the fastest of three
runs. A second run gave the same figures within about 10 %.

| Fades | Mean block | Load | 99th percentile | Per frame, `Fades::gain` alone |
|---|---|---|---|---|
| none | 447 µs | 4.2 % | 1.27 ms | 8 ns |
| linear, curve 0 | 476 µs | 4.5 % | 1.42 ms | 9 ns |
| S-curve, curve 0 | 480 µs | 4.5 % | 1.51 ms | 11 ns |
| equal power, curve 0 | 588 µs | 5.5 % | 1.83 ms | 19 ns |
| linear, curve ±1 | 839–881 µs | 7.9–8.3 % | 2.46–3.04 ms | 31 ns |
| fast +0.5, slow −0.5, S-curve +1 | 931–952 µs | 8.7–8.9 % | 2.61–3.50 ms | 33–35 ns |
| equal power, curve ±1 | 1.13 ms | 10.6–10.7 % | 2.91–3.09 ms | 47 ns |

A curve adds about 22 ns per frame per clip inside a fade; at 48 kHz that is about 0.1 % of one
core for each clip that is fading at the time. The worst case above, 64 tracks all inside curved
equal-power fades at once, adds 6.5 points of load and stays well within the budget. A project
fades a few clips at a time, so the cost is not worth a cheaper curve, and the engine keeps the
exact `powf`. A lookup table was weighed and left out: near the silent end, `t^¼` (curve +1)
rises too steeply for a table of reasonable size to stay within 10⁻⁶ of the exact gain, which the
fade tests check. Measure again with
`cargo test --release -p suhina-engine fade_cost -- --ignored --nocapture --test-threads=1`.

## Start marker and loop

A clip plays from its start marker (`Clip::offset`, in content beats) and, with a loop, around
the loop from then on. Live keeps the start marker inside the loop: moving the loop moves the
marker with it ([als-format](als-format.md) › Markers). **Suhina:** a project whose start marker
is at or past the loop end starts at the loop start, in every reader alike (notes, audio read
directly or time-stretched, and launched clips).

## Play position

The transport starts from the **play start marker**, a position in beats (0 when a project
opens). While stopped, the playhead sits on the marker. Setting the marker and moving playback
are two actions (#657): a click in the tracks' area (an empty lane, a clip's body) sets the
marker, on the grid (Alt: free), and never moves playback while it plays; a click on the ruler is
a seek, which while playing waits for the next launch boundary (`transport.jump`).

**A painted time selection** (over the lanes or along the ruler) moves the marker to its start when
the button goes up, so Play starts there (#937), even with a clip still picked whole. While playing, the marker moves too and playback
goes on where it is (`transport.setStart`), so Stop returns to the selection's start.

**Where other DAWs stand** (their public manuals, October 2026): every one starts playback from a
start position the user sets; they differ on the first Stop.

| | First Stop | Stop again, while stopped | Setting |
|---|---|---|---|
| Live | back to where playback started (the insert marker) | the marker to the start | none |
| Bitwig Studio | stays: the start position moves to the playhead | playhead and start position to the start | none |
| Logic Pro | as the Stop button's menu says: stay, back to the left locator, or back to the last start | to the project start | the Stop button's menu |
| Cubase | back to the start position, or stays ("Return to Start Position on Stop") | back to the start position | Preferences › Transport |
| REAPER | Space: back to the start; Ctrl+Space: stays (pause) | | two keys |

Suhina takes the common ground: Stop goes back to the marker by default, staying put is a
setting, and a second Stop goes to the beginning.

**Commands.**

| Command | Does |
|---|---|
| `transport.setPosition {beats}` | Moves the marker to `beats` (0 … 120 000; a negative, too large or non-numeric value is an error). Stopped, the next `transport.play` starts there. Playing, playback jumps there at once. |
| `transport.setStart {beats}` | Moves the marker to `beats` as `transport.setPosition` does, but while playing, playback goes on where it is; the next start begins at the marker (#657). A click in the tracks' area runs it. |
| `transport.jump {beats}` | A deliberate seek (#657). Playing, playback jumps to `beats` at the next boundary of the global launch quantization (the control bar's value; at once with None), and the marker moves there then; until it does the jump is pending: the ruler marks where it goes and the Play button flashes, a second seek replaces it and Stop cancels it. Stopped, the marker moves there. At 120 BPM in 4/4 with 1 Bar, a seek half-way through a bar waits about a second. A click on the ruler runs it. |
| `transport.play {from?, track?, index?}` | `from: "marker"` (the default): starts the transport from the marker; nothing happens while it runs. Launching a clip or scene while stopped also starts the arrangement from the marker. `from: "clip"`: `track` and `index` (from `project.clips`) name an arrangement clip; the marker moves to that clip's start and the transport starts there, or, while it runs, jumps there as `transport.setPosition` does. A missing or unknown clip, a track without an arrangement lane, another `from`, or `track`/`index` without `from: "clip"` is an error and changes nothing. |
| `transport.stop {return?}` | Stops everything at once. `return: "marker"` (the default): the playhead goes back to the marker. `return: "here"`: the marker moves to where the playhead stopped, so the next start carries on from there. Either way, stopping while already stopped moves the marker to beat 0. |

`launcher.state` reports `start_beat` (the marker) next to `beat` and `position` (the playhead;
bars through the time-signature changes, [tempo map](tempo-map.md)).

**A new audio output.** When the output is opened again (`audio.setOutput`, a device that
reported an error, the chosen device back), the marker stays where it was and, while playing,
playback goes on from the playhead: the engine jumps there without moving the marker
(`LaunchCommand::Locate`), so a later Stop still returns to the marker.

**Launcher over arrangement.** A track whose column launched a clip plays it instead of its
arrangement clips; in the Arrangement view its lane dims, and the ruler shows a
**Back to arrangement** icon at its right end while any lane is dimmed — clicking it runs
`launcher.backToArrangement` ([clip launching](clip-launching.md) › 8).

**Starting inside the arrangement.** From the marker's frame on, the arrangement plays exactly as
it would at that frame of a render from the beginning, with two exceptions: a note that started
before the marker and still sounds there starts at the marker (it is chased), from its attack, as
an instrument cannot begin a sound part-way, and ends where it would have; and a time-stretched audio clip
starts its stretcher at that point, without the audio before it, so it can differ very slightly
for its first moments. Unwarped and re-pitched audio clips that span the marker play from where
they are, sample for sample. The metronome counts from the marker: on a beat it clicks at once,
between beats it waits for the next one. The launcher's beat is the playhead's, so quantised
launches land on the arrangement's bars.

**A jump while playing** ends the notes that sound (with their release) and the audio clips that
play, and plays on from the new beat as a start would: a note that sounds there is chased, whether
the jump moves the marker (a click on the ruler, `transport.jump`) or only the playhead
(`Locate`, when the audio output is opened again); a loop's wrap is not a jump and chases nothing. Launches and a scene tempo that were
waiting are queued again for the next boundary from the new beat. Time-stretched clips are
silent until the stretch worker has caught up with the new place (about one block in practice).

**In the Arrangement view** a click on the ruler runs `transport.jump`: the beat under the
pointer, on [the grid](#the-grid) (Alt held, or the grid `none`: free, to a thousandth of a beat).
The marker is a small triangle hanging from the ruler's lower edge; the playhead is a line through
the ruler and the lanes, at the marker while stopped (measurements in
[components](../design/components.md) › Arrangement view). The Stop button and the play/stop key
pass the setting **Stop** (Settings › Arrangement › Time and play): **Marker** (default) or **Stay**, saved as
`stop = marker | here`.

**Playing from the selected clip.** A clip's start is often where one wants to listen from;
moving the marker there by hand first is a step too many. **Suhina:** the play/stop key and the
Play button pass the setting **Play from** (Settings › Arrangement › Time and play): **Selected clip** (default) or
**Marker**, saved as `play_start = clip | marker` (the older `play_from` key, which every file got as `marker` while that was the default, is read and ignored). Whatever way clips are picked whole (a click on a name bar, a rectangle, Ctrl+A, a paste), the play start marker also moves to the first of them; while playing, playback goes on and the next start begins there. A click where a drag would move the clip (by default its name bar; with the lower half moving it, that half) picks it whole and moves the marker to its exact start, off the grid too, even when it was picked already. A click where a drag would paint time picks it but sets the play start on the grid line nearest the click (the line before it when the nearest is at or past the clip's end), never before the clip's start, and play starts there, not from the clip's start, until the clip is picked whole again.
A loop the clip starts before still catches playback when it reaches the loop's end. With **Selected clip** and a clip
selected in the Arrangement view, they run `transport.play {from: "clip"}` on that clip; with a
time selection painted after the clip was picked, the marker moved elsewhere after the pick (a click on a ruler, a marker or a lane: the clip stays picked, and play starts where the user put the marker until a clip is picked again), no clip selected, or while the Launcher view is shown (where the selection is not seen), they play
from the marker.

Playing from a clip **moves the marker** to the clip's start rather than leaving it where it was.
The marker is where the playhead rests while stopped and where Stop returns, so moving it keeps
what is seen and what is heard the same: Stop goes back to the clip's start, the next Play
(with either setting) starts there again, and auditioning one clip over and over is Space
and Space in turn. Leaving the marker behind would make Stop jump to a place the user did not
start from.

**From the command line** (`suhina-cli play --launcher`): `stop` returns to the marker,
`stop here` stays, `pos <beats>` moves the marker, `play <track> <i>` plays from the start of
the track's arrangement clip `i` (0 first, as `project.clips` lists them). Agents pass `return` themselves; without it,
Stop returns to the marker.

## Markers

A **marker** is a named position on the arrangement's timeline (other DAWs call it a locator or
a cue): a beat from 0 on and a name. Playback jumps to it. A project keeps its markers in beat
order; two can share a beat, and the one added later comes after. A marker is named by its index
in that order, as `project.markers` lists it, so moving one can change its index (the command
returns the new one). Each command can also take `{"id": n}` as its index. The menu and drag
use this stable ID, so a change in beat order cannot redirect an edit. Removing the marker or
pressing Escape closes its menu and discards the draft.

| Command | Does |
|---|---|
| `project.markers` | Lists the markers: `index`, `id`, `beat`, `name`. `project.info` counts them. |
| `marker.add {beat, name?}` | Adds a marker at `beat` (0 … 120 000). Without a name it is "Marker n", n the first number from the marker count up that no marker uses. Returns its index. |
| `marker.move {index, beat}` | Moves a marker to `beat`; it goes after any marker already there. Returns its new index. |
| `marker.rename {index, name}` | Renames it; the name is trimmed and may not be empty. |
| `marker.delete {index}` | Deletes it. |
| `marker.jump {index}` | A transport command, not an edit: runs as `transport.setPosition` at the marker's beat. Stopped, the play start marker moves there; playing, playback jumps there at once. Needs the audio engine, as every transport command does. |

The four edits are one undo step each; a bad index, beat or name is an error and changes nothing.
The project file keeps markers in `arrangement.markers` ([format](suhina-format.md)); a Live Set's
locators import as markers ([.als format](als-format.md) › Locators).

**In the Arrangement view** markers sit in a row of their own under the ruler: a line at the
marker's beat with its name in a tag beside it, cut short where the next marker starts. A click on
a marker runs `marker.jump` and, when a marker comes after it, first makes the loop region from
that marker to the next one and turns looping on (`transport.setLoop {start, end, enabled: true}`),
so a section loops with one click; the last marker only jumps. Dragging it moves it (`marker.move` when let go) on the same grid a
ruler click uses (Alt held: free). A right-click on a marker opens its menu: a field with its name
and **Rename** (or Enter), **Jump to marker**, **Delete marker**. A right-click on the ruler or on
an empty part of the marker row offers **Add marker here**, on that grid, and **Time signature
from bar N** for the bar line nearest the click ([tempo map](tempo-map.md#editing-in-the-window)).
The key **M** (the action
`marker.addAtPlayhead`, in the keymap) adds a marker where the playhead is while playing, and at the
play start marker while stopped.

## Loop region

The **loop region** is a span of the arrangement's timeline, a start and an end in beats, that
playback repeats while **looping** is on. The project keeps the region while looping is off, so
turning it on again repeats the same span. It is separate from a clip's own loop
([Start marker and loop](#start-marker-and-loop)), which repeats inside one clip.

**Playing.** While looping is on and the playhead reaches the loop end, playback goes on from the
loop start on the very next frame: the frame after the loop end's last one is the loop start's
first, whatever the audio block size. The wrap is a jump while playing ([Play
position](#play-position)): notes that sound are released, each key on its own, and the sustain
pedal is lifted, with no all-notes-off (an instrument plug-in takes that as controller changes,
which many apply to the whole block, so it would silence the notes that start in it), notes that start at the loop start or
later play again, and audio clips play on from where they are at the loop start, sample for
sample. The play start marker does not move, so Stop goes back to it as usual. A playhead that is
already at or past the loop end (the play start marker set there, or a jump there) plays on
without wrapping; one before the loop start plays into the region and then repeats it. A loop
region shorter than one sample frame does not repeat. The region is in beats: its ends are turned
into frames through the [tempo map](tempo-map.md) on every pass, so a tempo change inside the loop
keeps the loop's length in beats.

Offline, the same path loops (`render_launches`, the oracle for playback). A render of the whole
arrangement (`suhina-cli render`, the MCP render tools) plays it once from start to end and does
not repeat the region.

**Commands.**

| Command | Does |
|---|---|
| `transport.setLoop {start, end, enabled?}` | Sets the region: `start` from 0, `end` after it, at most 120 000. Without `enabled` looping stays as it was; `enabled: true` or `false` turns it on or off as well. Returns `{start, end, enabled}`. |
| `transport.setLoopEnabled {enabled?}` | Turns looping on or off; without `enabled` it toggles. Turned on when the project has no region, it first makes one over the first 4 bars (in the project's time signature). |

Both are edits, one undo step each; a bad value is an error and changes nothing. `project.info`
reports `loop` (`{start, end, enabled}`, or null without a region). The project file keeps it
under `transport.loop` ([format](suhina-format.md)); a Live Set's arrangement loop imports
([.als format](als-format.md#arrangement-loop)).

**In the Arrangement view** the loop brace sits in a row of its own between the ruler and the
marker row: a bar from the loop start to the loop end, filled in the accent color while looping
is on and only a dim outline while it is off, so which it is reads at a glance (the base sheet's
`loop-region` and `loop-region[checked]`). While looping is on, a line in the accent color runs down every lane, the return tracks and
Main at the loop start and at the loop end, so the region reads in the lanes too; while the
brace is dragged the lines follow it. Dragging along an empty part of the row draws a new region on the grid a ruler click
uses (Alt held: free) and turns looping on. Dragging within 10 px of an end of the brace, outside it or in (in, at most a
third of its width, so a short brace keeps a middle), moves that end, and the pointer is a two-way arrow there; dragging its middle moves the whole
region, keeping its length, and the pointer is the four-way move arrow there. A
click on the brace selects its span in time over every track (a click beside it does nothing);
a double-click turns looping off and keeps the brace in place. While a drag moves the brace or an end of it, the time selection
follows it, on the tracks the selection is on (the selected tracks, with none). A click on the
brace and a drag that moves it also take the play start marker to the loop's start, as a time
selection made on the ruler takes it to its start, so the next play and a paste (Ctrl+V) begin
there. The key **Ctrl+L** (`transport.setLoopEnabled`, in the keymap) and
a right-click on the row (**Turn loop on** or **Turn loop off**) do. With a time selection or clips selected, Ctrl+L
loops their span; pressed again while the loop is on over that very span, it turns looping off.
While the piano roll has the keyboard (after a click in it) Ctrl+L leaves this loop alone, as the
Arrangement's other keys do, and is the clip's own loop instead ([clip editor spec](ui-clip-editor.md)
› Shortcuts).

A time-stretched audio clip plays the loop start at once after each wrap, in real time as offline.
Its stretched audio is rendered ahead (ADR 0003), so it is ready at the loop start before the wrap
comes: a clip that has played out is moved there ahead, and a clip that plays up to the loop end
(a loop drawn over the clip) has a second voice that waits at the loop start while the first plays
to the end; the two take turns at each wrap (#1268). Only a loop shorter than about half a second
can still leave a moment of silence after a wrap.

## Tracks

**Names (#946).** A `#` in a track's name that no digit follows reads as the track's number among
the tracks (returns and Main left out), in every view, message and file name: "# Bass" on the
third track shows as "3 Bass" and follows the track when tracks move. New tracks are "# MIDI" and
"# Audio". A track the user never renamed is named after its instrument with its number
("# FM Synth", shown "3 FM Synth"), or after the preset the instrument was added with ("# Warm
FM Bass"); an effect does not rename it. It gets the new tracks' name back when the instrument goes
or the track becomes an audio track; a name the user chose stays. Commands find a track by its
name as shown ("3 FM Synth") or as written.

At narrow header widths, lanes at least 40 px tall place the name and automation button above
compact track-on, solo, cue, arm and volume controls. The meter stays separate at the right edge.
Pan and sends reappear when the header is widened. Group indentation compresses when necessary
to keep those controls usable, including at the 160 px minimum header width.

Every command that changes the track order keeps each track's Launcher column with it
([clip launching](clip-launching.md#tracks-and-columns)).

| Command | Does |
|---|---|
| `track.group {tracks, name?}` | A new group track takes the place of the first track; the tracks (with what is inside them) follow it, play into it, and it plays where they played. They must all be in the same group, or in none. Grouping tracks already in a group nests the new group inside it. |
| `track.ungroup {track}` | The group goes; its tracks stay where they were and play where the group played. |
| `track.setGroup {track, group, index?}` | Moves a track, a group with everything inside it, into the group track `group` (an id or a name), or out of every group with `"none"`, and its channel plays into that group (the main output for `"none"`). It lands at `index` among the tracks directly in that group (or at the top level), from 0; at the end without `index`, or with one past the end. An FX track or a bus keeps an output it was given ([in a group](fx-tracks.md)). Refused for Main, a target that is not a group, a group into itself or a group inside it, and a move that would nest deeper than the cap. |
| `track.move {track, to}` | Moves a track, a group with everything inside it, to position `to` in the track order. |
| `track.moveTo {tracks, target, placement}` | Moves the selected roots in project order before, inside or after `target` (`placement`: `before`, `inside`, `after`), as one undo step. A selected descendant of another selected track travels with its ancestor exactly once. Inside requires an audio group or presentation folder and inserts the roots as its first children. Before/after use the target's parent, after its entire subtree. Invalid targets, cycles and nesting beyond the limit reject the whole move. Reordering within a parent preserves routing; changing parents follows `track.setGroup`, including the presentation-folder routing contract below. |
| `track.rename`, `track.setColor`, `track.delete` | Name (not empty), color (`#rrggbb` or `none`), and deleting a track with its clips and slots; deleting a group ungroups it. `track.delete` takes one `track` or a `tracks` list, which goes as one undo step: Delete with several tracks selected and **Delete track** on a selected track's menu delete the selection so (#1188). |
| `track.copy {tracks}`, `track.cut {tracks}` | Copy whole tracks for `track.paste`: each with its channel (volume, pan, mute, sends, output, inputs, monitoring; solo is not copied), devices with their parameters and plug-in states, automation, arrangement clips, take lanes and slots, and the clip contents they play; a group with every track in it. Cut deletes them after copying, as one undo step. Main is not copied. The copy reaches every open project, so it pastes in another tab too (#919). |
| `track.paste {after?}` | Adds the copied tracks after `after` (in its group) or after the last regular track, with new ids and clip contents of their own (editing one copy's notes leaves the other alone), a number added to a name a track already has ("Bass 2"), slots fitted to the project's scenes, and sends only to returns the project has. A copied group's tracks play into the new group; the rest play into the group they land in, or Main. |
| `track.duplicate {tracks}` | Copies the named tracks as a copy and paste do. Tracks next to each other in one group (or at the top), a group counted with its tracks, are copied as one block after the last of them, so two adjacent tracks give "A", "B", "A 2", "B 2"; a track apart from the others is copied right after itself (after a group's tracks, for a group). Returns the copies; the window selects them, so the next Ctrl+D copies them on. |
| `track.add {kind?, name?, after?, device?, preset?, voice?, sd?}` | A new audio or MIDI track with its channel, slots and lane, after `after` or after the last regular track. `sd` adds a data-only `.sd` effect to a new audio track; `device.addSd {track, path, position?}` inserts one on an existing track ([browser](browser.md) › Commands, [ADR 0021](../decisions/0021-device-graph-files.md)). |

Clips placed from the browser or dropped from the system's file manager (`clip.addFiles`) replace what they cover in the Arrangement like a
moved clip; they stack when either stacking setting is on (one `stack` flag for the whole drop,
not per kind) ([browser](browser.md) › Files).

In the Arrangement view a header click selects a track (Ctrl adds or takes one out, Shift takes a run), and the Launcher view's column headers select the same tracks the same way (#208), Ctrl+G
groups the selection, dragging a selected header moves the whole selection (an unselected
header moves just itself), and a right-click opens the track's menu: name, color, group, ungroup,
**Move into group** (a submenu of every other group it can go into), **Move out of group** (one
level up, right after the group it leaves), **Audio input** or **MIDI input** on a track that
plays them (the source's channels and the monitoring; the commands the strip's block and the
Launcher view's menu share), **Cut**, **Copy**, **Duplicate** (the selected tracks when this one
is among them) and **Paste** (after this track, enabled once tracks are copied), delete. A group's header starts with a triangle that
folds its tracks away (Folded groups). The Launcher view's column headers have the same menu.

A header's left edge is a 6 px band of the track's color, the header's full height; return rows
have one too. While the track is off its header is grey, the user-agent sheet's
`arrangement track-header[muted]` background (`#A9A6A0`, `#B5B2AC` while selected), as its clips are, and the
band keeps the track's color at full strength (#1393). A click on the band opens the color palette under
it, the same palette grid as the menu's, with its arrows to the saved colors. A swatch sets the color of the
selected tracks atomically (`track.setColor`, one undo step). **More colors** and **F2**
open the persistent, non-modal [color window](color-picker.md), whose changes appear live.
A press on the band that drags still resizes the header column where the band meets its inner
edge ([Launcher view](ui-session-view.md) › Track color).

A **double-click on a group or folder header** (its name or background, not its controls)
folds or unfolds its children. A double-click on an ordinary track header also
shows the track's devices in the detail area, opening the detail area if it was hidden; a clip
selected on that track stays selected, with the detail area's switch on **Devices**, and a clip
selected on another track is no longer selected ([clip editor](ui-clip-editor.md) › Where it
opens). It is window state, not a command.

### Groups inside groups

A presentation folder is a track without a channel whose `folder` field is set (#1416). It
folds, names, colors and orders its children as a group does, but has no mixer controls and
plays nothing: it only gathers tracks in view. `track.folder {tracks, name?}` puts tracks (all in
the same group, or in none) into a new folder in the place of the first of them; the track menu
offers it as **Put in a folder**, or **Put selected tracks in a folder** for a selection. Moving
into or out of a folder and ungrouping it (`track.ungroup`) leave channel outputs and sends
unchanged. Moving into an audio group still changes the output to that group. Folders count
toward the same nesting limit as audio groups and are saved as `folder` in the project file
(version 15; before it the `suhina/folder` extension, read into the field).

### Cosine fade shape

The additional native `cosine` shape uses `s=(1-cos(pi*t))/2` and an exponential
tension bend. With `q=2^(32*abs(curve))`, positive curve gives
`(q-q^(1-s))/(q-1)` and negative curve gives `(q^s-1)/(q-1)`. At zero it is `s`.
This shape is the exception to the power bend described in the fades section.
The same editable curve handle and `clip.setFades` command apply; the handle
inverts the monotonic midpoint law. Realtime playback and offline rendering use
the same evaluator. Cosine is not included in the earlier performance figures.

### Audio group nesting

Groups nest: a group track can hold tracks and other groups, at most 16 levels deep
(`MAX_GROUP_DEPTH` in the model, which also refuses a group that is inside itself). A track's
sound goes through its own channel, its group's, that group's group's and so on to the main
output; each group's volume, mute and devices apply on the way ([ADR 0004](../decisions/0004-built-in-devices.md)
› 10), and solo follows the nesting: a soloed track is heard through every group above it, a
soloed group plays everything inside it at any depth.

A header shows its nesting with full-height color bands, outermost group first and the track's
own band last. Bands narrow with depth: 6, 4, 3, then 2 px at every deeper level, with 2 px between
bands. Descendants keep each ancestor's band aligned with its header, so a group reads as one
block without deep nesting crowding the controls. Every header keeps the fold triangle's room.
A group's menu
has **Recolor group**, which gives every track inside it, at any depth,
the color the group shows, and turns the clips of the group and of those tracks back to their
track's color (`track.colorGroup` with `clips`, one undo step). A looping clip's top notches are at most 2.5 px wide on each side of the boundary and
shrink with the lane height. Its 1 px boundary line uses half the leading edge's contrast; the top notch cuts through to the canvas color for a clearer silhouette. A group that holds tracks has
the fold triangle at the start of its header (Folded groups): the lanes of every track inside it, at any
depth, are hidden while it is folded, and the Launcher view hides their columns; both views fold
the same groups, and folding is part of the view, not an edit, so it does not undo. The fold
button reserves 20 px of width, with the small triangle kept at its established position.
For a container, a dedicated disclosure gutter spans the full height of its header, including
tall headers with routing controls. It is the column where an ordinary track has its fold
triangle, on whichever side the headers are, so a group's name, buttons, volume and pan stand in
the tracks' columns; the name and mixer controls stay outside it. The volumes of every track start
in one column, where that of the track in the most groups does. The adjacent thin color band remains a separate
color action. Hover reveals the whole clickable surface with a subtle rounded fill and border;
keyboard focus uses the theme's accent outline. A tooltip names Fold/Unfold and explains
the header double-click alternative. The Launcher uses the full height of the title strip.
Single-click elsewhere still selects, Ctrl/Shift selection and dragging remain independent,
and rename keeps its existing command. Enter/Space on the focused disclosure button work
as with other buttons. Its glyph does not grow to communicate the target.

This interaction applies the separation of disclosure and selection in the
[Carbon tree-view guidelines](https://carbondesignsystem.com/components/tree-view/usage/)
and [Fluent tree navigation guidance](https://fluent2.microsoft.design/components/web/react/core/tree/usage/).
The [WAI tree-view pattern](https://www.w3.org/WAI/ARIA/apg/patterns/treeview/)
also separates focus from multi-selection. Suhina keeps its track-header selection and
dragging conventions rather than making a single click anywhere fold the container.

A dragged selection uses `track.moveTo`. A group or folder header's middle half is an
**inside** target whether open or folded, highlighted with an outline. Its outer quarters
mean **before** and **after**, shown with an insertion line; an ordinary track splits into
before/after halves. The Arrangement uses the vertical axis and the Launcher the horizontal
axis. An Arrangement **after** line on an expanded container sits below its last visible
descendant, including that descendant's displayed take and automation lanes, matching the
resulting order. An inside drop does not change the destination's fold state. Selected roots keep their
relative project order, their nested contents and the order of unselected tracks. No valid
drop is offered on a moving track or anywhere inside its subtree. After a folded group is
after everything inside it. Save/reload retains the resulting hierarchy and order; undo and
redo apply to the whole selection together.

Tracks that sum others without holding them in the list, and stay when nothing plays into them, are
[buses](buses.md).

When a move (`track.moveTo` or `track.setGroup`) takes the last direct member out of a
presentation folder, that folder disappears. The same applies to source folders emptied by
removing an inner folder, from the innermost outward. Cleanup runs after the whole selection
has moved, so a destination or an insertion anchor remains available during the move. Only
ancestors of the moved roots are candidates: unrelated empty folders and deliberately empty
destinations remain. The move and removed folders are one undo step; redo and save/reload
retain the resulting hierarchy. Folder cleanup does not change any audio channel, device,
automation or route. This is Suhina's own organisation rule, specified from user feedback
on #1569; audio groups have a separate processing lifecycle.

An audio group also disappears when a move, deletion or cut removes its last direct member.
Empty source ancestors are dissolved from the inside outward in the same edit, using the
same routing cleanup as **Ungroup**: remaining channels playing into the removed group
play into its former output, and sends and sidechain references to it are removed. Undo
restores every removed group, its processing and all references as well as the moved tracks.
This is not a global cleanup of older projects or unrelated empty groups.
After deletion or cut, selection takes the next surviving track in the original order, or
the nearest preceding survivor when none follows; ancestors removed by cleanup are skipped.

A neutral group is removed without a question. A group has processing to confirm when it
has devices (disabled ones included), mixer automation, non-default gain/pan/mute/solo/cue,
sends, a non-default output, its own musical contents, or surviving incoming audio or
sidechain references. Such a group is not removed implicitly. The command fails without
changing the project or clipboard and identifies the group ids; retrying requires those
ids in the optional `removeGroupProcessing` list. This applies to explicit Ungroup and
group deletion too; cutting a selected group keeps its own processing in the clipboard,
but still checks references from channels outside the cut and any source ancestors emptied
by the edit. The consent list accepts omitted or null as no consent, accepts duplicate ids,
and has the same 1024-entry bound as the project's track limit. A refused or cancelled cut
preserves the internal clipboard, the system clipboard and which kind of copy will paste.

A group's own non-default audio or MIDI input settings also require consent: removing its
last member must not silently disconnect a live input that still plays through the group.

The desktop asks **Remove group processing?**, lists every affected group in a wrapped,
scrollable area, explains that
their effects, mixer settings, routing and any clips or takes owned by those group tracks
will be removed, and offers
**Remove processing** or **Cancel**. Cancel, Escape and the close button leave the original
operation unapplied. **Remember my choice** on Remove sets **Settings › Arrangement ›
Groups › Empty group processing** to **Remove**; its default is **Ask**. The setting applies
only when the desktop dispatches the edit, never to CLI or MCP calls. It is saved, exported
and documented with the other settings. Confirmation applies to the identified group ids;
new affected groups require a new decision. No automatic effect inheritance is offered.

Public design references consulted on 2026-11-19: the
[Ableton Live mixing manual](https://www.ableton.com/en/manual/mixing/#group-tracks)
describes explicit grouping/ungrouping and group-level processing, but does not specify
last-member processing inheritance or a confirmation preference. The
[Ardour subgrouping manual](https://manual.ardour.org/signal-routing/subgrouping/)
distinguishes subgroup removal from deleting a bus because their routing consequences
differ. The lifecycle and conditional confirmation above are Suhina's own design. Appending
a group's devices to its last member would put them before that member's mixer instead of
after it, changing gain staging, sends and sidechain signals; it is not a preserving ungroup.

While the piano roll is pulled to the top with **Edited track** (Settings › Clip editor › Piano roll),
the view shows only its ruler, loop brace and marker rows and the edited track's lane, whole and
lit (the view is as tall as those rows and the lane, so the lane's notes show as they do
elsewhere), with no return tracks and no main track, and is not scrolled; its scroll position is back when the view is whole again
([clip editor](ui-clip-editor.md) › Pulled to the top).

## Volume, pan, mute and solo

**A solo outranks the track's own mute.** A muted track that is soloed is heard while it is
soloed: its mute stays set (its track-on toggle still shows it off, without the red edge and the
crossed-out speaker of a silent track) and takes over again when the solo ends. Its mute automation is set aside the same way. Clips turned off stay silent, and a track
muted while only the group it plays into is soloed stays silent: the solo outranks a track's own
mute, not another channel's.

Every track's mixer strip is reached by a `track.*` command that takes `tracks`, a list of one or
more tracks by id or name:

| Command | Does |
|---|---|
| `track.setVolume {tracks, db, continue?}` | Sets each to `db` (at most +6; `"-inf"` is silence). |
| `track.adjustVolume {tracks, db}` | Moves each by the same number of dB (positive is louder), keeping what is between them, within the same range. |
| `track.setPan {tracks, pan, continue?}`, `track.adjustPan {tracks, pan}` | The same two, for pan; −1 is full left, +1 full right, and a move stops at either end. |
| `track.setMute {tracks, mute}` | Turns each off or back on. |
| `track.setSolo {tracks, solo, exclusive?}` | Solos each; `exclusive` also ends every other solo. |

A set or adjust that changes a parameter with an automation lane turns that lane off for each
track it changes, and the answer says `"automation": "off"` ([automation](automation.md)).

**A track's header** in the Arrangement view: a lane tall enough for two rows has, on the first,
the track-on toggle (its number), solo, cue and arm, then the volume bar and the pan field, the
level controls together; on the second, the automation lanes button under the toggle, the name,
and the send knobs at its end, as many as leave the name its room. A shorter lane has one row:
the buttons, the name and the automation button at its end. Taller still, the routing and the
input lines follow below.

A header's volume and pan fields, and the main row's volume bar, are dragged either up and down
or across: up or right raises the value (pans it right), down or left lowers it, a quarter of a
decibel (or 0.01 of pan) a point, ten times finer with Shift. The first few points a drag moves
choose its direction, which it keeps until it is let go, so a drag across that wavers up or down
does not change the value twice. The pointer over the field stays as it is. While it is dragged
the pointer hides, as on every value control (Settings › Appearance › **Hide pointer while
dragging**, on by default, or a theme's `drag-pointer: hidden`); with the setting off or
`drag-pointer: visible` it shows the arrow of the direction chosen (left-right or up-down). Shown as knobs
(Settings › Launcher and mixer › **Mixer controls** on Knob) they turn with an up or down drag instead, unless the theme
lays the control out horizontally (`direction: horizontal`).

In the Arrangement view a header's volume and pan fields and its track-on and solo buttons act on
the whole selection while the track they belong to is part of one of two or more tracks: dragging
one field moves every selected track's by the same amount from where the drag started, each
kept within its range (a pan within -1 to 1) and heard as it is dragged: each frame sets them all
(`track.setMixerValues`) in one `gesture`, so the drag is one undo step, as in the Launcher
view's strips. A number typed or a double-click sets them all to that value, one click on a
track-on or a solo button turns them all off or on, and the whole list is one undo step. With
one track selected, or with a click outside the selection, they act on that track alone, and it
is heard while it is dragged the same way.

**Ctrl (Cmd on macOS) and the wheel over a field** change its value instead of scrolling the view: one tick of a
wheel is one step (1 dB, or 0.02 of pan), Shift as well makes it ten times finer, and the view
stays where it is. The wheel alone scrolls the view over a field too, so scrolling down the track
headers never moves a fader. The same holds for a clip's gain field, a send's knob, the main
volume and the Launcher mixer's values; a strip's device list scrolls with the wheel itself.

**Mixer controls** (Settings › Launcher and mixer) chooses how a track's volume and pan are
drawn: **Field** (default), the bar and the centre bar this view has always had, or **Knob**, a
small knob with its value beside it, as the Launcher mixer's pan knob. Either way the control is
dragged and rolled over the same. A pan's bar is filled from its middle to the side it is turned to,
in the track's color, with a line where it ends.

**Default volume** (Settings › Launcher and mixer, `default_volume`, 0 dB until changed, −24 to +6)
is where a double-click puts a track's or Main's volume, and where a dragged one stops: within 1 dB
of it, and on a fader within 4 points too, it holds the level to the last digit and comes loose as the
drag goes on. Shift, ten times finer, passes it by, for a level right beside it. New tracks still
start at 0 dB. A dragged pan stops in the middle the same way, within two steps of fifty.

A tall mixer strip draws its pan as a knob whichever Mixer controls is on.

### The arrow keys on a track

With a track picked by its header or its strip, and nothing picked on it since, the arrow keys are its
mixer's without a click on the fader first, in both views:

| Key | What it does |
|---|---|
| Up, Down | Volume 1 dB up or down; with Shift 0.1 dB (`selection.up`, `.down`, `.upFine`, `.downFine`) |
| Left, Right | Pan one step to that side (`selection.left`, `.right`) |
| Ctrl+Up, Ctrl+Down | Select the track before or after, as the view shows them (`selection.previousTrack`, `.nextTrack`) |

Several selected tracks move by as much each, as a drag of one of their faders moves them (#707,
#1131). Presses within a second of each other, a held key's repeats among them, are one undo step.
Stepping leaves out the tracks in a folded group and hidden rows, and stays at the ends of the list.

What was picked last has the arrows: selected automation points move, a clip slot's selection moves
in the Launcher, notes move while the piano roll has the keyboard, and a device's control that was
clicked is stepped (#1153). With an arrangement clip or a time selection picked they do nothing.
While a menu or a list is open they move through its entries, and the track behind it stays as it is.
With **Auto-arm the selected track** on, a track stepped to is armed as a clicked one is.

## Over other clips

The moved clip covers `[start, start + length)` on its lane. Every other clip on that lane:

| Where it is | Replace (default) | Stack |
|---|---|---|
| Outside the moved clip | unchanged | unchanged |
| Entirely under it | removed | unchanged |
| Starting before it, ending inside | shortened to end where the moved clip starts | unchanged |
| Starting inside, ending after | starts where the moved clip ends; its content keeps playing from where it was at that point | unchanged |
| Starting before and ending after | split in two around the moved clip, the second part continuing the content from where it was | unchanged |

A shortened or split clip keeps fades that fit it (see Fades).

"Where the content was" follows the clip's loop: a looping clip continues inside its loop, so the
second part sounds as the original did at that moment.

Replace and stack are chosen per move (`stack: true` stacks). The app passes the user's settings:
**Allow sample stacking** for audio clips and **Allow MIDI stacking** for MIDI clips, both off by
default. Where a track has take lanes, a clip moved, pasted, duplicated or dropped over a piece of
a take replaces what it covers even with stacking on, so the comp stays one line of clips
([recording.md](recording.md)); outside the takes' spans the settings hold (#989).

## Showing stacked clips

Where clips on a lane overlap, the lane shows them side by side in sub-rows (each clip in the
first sub-row free at its start), so every clip stays visible and can be grabbed. The rows are
only where clips overlap: the clips that overlap one another, directly or through others, share
the lane in as many rows as they use, and a clip that overlaps none fills the lane (#697). A thin
line between the rows runs along the whole lane, under the clips, so each row reads as one in the
empty stretches too. However low the lane is made (the tracks zoomed out in height), a row keeps
at least 2 points: on a lane lower than its rows need, they overlap, each clip still drawn and
grabbed as at least a thin bar, never left out. So does each track's row in a folded group's lane.

## Folded groups

A group track's header starts with a small triangle; clicking it **folds** the group. The lanes of
the tracks inside it go away, and the group's own lane shows what is in them: a thin row for each
track inside it that has clips, every clip a block in its color where it plays, so the folded lane
tells how much is in the group and where. Clicking the triangle again opens the group. A group
holding no tracks shows no triangle.

A group arrives folded when a Stems file makes one: dropping a `.stem.mp4` on a lane, a slot or
the empty area puts its stems and their muted master in a new group, and that group opens folded,
so the whole file reads as one lane until its triangle is clicked
([stems](stems-format.md) › Mastering).

Folding is view state, not part of the project: nothing in a saved project keeps it, so a project
that is saved and opened shows every group open, and no command folds or opens one. A folded
group's header stays its own — name, color, volume, pan, mute, solo and output are the group's.
The blocks on a folded lane are a view of the clips, not the clips: to select, move or edit one,
open the group. The lane as a whole stands for every track inside it: a time selection painted
over it is on the group and all of those tracks, so Cut, Copy, Delete, Duplicate, Split and
Consolidate act on what all of them play there, and a selection rectangle over it picks every
clip of theirs it crosses. The tracks inside a folded group cannot be reached with the mouse, since none of
them is drawn.

## Open

- Placing clips by recording follows the same rules (clips from the browser, duplicating and
  pasting already do).
- Moving (rather than copying) a clip between a slot and the arrangement.
- Whether a stacked lane should grow taller automatically.
- Dragging along the ruler to scrub (a drag there selects time now).
- Closing or opening a gap with a time selection (Delete Time, Insert Time).
- A consolidated audio clip warped to the project, so it follows a later tempo change.

## Compact rows and quick expansion

New regular tracks start at 40 px; return rows start at the compact 20 px height. A leading arrow on an ordinary
track or return toggles between that compact row and 40 px (or its last manually expanded
height). Group arrows retain their existing child-folding behavior. Automation remains visible
at the left and a compact volume field follows the name when the header has sufficient width.
An FX track's compact row has its volume and pan as wide as the tracks' and in the same columns,
whatever its name; a name with no room is cut, and its tooltip shows it whole. Where the name takes
all the room, the mark that lists what sends to the track is there once the row is opened.
Row height is view state, not an edit to the music project.

## Named row sizes

Settings › Arrangement › Track sizes chooses independent named defaults for ordinary tracks
and returns: Tiny, Compact, Small, Medium and Large. Initial heights are 14, 20, 40, 64 and 104 px,
respectively; the defaults are Small for tracks and Compact for returns. Sliders customize each
size without showing units. Arrangement › Advanced › Exact track heights replaces the sliders with directly editable pixel fields.
Sizes are strictly ordered and bounded to 14–400 px, including when loading hand-edited settings.
Tiny keeps a single 12 px control row with 1 px padding; automation, volume and track controls
remain accessible. Existing four-size settings retain their heights and gain Tiny at 14 px.
Changing a default updates all rows of that kind, replacing their earlier height overrides. Changing a preset updates matching
preset heights, preserving other manual sizes.

Resize all, beside Hide FX tracks and waveform zoom above the track headers, sets every track
and return to one of the five named heights (including hidden returns and folded children).
It changes view state, not the project or its undo history. A track added later (the new tracks
a drop makes, say) comes in at that height too and zooms with the rest from there, as the lanes'
zoom is set to it. Quick-expand restores the last expanded height or the customized Small
height; collapse uses the customized Compact height. No Minimal size is offered.

Loop boundaries follow the live right-edge resize span before release. They are calculated from
the loop's source timing, not limited to marks cached at the committed clip length. Non-looping
clips gain no repeat marks. Top notches are suppressed below 64 px per loop pass; above that,
their radius scales with pass width, up to 2.5 px and 10 percent of the row height. Only the
lowest half of the lower semicircle cuts into the clip, making a shallow curved dip at most
1.25 px deep. This avoids a sawtooth edge when zoomed out.

While a non-looping MIDI clip's right edge is dragged, newly exposed source notes and
the exposed portions of long notes appear immediately. The cached preview retains notes
beyond the committed edge (within its existing note-count limit); drawing clips them to
the live edge. Pitches outside that span do not squeeze the visible pitch rows. Releasing
the edge commits the trim without changing the preview's notes.

Searching for a track-size setting keeps the entire Track sizes section visible, including
Advanced and the height controls. The default track and return sizes apply as a project opens:
its rows start at them, and a track added to it later comes in as tall as its lanes are zoomed
from there. Changing a default leaves the open project's rows as they are, the tracks added to
it later included; the next project opened starts at the new default. Editing a named height
updates the rows set to that size live, the rows still at the default the project opened with
included, also while Settings remains open.

## Selection color

Everything selected takes **one shared selection color**, the same for every track and clip
whatever its own color, so ten selected clips of different colors read as one selection
(#1217). It is the theme's `selection.background` token (a light shade; Suhina Studio's is
`#DBDAFF`), with a value in every built-in theme:

- A selected **track header**, in the Arrangement and over a Launcher column, is filled with it;
  the track's color stays in the header's color band (in the Launcher a 3 px band along its
  top), and its name and controls take the ink that reads on it. A group's header is the same.
- A selected **clip** in the Arrangement, however it was picked (its name bar, a click in its
  body, a box or Ctrl+A), has its body filled with exactly that color, the color of a selected
  header, while its name bar keeps the clip's own color, as when it is not selected, and so does
  its leading edge; its waveform or notes keep their color where it reads on the fill, else take
  the ink that does. In a Launcher slot the whole clip takes the color, its own color down its
  leading edge.
- The **lane** of each selected track is tinted with it across the whole timeline, under its
  clips (`arrangement track-lane[selected]`: the color at 12 %, a theme part a theme can
  restyle); the lane the piano roll edits keeps its own highlight (`[checked]`). While time is
  selected the lanes are not tinted: the painted time is the selection then, as it is for the edit
  keys, so a new area painted after a track was picked shows alone. In the Launcher a
  selected track's whole column, header, slots, stop row and strip, gets the same tint
  (`track-column[selected]`) under its outline.
- A muted or deactivated track or clip keeps its grey; unselected ones are unchanged.

Settings › Appearance › Selection › **Selection color** chooses it (saved as `selection_color`,
not in the project): *From theme* (the default) uses the theme's; *Clip's own color* keeps each
selected header and clip in its own color, a little brighter and outlined, as before there was
one selection color, so a selection still shows which track each clip is on (the lanes keep the
tint), and a clip picked by a click in its body is only outlined, not lit (› Selecting clips); *Custom* shows **Custom selection color** (`selection_custom_color`), one color and its
opacity from the color picker (saved as `#RRGGBBAA` while see-through), which is written over the theme's `--selection-background` on the window, so
headers, clips and the tints all take it in every theme until *From theme* is chosen again.

## Waveform color

Settings › Arrangement › Clips offers Waveform and note color: Auto, Light, Dark (the default) or
Custom. Dark gives existing settings files without a waveform preference uniform dark ink.
Auto chooses contrasting light or dark ink from each clip's background; the other
modes give every audio waveform, MIDI preview and ARA note overlay the same chosen ink.
Custom reveals an opaque color picker.
The choice and custom RGB color persist in application settings and update existing clips
immediately, including while Settings is open. Clip names retain their own
automatic contrast. Waveforms under ARA note overlays are
dimmed from the chosen waveform color as before. No audio or project data changes.

Audio clip color strength and Track header color strength are independent 0–100 percent
sliders in Arrangement settings. Clips start at 82 percent, matching the existing MIDI clip
strength, and headers at 10 percent. Their fills mix their theme surface with the original clip or track RGB color;
muting reduces that strength to 55 percent of its chosen value, preserving hue rather than
mixing grey into the source color. Disabled clips dim the same way. With Selection color › Clip's own color, selected clips lift
their strength by 12 percentage points (capped at 100) and selected headers retain a subtle
brightness lift; otherwise they take the selection color ([above](#selection-color)). Header names, fold indicators, routing and send labels maintain contrast on
the resulting surface. Explicit clip colors continue to override track colors. Changes
apply live and persist as application settings without modifying project data.

## MIDI input monitoring

A note-playing track has one small control immediately after its record-arm button that reads
the track's monitoring mode, Auto, In or Off (the chip shows In as **On**), before its name or volume controls. A click opens the three choices, with a tooltip
explaining the current state; it is not a second record-arm button or headphone cue. The same
choices appear in the MIDI input menu, beside port and channel selection; a header too narrow
or too low for the chip to end inside its row, before the take lanes' button when that ends the row, leaves it out, and that menu is the way (#876). Auto (the default)
hears the input while armed; In hears it independently of arming; Off never hears the live
input. Recording still depends on arm and record, including when monitoring is Off; In alone
never records. Monitoring does not suppress clip playback. The selected mode is project data,
set through `track.setMidiInput` with `monitor: auto | in | off`, and supports undo and redo.
Changing mode releases notes that are no longer monitored, without retriggering held keys.
Old projects without this field retain Auto. Where the chip shows, compact and expanded headers reserve its space before names and level controls; where it is left out, the name starts after the arm button.

The popup is titled Hear your MIDI keyboard and offers three single-line choices: Automatic,
Always on and Off. A fixed-height footer explains the hovered or keyboard-focused choice,
or the current mode when none is hovered. Automatic says when the input is heard, Always on
says recording need not be enabled, and Off says live input is silent but can still be
recorded. Tooltips explain the selected mode and the separate record-ready
button, without requiring knowledge of "armed" or "play-through". The file/API value `in`
remains unchanged.

### Starting and stopping playback without an output step

For a graph with hosted plug-ins, Play joins the previous main and cue output samples to the
newly rendered sound over a 2 ms linear transition. The transition waits for the graph's reported
processing latency, so it covers the new sound reaching the output rather than expiring during
the preceding delayed audio. During that wait, the old tail is preserved; the transition joins
from its last sample. Native audio clip readers already have
start guards; hosted processors can otherwise bypass that protection. This covers
starting inside a sustained note. The transition begins at the previous output value, rather
than forcing an already audible effect tail to zero. It does not move note times or add a buffer
of latency, and spans render-block boundaries. Offline command rendering uses the same path.

Stopping a running transport, whether returning to the marker or keeping the current position,
uses the same latency-aligned transition over 5 ms, unless no arrangement audio clip is playing and
either no plug-in is loaded or the project has instrument slots that all provide their own smooth
stop. A project with plug-in effects and no plug-in instrument takes it. Hosted instruments with a transport gate fade
their own output over 5 ms instead; an arrangement audio clip has no fade of its own, so it always
takes the transition, with or without plug-ins in the project.
Note-off messages still arrive immediately; the transition smooths an abrupt release without
cutting off effect tails.
Stopping an already stopped transport does not begin a new transition.
