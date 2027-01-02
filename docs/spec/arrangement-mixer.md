---
description: The Arrangement view's mixer - a panel of channel strips under the timeline, the same strips the Launcher view has, for tracks, groups, buses, returns and Main; how it is shown and sized, how it shares the window with the detail area, selection, folding and scrolling
read_when: mixer, mixer panel, mixer view, arrangement mixer, channel strips in the arrangement, show mixer, hide mixer, view.mixer, mixer height, panel-mixer
type: spec
status: current
last_verified: 2026-12-24
covers:
  - crates/ui/src/session/mixer_panel.rs
  - crates/ui/src/app/mixer_area.rs
---

# The Arrangement view's mixer

Own design (#1928). The Launcher view's mixer is in [the Launcher view](ui-session-view.md) › Mixer.

A panel under the timeline shows a channel strip for every track, group, [bus](buses.md) and return,
and for Main, so a project is mixed while it is arranged.

## Showing and sizing it

- **View › Show mixer** (`view.mixer`, Shift+M) shows it, and **Hide mixer** in its place hides it. It is
  hidden until it is first shown.
- The mixer's button in the window's bottom right corner does the same and is lit while the mixer is
  on; the arrow beside it opens a menu of what the strips show ([status bar](status-bar.md)).
- In the Launcher view the menu item, the key and the button are that view's own mixer's. The
  command `view.mixer` sets the Arrangement view's from either view.
- Its top edge is dragged to size it, and a double-click on the edge gives the default height back,
  as in the Launcher view.
- Whether it shows and its height are settings (`arrangement_mixer`, `arrangement_mixer_height`), the
  same for every project. The height is that of the strips: 166 px by default, from 46 px, with a
  colored name bar below each strip. It is its own,
  apart from the Launcher mixer's: there the mixer competes with clip slots, here with the timeline.
- The strips show more the taller the panel is, by the same height steps as in the Launcher view
  ([components](../design/components.md) › Mixer strip).
- It goes away while the piano roll or an audio editor is pulled to the top
  ([clip editor](ui-clip-editor.md) › Pulled to the top), and comes back with the view.

## Sharing the window with the detail area

From top to bottom: the timeline, the mixer, the detail area. Both panels can be open at once, since
turning a device's knob while watching the strips is the point of having both.

- The timeline keeps at least the height it keeps above the detail area today. The mixer can be
  dragged up to that limit and no further.
- When the window is too low for all three, **the mixer gives way**: it is drawn lower, down to its
  least height, and below that it is not drawn. The detail area's devices are never cut off to make
  room for it.
- Giving way changes no setting. Once there is room again, because the window grew or the detail area
  closed, the mixer is back at the height the user gave it.
- While the mixer is on and there is no room to draw it, the View menu still says **Hide mixer** and the status
  bar says once that the window is too low for it.

## What it shows

- **Order:** the project's own, the one the timeline and the Launcher show too: a strip dragged by its
  name or its background, or grouped here, moves and is grouped in all of them ([FX tracks](fx-tracks.md)). A gap
  stands before the buses and FX tracks the list ends with, and before Main.
- **Main stays in view** at the right edge. The other strips scroll sideways: Shift and the wheel, a
  sideways swipe, or a drag with the middle button. The wheel over a fader or a pan changes its value,
  as in the Launcher view.
- **Folded groups** fold here too. Folding is shared by the timeline, the mixer and the Launcher view.
- **Folders** show their name and color over the tracks inside them and have no controls.
- **Hidden rows still have strips:** buses and returns taken out of the timeline with *Hide buses* and
  *Hide FX tracks* stay in the mixer.
- With many tracks, only the strips in view are laid out and drawn.
- The empty space after the last strip has the same menu as the empty space after the tracks, with
  *Insert bus* and *Insert FX track*. Double-clicking it does nothing.

## The strips

A strip has the same parts, sizes, gestures, menus and theme elements in both views, from one
implementation: a fix or a new control reaches both. That covers the fader and its scale, the meter,
the compact volume, pan, sends, the crossfader assign, mute, solo, cue and arm, the output, the I/O
section, the device list with its drags, typed values, and drags that move a whole selection.

What a strip needs from its view, and what stays apart per view:

| Shared by both views | Each view's own |
|---|---|
| Selection, folding, device picks, a drag that is under way, meter levels, the fader height the divider sets, whether the I/O section shows | Panel height, sideways scroll |

The **I/O** button at the right end of Main's header shows the I/O sections, and grows the panel
for them as it grows the Launcher's mixer: only the mixer it is clicked in grows. Hidden again, each
view's mixer goes back to its height from before (`arrangement_mixer_io_restore`).

Clip slots and scenes belong to the Launcher view, and a strip knows nothing about them.

## Selection

- A click on a strip selects its track in the timeline and in the detail area; Ctrl (Cmd) adds or
  removes one, Shift takes a run in the mixer's order.
- Selecting a track in the timeline lights its strip and scrolls it into view when it is out of
  sight. Selecting a strip scrolls the timeline to the track the same way. Neither scrolls when the
  track is already in view, or while something is being dragged.
- A double-click on a strip shows the track's devices, opening the detail area if it was hidden.
- A strip dragged by its name, or anywhere on it that has no control, moves its track
  (`track.moveTo`), within the places the track order allows. The Launcher's strips do the same. The timeline shows the new order at once.
- Keys act on the selected tracks as when a track header was clicked last: Delete, Ctrl+G, copy and
  paste.

## In themes

The panel is `#panel-mixer` (`workspace-panel[kind="mixer"]`), what it holds `session[kind="mixer"]`, in a window area named `mixer` between `main` and `detail`, with a
splitter `#mixer-panel-splitter`. A theme that writes a `grid-template-areas` of its own from before
this panel existed does not name that area. The mixer then lies along the bottom of `main`, so it is
not lost under such a theme; `display: none` still hides it. The strips stay `mixer` elements.

The panel does not depend on the area it is given, so that movable panels (#514) can dock it
elsewhere or open it in a window of its own.

## Commands

| Command | Parameters | Does |
|---|---|---|
| `view.mixer` | `show` (optional) | Shows or hides the Arrangement view's mixer; toggles when `show` is left out |
| `view.state` | none | Also says whether the mixer is on, and whether it is drawn |

Like the other `view` commands these are not undo steps. Everything done on a strip runs the command
it runs in the Launcher view.

## Not yet

- The mixer at another edge, as a tab beside the detail area, or in a window of its own (#514).
- Choosing which strips show, or narrower strips.
- Recording fader and pan moves as automation (#1270).

## Checks

- The strips' own tests run in the Launcher view; here a fader edits the project in one undo step,
  as both views draw the strips with the same code.
- The panel shows, hides and is resized, and both are there after a restart.
- With the detail area open, windows of falling height: the timeline keeps its least height, the
  devices are whole, the mixer shrinks, goes, and comes back at the user's height.
- Selection both ways, with a strip and a row that were out of sight; a folded group; Main in view
  at every scroll position.
- A theme with an older `grid-template-areas` still shows the mixer.
- A frame of a project with 200 tracks lays out only the strips in view.
