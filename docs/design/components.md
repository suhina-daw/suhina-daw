---
description: Measurements, states and tokens of every UI component, from the minimal v3 mockups
read_when: widget sizes, marker row, clip slot states, value field, slider, knob, toggle, meter, track header levels, device panel, plug-in Configure dialog, piano roll layout, audition button, velocity lane top edge, ghost menu, ghost notes look, Scale menu, scale rows, key column mark, folded rows
type: spec
status: draft
last_verified: 2026-12-30
covers:
  - crates/ui/src/kit/theme.rs
  - crates/ui/src/session/session_view.rs
  - crates/ui/src/session/mixer_strip.rs
  - crates/ui/src/interaction/color_picker.rs
  - crates/ui/tests/track_color.rs
  - crates/ui/src/settings/view_settings.rs
  - crates/ui/tests/open_recent.rs
  - crates/ui/src/kit/widgets.rs
  - crates/ui/src/arrangement/arrangement_view.rs
  - crates/ui/src/arrangement/timeline.rs
  - crates/ui/src/arrangement/automation_lanes.rs
  - crates/ui/src/kit/motion.rs
  - crates/ui/src/kit/scroll.rs
  - crates/ui/src/settings/settings_view.rs
  - crates/ui/src/settings/themes.rs
  - crates/ui/src/kit/meter.rs
  - crates/ui/src/kit/waveform.rs
  - crates/ui/src/detail/detail_view.rs
  - crates/ui/src/detail/follow_view.rs
  - crates/ui/src/app/project_dialog.rs
  - crates/ui/src/app/start_panel.rs
  - crates/ui/src/interaction/pick.rs
  - crates/ui/src/browser/browser_view.rs
  - crates/ui/src/app/loading_dialog.rs
  - crates/ui/src/app/missing_files.rs
  - crates/ui/src/app/splash.rs
  - crates/ui/src/kit/logo.rs
  - assets/brand/**
---

# Components

Measurements, states and tokens of every UI component, taken from the minimal v3 mockups
([Session](reference/session-minimal-v3.png), [Arrangement](reference/arrangement-minimal-v3.png)).
Token names are defined in [`brief.md`](brief.md) › Tokens. Sizes are logical pixels at 100 %
scale. Rows marked **(proposed)** were not drawn in the mockups yet; use them until a design
replaces them.

## Global rules

Theme overrides can replace shared button bodies with SVG, then overlay computed
CSS gradients/shadows before painting the foreground glyph/label. The resolved
corner radius clips textured SVG button bodies as well as native fallback fills.
The native centred toolbar and custom layouts share named module scopes; styling
one module restores the previous palette/font before drawing its sibling. These
overrides preserve native response ids, commands and layout unless CSS explicitly
requests layout changes; see [theme skins](../spec/theme-skins.md).

Track headers, mixer strips and the transport lay their parts out in CSS (#1453): painting and
input read one laid-out rectangle, and a theme can reorder the mixer's parts, stack its toggles,
hide its color band, resize meters and lay the volume fader across the strip. Every strip of
one kind shares one layout.
Type glyphs use replaceable `track.midi`/`track.audio` SVGs (notes and waveform). Track name
and strip artwork can select raw-color/state variants and bounded frame sequences.
`.meter-level`, `.fader-cap` and `.knob` expose native CSS box shadows for level/cap/dial glow.

Track on/off surfaces share that CSS/SVG path while retaining track-number labels
and mute commands. Selected toggle ink uses the contrasting text role for its fill,
not the panel's background color: a transparent/gradient panel must not make an
active control's number transparent. Shared native text supports bounded text
shadows without changing glyph layout; ordinary egui labels remain a separate
integration target.

- Radius 0 everywhere. No shadows, gradients or cards.
- Regions are separated by 1 px gaps that show `border` beneath them.
- **One frame after an edit.** The window draws a view from the state at the start of the frame, and
  the commands of a click, a drag that ended and a drop run after it: when a command changed the
  project, the window asks for one more frame, so what the user did is on screen at once instead of
  waiting for another click or pointer move.
- Parts marked **(planned)** are designed but not built yet; everything else is what the app
  draws today.
- Type, by role:
  - 12 px `Manrope` for UI text (names, labels of controls, menu items);
  - 11 px for small values and labels, and every number, time and position in `IBM Plex Mono`
    (bar numbers in the ruler too);
  - 9 px only for tags beside a name: a device's kind, a clip's gain, key labels in the clip
    editor;
  - 13 px only for a page title (Settings), the drop overlay and the name on the splash.
- Text colors: `text.primary` for values and names, `text.secondary` for labels,
  `text.hint` for inactive and hints. The one pure white (`#FFFFFF`) is the name of a playing
  or recording clip.
- Fonts live in `crates/ui/fonts/<font>/` with their licence and a row in `ATTRIBUTION.md`.

### Interaction states

| State | Change |
|---|---|
| Hover | Background one step lighter: `window.background` → `panel.background`, `panel.background` → `#31302C`, `control.background` → `#3F3D3A` |
| Pressed / dragging | `control.activeBackground` |
| Selected | A track header and a clip, in both views: `selection.background` (or the color Settings › Appearance › Selection color chose), the track's or clip's own color in its band or leading edge, text in the ink that reads on it; an Arrangement clip's name bar keeps its own color; a clip with a 1 px `text.primary` inset; the selected tracks' lanes and Launcher columns tinted with `selection.background` at 12 % ([arrangement editing](../spec/arrangement-editing.md#selection-color)) |
| Keyboard focus | (planned) 1 px inset outline in `accent` |
| Disabled | Text `text.hint`, no fills |
| Inactive device control | A device control with no effect in the device's current state (the SDK's `active_when`): drawn at the opacity of `device-control[inactive]`, 0.45 in the base sheet; its tooltip adds why on a line of its own; it still takes edits ([custom UI](../spec/sdk-custom-ui.md#conditional-controls-and-text-layout)) |
| Track off (muted) | Launcher: its name in `text.hint`; its slots, clips, marks and color strip at 55 % opacity. Arrangement: its header and its clips' bodies grey (`arrangement track-header[muted]`, `arrangement clip[muted]` in the user-agent sheet), the color band, the clips' leading edges and name bars in their colors ([arrangement](../spec/arrangement-editing.md) › Clips off) |

### Motion

Animations are short and only show a change of state; with animations off (Settings ›
Appearance › Animations, or `--no-animations` for one run) every value jumps straight to its end.

| What | How |
|---|---|
| Hover | Fill and text fade to the hover color in 80 ms |
| States (playing scene, transport running, track on) | Fade in 120 ms |
| Queued clip | The accent outline breathes between 45 % and 100 % every 0.8 s |
| Values changed from elsewhere (undo, another client) | The fill eases to the new value in 120 ms; a drag follows the pointer directly |
| View switch | The underline slides to the chosen view in 160 ms |

### Default stops

For a continuous device knob or slider, use the parameter's default at its position on the
control's own scale. The stop extends up to four points of pointer travel to either side,
capped at 2% of the full travel on short controls. Keep both ends reachable. Return the
pointer to the displayed handle when the drag ends. Clicks, typing, arrow keys, automation
and modulation keep their own values. Stepped controls and two-axis plots keep their own
gestures.

## Window

From top to bottom: menu bar, tab row (when shown), control bar, the open prompt or the missing files bar (when shown, [missing files](../spec/missing-files.md)),
the view with the detail area, status bar.

| Region | Size |
|---|---|
| Menu bar | 20 px, `panel.background`, items 14 px apart in `text.secondary`: File (New or open…, Open…, Open recent › the recent projects newest first, up to 10, by name with the path as the tooltip, each opened as Open… opens a file, greyed out while there are none, a file that is gone saying so in the status bar; Save, Save as…, Save as template…, Quit), Edit, View, Projects, Options, Help (About Suhina, [spec](../spec/about.md)); Create, Playback and Navigate (planned). Shown unless Appearance › Menu bar in the window is off, which it is by default on macOS. The menus are one description (`app/menus.rs`): on macOS the menu bar at the top of the screen has the same menus and items after the application menu (About, Services, Hide, Quit), their labels and greyed-out items kept in step, without keys of their own |
| Tab row | 22 px, `window.background`, shown while two or more projects are open (ADR 0007): one tab per project, name (with " •" while it has unsaved changes, as the window title has) and a 12 px × to close; the active tab `panel.background` with `text.primary`, others `text.secondary`; Ctrl+Tab and Ctrl+Shift+Tab move between them |
| Control bar | 40 px, `panel.background`, a 1 px `border` under it. Left: the browser's show/hide button (20 × 20, `control.background`, a 14 × 11 panel outline whose left part is filled in `text.primary` while the browser shows; "Hide browser" / "Show browser", the same as Ctrl+B), 4 px on, then 6 px apart: tempo (a 20 px tall value field as wide as "999.000" in the bar's font with 6 px on each side, so no tempo is cut, `control.background`, 11 px mono right-aligned, three decimals, "120.000"; dragged up or down by the place grabbed: the integer part steps 1 BPM, each decimal a tenth of the one before, four points of drag a step, the place under the pointer underlined in `text.secondary` and the one held in `accent`; the project follows the drag ten times a second in one undo step; clicked, a number typed and Enter set it and the arrow keys step 1 BPM, as the wheel does; a double-click puts it at 120, #829, #707), time signature (20 tall, as wide as "99 / 16" in the bar's font with 6 px on each side and a 14 px chevron, `control.background`, `control.hoverBackground` hovered, 11 px mono `text.primary`, "4 / 4", the numerator right-aligned left of the slash and the denominator left-aligned right of it; each number is a value field of its own, dragged up or down, six points a beat for the numerator and sixteen a step of 1, 2, 4, 8, 16 for the denominator, the project following the drag in one undo step, the number under the pointer underlined in `text.secondary` and the one dragged in `accent`; clicked, the arrow keys step it and digits are typed into it, the number typed into outlined in `text.secondary`, typed digits in `text.value` and a number not typed into yet (the outlined one too) showing its value in `text.hint`, so the arrow keys' steps show; `/`, `-` or Space goes on to the denominator, Backspace in an empty denominator back to the numerator, Enter or a click elsewhere sets it, Escape drops it; at narrow widths the launch quantisation goes after the count-in and the metronome; only the chevron opens the common signatures, [tempo map](../spec/tempo-map.md#editing-in-the-window), #1259), the project scale (a 20 px tall field as wide as its longest scale in the bar's font, showing "C major", "F# blues" or "No scale", a chevron at its right; a click opens the **Root** and **Mode** submenus and **No scale**, each setting the active project's default scale, one undo step, #1867), the computer keyboard's button (20 px tall and 44 px wide, wider where the bar's font needs it for the piano and the widest octave, "C-2"; a 15 × 11 piano of three white keys and two black ones in the button's ink; lit while its keys play notes, with the octave of A beside the piano, "C3"; Ctrl+K, #944), the launch quantisation (the caption "Launch" in 11 px `text.hint`, as wide as its words and 6 px, then a 64 px dropdown, 11 px mono, its list tall enough for every value; the tooltip says when launched clips start) and the count-in (the caption "Count-in" and a 64 px dropdown, laid out the same way); both dropdowns stand on the module's middle line, level with their captions. Centre: play and stop (28 × 20 each, 1 px apart), the position (64 × 20 on `window.background`, 11 px mono, "bar.beat.sixteenth", bars through the time-signature changes). Right: the CPU load (56 × 20 on `window.background`, only while an engine plays: "CPU" in 9 px `text.hint` left and the smoothed percentage in 10 px mono `text.secondary` right, over a 2 px-tall bar of the load, `meter.normal` fill, `meter.hot` from 80 %, in a `control.background` track; the audio thread's share of wall time inside the engine's render call, per mille smoothed over 0.2 s windows, published as an atomic), then the view switch at the right edge, 6 px from it. Left of the CPU load, 6 px apart, the RAM (76 × 20 on `window.background`, always shown: "RAM" in 9 px `text.hint` left, the program's resident memory in 10 px mono `text.secondary` right, "512 MB", "2.3 GB"). Right, left to right: RAM, CPU load, view switch; a block that would come within 6 px of the position is left out, the RAM first. (planned): metronome, record, loop |
| Transport button | 28 × 20, `control.background`; play shows `control.activeBackground` while playing, its glyph in `accent`; stop is an 8 × 8 square in `text.primary`; record (planned) a 1.5 px red ring |
| View switch | Settings › Appearance › Window › View switch selects Text (default), the names Launcher and Arrangement in the theme font, or Icons. The compact form uses two 16 px icons in 30 px targets, 8 px apart. A grid for Launcher, staggered lanes for Arrangement, each named on hover and for screen readers; the current one `text.primary` with a 1 px underline, the other `text.secondary`. While a clip is dragged over the other view's button, a 1 px `accent` outline 3 px around it; after 0.5 s the view switches |
| Open prompt | When a project is dropped while another is open and the setting says Ask: a 32 px row on `panel.background` above the view: "Open x:" In a new tab, In place of y, Cancel, Remember (which sets the setting) |
| Drop overlay | While a project file is dragged over the window: `window.background` at 45 % over the view and "Drop to open" in 13 px `text.primary`, fading in and out with the animations |
| Browser | 300 px wide by default, dragged from 200 px to half the window by a 4 px handle at its inner edge (`border`, `border.strong` under the pointer); left of the view, or right (Settings › Browser); Ctrl+B and View › Show browser hide and show it. See Browser below |
| Detail splitter | 6 px, `control.background`, a 32 × 2 grip in `text.hint` in the middle; the cursor shows which way it moves |
| Detail area | Under the view (and under the browser too with Settings › Devices › Device panels › **Detail area width** on Full width, the browser then ending above it), 200 px for a device row alone, whichever devices it holds, which is open at that height or closed, never in between, so its panels are never cut off; a clip editor (including its Devices tab) is resizable from 80 px (132 px while it shows the piano roll) to all but 160 px of the view; dragged below half that it collapses to the splitter along the bottom, which is dragged up to open it again ([clip editor](../spec/ui-clip-editor.md) › Least height and closing), and at least as tall as the tallest open embedded plug-in editor; Shift+Tab hides and shows it. Shows the selected track's device chain; `AudioEffect` panels show visible signal-flow nodes and fitted parameter sliders; a selected clip (on the arrangement, or in a slot) shows its properties and, beside them, the chain of the track it is on: in a row (220 px per device at least, 272 px for a generated parameter list), or stacked in a column beside the view (272 px by default, resizable), as Settings › Detail area sets. With nothing selected: "Select a track or a clip to see it here" in `text.hint` ("Select a track or a clip" in the stacked column) |
| Status bar | 28 px, `panel.background`: the last message on the left (10 px, `text.secondary`, errors in the recording red), "N tracks · M scenes" on the right (10 px, `text.hint`), followed by " · backed up 14:05" once the active project has been backed up in this run; right of them the pictures of the clip and of the device chain, wells in `window.background` each after an arrow button, and in the window's corner the mixer's button (three faders) and its menu's arrow, the buttons lit while what they show is on ([status bar](../spec/status-bar.md)). There is no separate info view |

## Browser

Behaviour in the [browser spec](../spec/browser.md). The panel is `panel.background`; its parts
from top to bottom:

| Part | Spec |
|---|---|
| Search | 26 px, `window.background`, 11 px search icon (a ring and a handle in `text.hint`), placeholder "Search", shortcut hint right in 9 px mono `text.hint` |
| Category filters | Wrapping row of buttons, 16 px high, 7 px side padding, 2 px gaps, 10 px text; selected `control.selectedBackground` with `text.inverse` text, others `control.background` (hover `control.hoverBackground`) with `text.secondary` |
| Sidebar | 104 px, a 1 px `border` on its right; section titles (Pinned, Recent, Folders) 10 px `text.hint` with 8 px top padding; items 17 px, 10 px `text.secondary` (`text.primary` when selected); selected item `control.activeBackground`, hover `panel.hoverBackground`; a folder's state at its right in 9 px mono `text.hint` ("…" scanning, "poll", "gone"); "+ Add folder" in `text.hint` opens a path field in its place |
| Tree row | 17 px; indent 12 px per level; 10 px lead (a chevron in `text.hint` for what opens, a play triangle for a selected or hovered sample or MIDI file), 12 px type icon, 5 px, name 10 px `text.value` (`text.primary` selected), tag dots, meta right in 9 px mono `text.hint` (length, "plug-in", "MIDI effect", the folder a search found it in); selected row `control.activeBackground`, hover `panel.hoverBackground`; the list's scroll bar at the right edge is the one every scroll area has (as in a device's panel: thin until the pointer is near, dragged, clicked in its track), from `kit::scroll` |
| Type icons | Our own strokes, 1.1 px, 12 px, a `browser-icon[kind]` element each, colored by the user-agent sheet: folder and heading `text.secondary`; MIDI note `#F2D541` (ochre); audio wave `#4FC3F7` (steel blue); instrument and preset `#B38BFF`; effect `#FF9A3C`; MIDI effect the effect's box in `#F2D541`; project page `text.secondary` |
| Color tag | 6 px dot after the name, 2 px apart, in the tag's color; a tag's right-click menu (a section row's or a footer dot's) offers the color palette (Launcher view › Color palette) and its Select color…, whose picker opens in the menu, a Rename tag field — the section's renames as it is typed, the footer's takes Enter or a click outside the menu —, a New tag… field with its Add tag button, and Remove |
| Preview strip | 54 px, `window.background`, a 1 px `border` on top: 22 px play button (`control.background`, its glyph `accent` while playing), file name 10 px, length, BPM ("~" when detected) and key right in 9 px mono `text.secondary`; under them the waveform ([waveforms](../spec/waveforms.md); a MIDI file: 2 px note bars), played part `text.secondary`, rest `text.hint`, playhead 1 px `accent` |
| List and Map | 22 px row above the results: two buttons like the category filters, List and Map; Map shows the [sample map](../spec/sample-map.md) in the results area |
| Sample map | A 24 px top bar (Cloud and Grid, the status in 10 px `text.secondary`, then +, −, Fit, Large and Window at the right; in its own window Dock instead of Large and Window, the window `window.background` all over), the map on `window.background`, a 20 px legend under it (a 7 px dot and "Kick 150" in 10 px, per kind, in the kind's color; dimmed kinds at 30 %). Points: 2–6 px dots by zoom (a 1.2 px ring for a preset), or square cells 1 px apart in the grid; a guessed kind at 70 % and dimmed points at 18 %; rings: in use 1.5 px in the kind's color, selected 1 px `text.primary`, previewed or under the pointer 1.5 px `accent`, similar 1 px `accent`. Kind names 17.6 px in the kind's color with a 1 px `window.background` shadow, fading out from 4× to 6× zoom. Show similar adds a 180 px `panel.background` list at the right. Kind colors are our own muted hues, given by the user-agent sheet as `sample-point[kind="…"]` colors (kick `#D06E5E`, snare `#73AAC0`, clap `#5EC0B0`, closed hat `#C6AC5E`, open hat `#D08F6E`, …; [sample map](../spec/sample-map.md) › Kinds and colors) |
| Footer | 20 px, `panel.background`, a 1 px `border` on top: the tags as 6 px dots (a filter ring in `text.primary` when on), the count right in 9 px mono `text.hint` ("12 items", "3 selected") |
| Drag label | Beside the pointer while dragging from the browser: 10 px text on `control.activeBackground` with a 1 px `accent` outline when it can land (`border.strong` when not); the target is outlined 1.5 px `accent` (a 2 px `accent` mark at the beat on an Arrangement lane) |

## Launcher view

From left to right: the track columns (groups and their tracks in project order), empty space
(`window.background`) if any is left, the return columns pinned against the scene column, and the scene
column pinned to the right edge. The track columns scroll sideways when they do not fit; the
returns and the scene column stay. From top to bottom: header row, scene rows, the stop row, empty
space, the mixer at the bottom.

| Part | Spec |
|---|---|
| Track column | 116 px; return column the same, or down to 84 px (Settings › Launcher and mixer › FX track width); scene ("Main") column 96 px |
| Column separator | 1 px `border.strong` through header, grid and mixer |
| Row separator | 1 px `border` between scene rows, continued through returns and scenes |
| Track header | 20 px, filled with the track color (55 % of it over `control.background` when off); name 11 px in the text color that reads on it (Color palette); a selected track's header has a 1.5 px inset outline in that same color. A click selects the track, a drag moves it, a right-click opens its menu; the strip's color band opens the palette |
| Main header | 20 px, `control.background`, "Main" in `text.primary`, no color strip |
| Scene button | 20 px, `control.background` (hover `#3F3D3A`), a 4.5 px play glyph in `text.secondary` (`text.primary` hovered) 6 px from its left, name after it in 11 px, number right in 10 px mono `text.hint`; a playing scene `control.playingBackground`, its glyph the stop square, its click `scene.stop` |
| Stop row | 20 px under the last scene, `panel.background`: per track a 7 × 7 square outline in `text.secondary` (`accent` while the stop is queued), centred; in the scene column the square and "Stop all" |
| Empty space | Right of the last track: "+ MIDI track", "+ Audio track" and "+ FX track" buttons (a right-click anywhere there offers Insert audio track, Insert MIDI track, Insert FX track) (20 px, `control.background`, 10 px `text.secondary`, 2 px apart, 6 px from its top left) and, below them, "Drop files or devices to add a track" in 10 px `text.hint`. Drops from the browser there make new tracks; the Arrangement has the same under its last lane |

Track colors: the track's own color if it has one, else Suhina's fixed color for its place (`#FF9A3C` `#F2D541` `#4FC3F7` `#B38BFF` in turn). New tracks and clips get Suhina's MIDI (`#4FC3F7`) or audio (`#FF9A3C`) color, never the theme's.

### Color palette

Suhina offers 36 fixed suggestions in three rows of twelve, shared by color controls and
independent of the theme. The track menu uses 14 px swatches with 3 px gaps and a clearly
outlined current color. A swatch applies the color to the selected tracks as one undo step
and closes the menu. A choice matching every target's current color makes no edit.

A track's or a clip's menu (an arrangement or a launcher clip's) shows the palette as an evenly
spaced grid of twelve columns, square swatches 3 points apart across and down (`color-swatch`),
as large as fills the menu's width that its other entries set, 14 points at least. Under it two
arrow buttons (`button[kind="entry"]`, drawn as a menu's rows are) turn the grid to the saved colors
and back, the page's name beside them; the saved colors take the palette's 36 cells, past 35 the
last a `button` cell, **...**, that opens the color window. The **More colors** button
(`button`) ends that row; its tooltip shows the configured shortcut (F2 by default), and it opens a separate
non-modal color window. It is 340 points wide, initially centred, movable and kept open while
the DAW is used. It is a dialog, `dialog[name="color-picker"]`: its surface, text, border and
padding are the dialog's, its field and swatches `color-field` and `color-swatch`; its other
controls are the kit's flow controls
(`kit::controls`), the same elements as Settings and the dialogs: Copy, Random and Default are
`button`s, Steps/Field `button[kind="option"]` parts, the Hue steps and Soft colors tick boxes
(`button[kind="check"]`), and the Hue sliders color bands (`controls::band` and
`controls::stepped_band`, `slider[kind="band"]`: a 14-point band, a row of the Steps grid, of the hues at full saturation
and value, cut into its 36 steps in Steps, under a 7 × 18 rounded handle filled with the chosen
hue, stroked in the `slider-handle`'s color inside a `slider-rail` hairline), the headings
`label[kind="caption"]` and the lines `separator[kind="row"]`. The window's palette and saved
swatches are 18 points tall and up to 30 wide, so the twelve columns fit the available width
without widening the window; the + after the saved colors is `color-swatch[kind="add"]`. Its
order is Palette, Saved colors, current swatch/hex/copy, the view (Steps or Field) with its Hue
slider, RGB/HSL and Hue steps or Soft colors, then Random and Default. There is no per-track
list. Steps' grid is 7 × 7 swatches 2 points apart, as tall as Field's plane, and both are as
wide as the window.
A short screen scrolls the contents. Exact values and keyboard behaviour are specified in
[Track colors](../spec/color-picker.md). Every pointer adjustment appears live, with one
Undo step per complete drag; closing the window keeps completed edits.

The clip panel's color control uses the same menu; browser color controls share the 36
suggestions and retain their inline custom field. Track and clip colors are exact project data. Themes never provide a palette, and a
user palette editor remains deferred by #1025.

The color areas, each a button named "<track> color" that opens the popup on a click:

| Where | Area |
|---|---|
| Arrangement track header, return row | A 6 px band down the header's left edge, on either side of the timeline, the header's full height; the bands of the groups it is in stand left of it |
| Launcher channel strip | A 5 px band down the strip's left edge, in its padding, the strip's full height at every mixer height |

Text on a track color (the Launcher header, the strip's name row) is `text.onColorLight` or
`text.onColorDark`, whichever has the higher contrast ratio with the fill; on the default
colors it is `text.onColorDark`.

### Clip slot

20 px high, 6 px side padding, 6 px gap between mark and name. On a track's clip, the first 18 px (the mark and its padding) launch it and the rest, its name, selects it; a group's slot launches from anywhere.

| State | Background | Mark | Extra |
|---|---|---|---|
| Empty without a stop button | `window.background` | none | |
| Empty with a stop button | `window.background` | 3 × 3 `#484642` | |
| Stopped | `control.background`, text `#DAD6D0` | a 8 × 10 px play triangle in the track color (its tip right), the click's shape | |
| Queued | `control.background` | 10 × 10 track color at 50 % with 1 px `accent` outline | 1 px inset `accent` outline on the cell |
| Playing | `control.playingBackground`, text `#FFFFFF` | an 8 × 8 px square in the track color, the click's shape | 2 px `accent` progress line along the bottom |
| Selected | `selection.background`, its own color in a 3 px edge at its left (its own color, unchanged, with Selection color › Clip's own color) | as its state | 1 px inset `text.primary` outline (a queued clip keeps its `accent` outline) |
| Recording | (planned) `#4D2F2B`, text `#FFFFFF` | 6 px red dot | 2 px red progress line |

The slot clicked last (on a track, not a group) is selected: a 1 px `text.primary` inset over
whatever state it shows. A right-click opens its menu (Copy, Paste), and a clip in it can be
dragged ([Launcher view](../spec/ui-session-view.md) › Between the views).

### Mixer strip (Session)

A channel strip under every track and return column, `panel.background`, 6 px padding; the
scene column's part holds the main meter only (the main track's strip is planned). The mixer's
height is the strip's: 166 px by default, from 46 px up to just under the stop row (at least to
166 px whatever the scene count). Its top edge, the 1 px `border.strong` line under the slots,
takes the pointer 3 px either side (a vertical resize cursor, labelled "Mixer height"); a drag
moves it, a double-click gives 166 px back.

**Height steps.** Each part appears once the mixer is at least as tall as its step, and goes
again below it. Top to bottom, the strip at its tallest: Inserts, Sends, output, pan row,
peak and volume readouts, meter with the scale and fader, toggles and colored name bar.
On an audio track, the input's block (Audio From and the monitor's In / Auto / Off) sits above
the toggles from 236 px ([spec](../spec/ui-session-view.md) › I/O section). While any strip shows
that block, every strip keeps its room (empty where a track has no input), so the sends, pan,
fader and toggles stay in line across the mixer.

| Mixer height | Adds | Size |
|---|---|---|
| 46 px (least) | Toggles; the compact volume above them | toggles 18 px; volume 12 px, 4 px above the toggles |
| 96 px | The fader, the meter beside it and the dB readout over it, in place of the compact volume | readout 12 px, 2 px gap, fader at least 48 px, 4 px above the toggles |
| 122 px | Pan row | 22 px and 4 px under it |
| 148 px | Sends row | 22 px below the toggles with a 4 px gap; reserved on every strip to keep controls aligned |
| 166 px (default) | Name row, at the bottom | 16 px and 2 px above it |
| 192 px | Output row, at the top | 16 px and 4 px under it |
| 236 px | On an audio track, the input's block above the toggles: the "Audio From" caption and the source's dropdown, then the monitor's In / Auto / Off buttons | caption 12 px, dropdown 16 px, buttons 18 px, 3 px between the parts; the fader loses their height first |
| 260 px | Device list with bypass switches for individual inserts | at least four 16 px rows and 4 px under it; the fader takes the height up to 280 px, the list the rest. The list is as tall on every strip, the returns and Main included: every strip reserves the same space for sends. Main lists the main channel's devices and takes the same wheel, clicks and drags (#683). A divider under the lists (6 px hit area, a 2 px `accent` line hovered or dragged) sets the fader's height for every strip at once: dragged down, the lists grow and the controls get lower, down to a 48 px fader; up, until one device row is left. A double-click makes the split automatic again. Settings keeps it (`session_strip_fader`, 0 is automatic) |
| 384 px plus any open I/O section | A console strip, thin lines between its sections. Inserts, then Sends below it, above the divider; the output follows as one boxed dropdown ("Out: Main"). The name bar, the rows and the controls grow | name bar 22 px, device rows and output 20 px, readouts 20 px, pan 40 px, track on, solo, cue and arm 26 px; Sends 78 px: its heading and two destinations with names, values and level bars, scrolled for more. The device list keeps its heading and three rows, and a fourth once the fader is 180 px. The meter stands at the strip's left edge (18 px), the fader at its right with a line either side of its rail at each mark, the scale between them; the cap grows from 26 to 44 px with the fader |

| Part | Spec |
|---|---|
| Compact volume | 12 px across the strip, as the Arrangement's volume field: `control.background` (`control.hoverBackground` hovered), filled up to the level in `control.playingBackground` on the volume fader's law (0 dB at 85 %), the value right in 10 px mono `text.primary`. With Mixer controls on Knob, a 12 px knob at the left and the value right of it. Dragged up or down, the wheel, double-click for 0 dB |
| Fader | The meter, scale and fader form a centered group, from left to right. The 20 px fader column has a recessed rail, a light rounded cap with a dark index and two faint grips either side of it and a scale up to +6 dB. Labels that would collide are omitted; 0 dB keeps its own at every height. The column including its readout retains drag, wheel and double-click handling. |
| Readout | Over the fader, 12 px high, with the current stereo peak on the left where space permits and the editable value on the right: the volume in 10 px mono `text.value` (`text.primary` hovered), "-inf" below −70 dB, centered in its field. A number typed into the fader or the readout shows here, in the typed number's box, so the fader stays in sight |
| Meter | Two 6 px bars with a 2 px gap, standing to the left of the scale, from the top of the fader to its bottom; at the least height, where there is no fader, it is not drawn |
| Pan row | A field filled from its middle to the side it is turned to, 45 % of the track's color over its background, with a 2 px line in the full color at the value; Suhina Studio and Mixer controls on Knob draw a central knob with its value on the left. In a console strip it is a knob in every theme that does not say `field`: L and R stand at its feet, and the side it is turned to shows how far ("15L"); a ring around the knob shows the same from its top, in the track's color. Themes can also use the Arrangement pan field. |
| Sends row | The sends the track was given, "+ Send" in `text.hint` while it has none: labelled send fields using the same drawing as Arrangement, 4 px apart in a single row below the toggle buttons: two fields fit side by side, with further destinations continuing to the right. The area scrolls horizontally independently of the Launcher grid (horizontal wheel, Shift+wheel or ordinary wheel over the row). Column widths stay unchanged (tracks 116 px, returns 84 px). Compact sends put the letter above the numeric value. In a console strip and in the list under a track a send is a box of its own, as a device row is, filled up to the level in 45 % of the return's color with a 2 px line in the full color where it ends; its name at the left, the level at the right, a dot before the name when it is before the fader |
| Color band | 5 px hit area down the left edge. From 384 px it is not drawn, the name bar carrying the color. It shows the track color (dimmed as the header while the track is off); a click opens the palette (Color palette) |
| Name | 16 px, a bar along the strip's bottom out to its edges with no gap, filled with the track color as the column's header: the track's name in 11 px in the text color that reads on it, centered, cut off at the strip's edge |
| Output | 16 px across the strip: "Out:" (10 px `text.hint`) and the output dropdown the rest of the row ("Main" or a group track, as the Arrangement header's; `track.setOutput`). Its menu lists Main and every group track but the track itself |
| Section headings | 20 px: the title in 11 px (10 px under 80 px of width). Inserts: a power switch, `accent` while any device is on, which turns the devices off and back on those it turned off (`device.setEnabledMany`); a triangle whose menu lists every device, each with its switch and its name, which picks it, and turns all on or off; while some have no room in the list the triangle is "+3" on `accent`, how many more there are. The heading always shows in a console strip, over at least one row; a plus that opens quick add for the track. Sends: a triangle whose menu takes every send before or after the fader (`track.setSendMode`), and a plus that opens the list of what the track can send to (`track.addSend`, `track.removeSend`). Sends have no switch: there is no command that silences them and keeps their levels. A return's Sends is only the title, in `text.hint` |
| Device list | 16 px rows (20 px in a console strip, each boxed, with a triangle that opens the device's menu), one per device in chain order: its name in 10 px `text.secondary` 4 px in (`text.hint` while the device is off), "plug-in" right in 9 px `text.hint` for a plug-in; `control.hoverBackground` hovered, a 1 px edge in `selection` with a tint of it for the picked devices, the same ones the detail area's chain has the same edge around, whatever fill a theme gives the rows; the list scrolls to the device picked last, in either. The wheel scrolls it. "No devices" in 10 px `text.hint` when the chain is empty. A click picks the device, selects the track and opens the detail area on its devices; Ctrl (Cmd) adds a device to the picks or takes it out, Shift picks the run from the last one; the picks are always on one track (Main counts as one), so a click with or without Ctrl on another track's device starts them over there; a double-click opens a plug-in's editor. Delete (`device.removeMany`), Ctrl+C, Ctrl+X and Ctrl+V (`device.copy`, `device.paste`, after the last pick) and Ctrl+D (`device.duplicateMany`: copies right after the last pick, which become the picks; the clipboard stays; the picks must be in one chain or branch) act on the picks, in the strip and in the chain alike; with no device picked, Ctrl+V after a device copy puts the copied devices at the end of the chain of the track clicked last (its header, its lane, a clip or a slot on it), not a copy of a track or a clip (#871), and a panel's X (or its menu's Remove device) on one of several picks removes them all, as Delete does, in one undo step (#686). A row or a chain's panel dragged onto another track's column, header, strip or lane moves the device there (`device.moveToTrack`), with Ctrl held copies it, along its own list too; a label beside the pointer says which |
| Send knob | A knob with the return's letter in its centre (8 px mono `text.hint`), pointer `text.value` (`text.primary` hovered); −70 dB … 0 dB over the travel. A 1.5 px `text.value` dot under it when the send is before the fader |
| Knob | 22 px; circle r 8.2 in the `knob-body` color, lit from above and shaded below, with a thin rim and a shadow; pointer a rounded 1.7 px stroke from r 2.4 to r 6.4; travel −135° … +135°; pan pointer `text.primary`, sends `#DAD6D0`. A vertical fader's cap or a horizontal slider's handle moves as far as the pointer, which hides and holds still while it is dragged; past either end it waits and turns back at once, and on release the pointer is on it. While a knob, a device dial or a value field is dragged the pointer hides and the mouse's raw motion, scaled to points, moves the value, so a long drag never stops at the screen's edge; the pointer also stays where the drag began (X11 cannot lock it, so it moves on hidden). A device with no raw motion (a pen in absolute mode, a remote session) moves the value by the pointer's own movement instead, unlocked. The pointer shows again when the buttons are released or the window loses focus, and a drag that lost focus moves nothing until the next press |
| Device dial | A canvas dial, the face the reverb's, the delay's and the built-in layouts' knobs turn: the rim arc 4 px `border` over a disc `panel.background` (to r − 4) on an inner disc `control.background` (to r − 8), the pointer 2 px `accent` from 25 % to 72 % of the radius; travel 270°, gap under (135°… 45°). At 60 points a dial's arc spans ≈ 85 % of its width. `.knob { … }` colors all of it, and a theme's `knob-body`/`knob-pointer` artwork stands in for a dial's face as it does for the narrow knob's |
| Toggles | 18 px at the bottom, at every height: track on (the track number, or the return's letter, in 10 px mono) and, 2 px apart, solo ("S" in 10 px) and cue ("C" in 10 px), a quarter each; on a track that plays notes or audio, solo, cue and arm take a fifth each and track on the rest |
| Background | `panel.background` behind the parts; a double-click on it or on the name (not on a control or a device row) selects the track and shows its devices in the detail area, opening it if it was hidden |
| Track on | On: `#D0CCC6` with `window.background` text; in Suhina Studio a dark key with the number in the track's color. Off: `control.background` with `text.hint`, a 1.5 px `recording` edge and, from 24 px of width, a crossed-out speaker in `recording` before the number. The same in the Arrangement's headers. A muted track that is soloed is heard, so it shows neither the edge nor the speaker |
| Solo | On: `accent` with `window.background` text; off: `control.background`, `text.secondary`. A click solos the track alone; Ctrl (Cmd) adds it to the tracks soloed already |
| Cue | A pair of headphones, colored as track on: on, `#D0CCC6` with `window.background` text; off, `control.background` with `text.hint`. A click turns the track's cue on or off (`track.setCue`): it is also heard on the cue output ([spec](../spec/cue-output.md)) |
| Arm | A dot in a fainter ring. Off: `text.secondary` on `control.background` (hover `control.hoverBackground`). On: `recording` on `recording.background`. A click arms the track alone (`track.setArm`, exclusive); Ctrl (Cmd) adds it to the tracks armed already. Tracks that play notes or audio have one: an armed note track plays the MIDI controllers, an armed audio track hears its audio input |
| Meter bars | Two 4 px bars (left, right), 2 px apart, on `window.background`; the main strip's at the same place as a track's. The scale is the volume's, −70 … +6 dB, linear in dB; the peak at 45 % opacity, the RMS level over it in full, `meter.normal`, the top 12 % `meter.hot` (above −3 dB); the held peak (1.5 s) a 1 px line; a 3 px clip light on top, 1 px above the bars, `recording` while lit; a click on the meter turns the light off (`mixer.resetClip`; [spec](../spec/level-meters.md)) |

## Arrangement view

The timeline on one side, the track header column on the other (right by default). From top to
bottom: the ruler, the loop brace row, the marker row, the track lanes (scrolling), and fixed rows for the return tracks and the main
track along the bottom edge.

| Part | Spec |
|---|---|
| Bar ruler | 20 px, `panel.background`; bar numbers in 10 px mono `text.secondary`, 3 px right of a 1 px `border`, labelled every 1, 2, 4 … bars so labels are at least 40 px apart; bars and beat lines follow the time-signature changes. A tempo or time-signature change is a 1 px `accent` line with what changes ("140 bpm", "→ 140 bpm" for a ramp, "7/8") in 9 px mono `accent`, 30 px right of the line ([tempo map](../spec/tempo-map.md)); a time-signature change's line drags sideways from 4 px either side of it, a 2 px `accent` line at the bar line it will land on. A click seeks (`transport.jump`) on the grid of that zoom, Alt for free. While stopped a double-click fits the song and restores the start marker. **Show all clips** in the ruler menu fits the song even during playback ([spec](../spec/arrangement-editing.md) › Play position) |
| Elapsed time | 21 px below the tracks on the Arrangement window surface when the available height exceeds 180 px and a tempo map is present. After reserving the clock, the returns and Main must still fit in half the space below the rulers. Hidden in the single-track view above a pulled-up editor. The 10 px mono clock labels follow the bar ruler’s zoom and scroll. A 1 px accent line marks the play position. The header shows the time under the pointer or the play position, plus the length when it fits ([spec](../spec/arrangement-editing.md#elapsed-time)) |
| Back to arrangement | In the bar ruler, 8 px from its right edge above the tracks: a 14 px square button with a return-arrow glyph (a curve over the top into a head pointing down), 1.1 px lines in `text.primary` on `control.background` (`control.hoverBackground` hovered), the name as its tooltip and accessible label; shown while any lane's track plays launched clips, clicked it runs `launcher.backToArrangement`. The dimmed lane: a wash of `window.background` at 45 % over lane and header |
| Play start marker | A 9 × 6 px triangle in `text.primary`, pointing down, its tip on the ruler's lower edge at the marker's beat |
| Marker row | 16 px under the ruler, `panel.background`, a 1 px `border` between them. Each marker: a 1 px `text.secondary` line at its beat and a tag to its right (`control.background`, `control.hoverBackground` hovered, `control.activeBackground` dragged) with its name in 10 px `text.value`, 3 px in; the tag is as wide as the name, 9–120 px, and ends 1 px before the next marker. Click jumps (`marker.jump`), drag moves (`marker.move`, on the ruler's grid, Alt for free), right-click opens its menu (name field and Rename, Jump to marker, Delete marker); a right-click on the ruler or an empty part of the row offers Add marker here and Time signature from bar N, with Remove the time-signature change at bar N when one starts there ([spec](../spec/arrangement-editing.md#markers)) |
| Loop brace | A 14 px row between the ruler and the marker row, `panel.background`, a 1 px `border` above and below. The brace: a 6 px bar, centred, from the loop start to the loop end; looping on: `control.activeBackground` with a 1 px `text.secondary` inset, off: `control.background` with a 1 px `text.hint` inset. Drag on the row draws a region (looping on), within 10 px of an end, outside it or in (in, at most a third of its width, so a short brace keeps a middle), resizes it (the cursor shows resizing), the middle moves it (the four-way move cursor), on the ruler's grid, Alt for free; a click on it selects its span in time over every track without switching looping, a double-click turns looping off and keeps the range; a click on it or a drag that moves it takes the play start marker to the loop start when it is elsewhere, so the next play and Ctrl+V begin there; and Ctrl+L turns looping on or off ([spec](../spec/arrangement-editing.md#loop-region)) |
| Zoom and moving | 8 px per beat by default, 1–4000 px; Ctrl and the wheel zoom around the pointer, the beat under it staying under it even past the end of the content, which the view then reaches as far as the zoom showed (#910), Alt and the wheel make every track lane taller or shorter (within 14–400 px) keeping the lane under the pointer in place (with Settings › Arrangement › Alt+wheel resizes set to the lane under the pointer, only that one: over the returns and the main track at the bottom, their row or lane, and a lane made taller past the bottom of the scrolling lanes brings its bottom into view, its top first), and a track added or pasted later comes in zoomed as far (the default track size is only where a newly opened project starts), a duplicated track as tall as the track it copies, the wheel scrolls; holding the middle button down over the timeline moves it freely both ways (the cursor grabs), also over a clip, which stays where it is: clips, fades, fields and headers are dragged with the left button only |
| Grid lines | In the lanes and the fixed rows (not the empty space below the lanes), at every step of the Arrangement's grid value, coarser where lines would be closer than 8 px ([spec](../spec/arrangement-editing.md) › The grid): a 1 px `border` at each bar line, a 1 px `panel.background` line between |
| Lanes | Default height 40 px for ordinary tracks and 20 px for returns, the lower edge of a header resizes it (14–400 px); separated by 1 px `border.strong`; empty area `window.background`. Overlapping (stacked) clips share the lane in equal sub-rows |
| Clip | Fills its lane (or sub-row) from top to bottom, 1 px short of its end; `control.background` body; 2 px top strip in the track color; name 10 px `#DAD6D0`, 4 px from the left and 3 px from the top (it stays in view while the clip's start is scrolled off), shortened with an ellipsis and left out where not one letter and the ellipsis fit; everything the clip draws is clipped to its own rect, so at no zoom does it spill onto the lane or the clip beside it (#1198); selected clip `control.activeBackground` with 1 px `text.primary` inset; a drag moves it along its lane or to another; a right-click opens its menu (Duplicate, Delete, then Split here, greyed out on the clip's edges, and Consolidate) |
| MIDI marks | Under the name: one 2 px line per note in the track color, its length the note's; a row per pitch the clip uses, its lowest at the bottom, its highest at the top, the keys between taking no room. With rows under 3 px the notes are not drawn. From under the name bar to 3 px above the clip's bottom, on a clip tall enough for a name bar (36 px); a lower clip shows its name in the body instead of its notes (› [spec](../spec/arrangement-editing.md) › Clip edges), and notes that crowd under 3 px between starts give way on any lane. Pulled to the top with **Edited track**, the view is as tall as its ruler, loop brace, marker row and the whole lane, so the marks show there too |
| Audio marks | The waveform ([waveforms](../spec/waveforms.md)) in the track color: per pixel column the stretch of the file it covers (the engine's beat-to-file mapping: offset, loop, warp markers), a filled shape at 55 % with smoothed edges and the RMS band in the full color, left and right lanes when the clip is at least 40 px tall, none on a clip too low for a name bar (its name shows instead), the samples with dots when zoomed in past one per pixel, scaled by the clip gain and its fades (both as they are dragged, before the edit lands); a centred line until the file is decoded. Clips at least 80 × 30 px show their gain 12 px from the top right (44 × 12 px, 9 px mono, "-3.0 dB"), dragged up or down (`clip.setGain`, −70 … +24 dB, double-click resets) |
| Fades | On an audio clip: a 1 px `text.secondary` line from the bottom-left corner to where the fade-in ends at the top (2 px down, under the color strip), and from where the fade-out starts to the bottom-right corner, following the fade's shape and curve (sampled every 2 px) |
| Fade handles | 7 × 7 px squares at the clip's top corners, inside the clip, shown while it is hovered or selected (and while dragged) on clips at least 21 × 14 px; with a fade, at the fade's end along the top edge. `text.secondary`, `text.primary` hovered, 1 px `window.background` outline; an 11 × 11 px area takes the pointer, drawn and hit above the gain field. A horizontal drag sets the fade (`clip.setFades`): the fade's end snaps to the grid, Alt for free; double-click removes it; right-click opens a menu of the shapes with the current one checked |
| Fade curve handle | A 7 px circle on the fade's line half-way through the fade, on fades at least 21 px wide, drawn and hit (11 × 11 px) like the fade handles. A vertical drag moves it with the pointer and bends the curve so the line passes through it (`clip.setFades` `inCurve`/`outCurve`): up towards +1, down towards −1, stopping at either; double-click sets it to 0. The line is drawn with at most 256 points |
| Playhead | 1 px `accent` through the ruler and all lanes while playing; while stopped, at the play start marker once it is past beat 0 |
| Header column | 336 px by default, dragged wider or narrower by its inner edge (160–520 px); on the right of the timeline, or the left (Settings, or right-click above the headers); `panel.background` (`control.background` when selected), the 6 px color band down its left edge (Color palette), 5 px top/bottom and 6 px side padding after the band (nested color bands narrow from 6 to 4 to 3 to 2 px, separated by 2 px), 6 px between groups. A click selects the track (Ctrl adds), a drag moves it, a right-click opens its menu (name field, color swatches, group, ungroup, delete) |
| Group fold triangle | A 20 px wide disclosure gutter, on a group that holds tracks: a centred 7 × 4 px triangle near the top, `text.hint` (`text.primary` under the pointer), pointing into the header while folded and down while open. In Arrangement the gutter spans the full header height in the column of the tracks' fold triangles, on whichever side the headers are. On the left the header still starts with its color bands and its meter; names and mixer controls keep their reading order. The thin color band remains a separate color action. Hover reveals the gutter's rounded surface and keyboard focus outlines it; the small glyph keeps its size. A click anywhere in this gutter or a double-click on the group's name/background folds its tracks away or opens it ([spec](../spec/arrangement-editing.md) › Folded groups); a folded group's row then draws the clips of the track it stands in for. The Launcher reserves the same 20 px fold target |
| Track header drop | A container header's middle half accepts tracks inside, open or folded, with a 2 px `drop-target[kind="area"]` outline. Its outer quarters place them before/after, with a 2 px `drop-target[kind="insert"]` line; ordinary headers use two halves. Arrangement targets run vertically, Launcher targets horizontally. Selected headers travel together in project order; moving subtrees cannot be their own targets |
| Automation lanes | Under a track while its envelope button (an 18 × 15 px button at the end of the header's first row: `control.background`, `control.activeBackground` while lanes are shown, two breakpoints and the curve between them in `text.secondary`, `text.primary` when shown) has them open: 40 px each, a 1 px `border` under each. The envelope is a 1.5 px line in the track color, or in `automation-line[kind="fixed"]`'s with Settings › Arrangement › Automation › Automation color › Fixed (`text.hint` while a manual change has it off), 4 px from the lane's top and bottom; points are 3.5 px circles (4.5 px hovered) in the same color (`automation-point[kind="fixed"]`'s with Fixed), `text.primary` when selected, with a 1 px `window.background` outline; an 11 × 11 px area takes the pointer. A selection box is `accent` at 15 % with a 1 px `accent` line. The lane's header (`panel.background`, 5 px top and 6 px side padding): a dropdown of track mixer, built-in device and .sd device parameters (its menu, 240 px wide, under the dropdown or over it when there is more room above, never moving while open: a search field, then the list in a scroll area at most 60 % of the window tall and never past the window, 8 px from its edge, the mixer's rows first, then a heading per device and, indented under an open one, a heading per group: a heading is a row as tall as a button, the browser's chevron in `text.hint` 6 px from its left, the group's name 14 px from its left in the text color, its parameter count (" •" with points) in `text.hint` 4 px from its right, `widgets.hovered` fill on hover; an open heading's rows are indented), the 30 × 15 px On/Off toggle (as the track-on toggle; off has a 1 px `accent` inset), 18 × 15 px buttons drawn without a box (a faint `control.hover` under the pointer), their marks 1.25 px lines in `text.hint` (`text.primary` under the pointer): a pin's outline left of the top lane's dropdown pins its parameter, a cross at the header's right end clears it; a mounted lane's pin, filled in `automation.pin` (the built-in themes set it to their `accent`) left of its name, unpins it; each with a tooltip of what it does, and under them a 10 px line: the number of points in `text.hint`, "Off: set by hand" in `text.secondary`, or "Click the lane to add a point". Gestures: [automation spec](../spec/automation.md#in-the-arrangement-view) |
| Return and main rows | 20 px each along the bottom, `panel.background` headers: a return's color band as a track's (the main row has none, its name lined up with the others), the name in 11 px and the volume as a plain 10 px mono value on the right (dragged up or down; the main track's is shown only); between them the meter lying down, 48 px long, 6 px left of the volume, its clip light at the right end |
| Header meter | The track's meter (Launcher view › Meter) standing at the header's right edge, 6 px in, its rows 6 px clear of it; from the top of row 1 to the bottom of row 2 once row 2 shows, row 1's height before |

### Track header levels

Settings › Arrangement › Track header buttons › Show sends defaults to Panel. A 28 px mark at the end of the name's row opens the list: an arrow out of the track and how many of its sends are up, or an arrow into a return and how many tracks send to it. It has no box until it is pointed at (its tooltip gives the levels) or open, when it takes the accent. The list under a track has its destinations, under a return its sources, a row each, drawn as a console strip's sends in the other track's color. Both edit the same send. One list opens at a time, with up to three rows per page. Inline keeps the send fields in the track header and leaves From available on returns. A compact return shows pan next to volume when both fit.

Narrow Arrangement headers with two rows keep the name and automation button on the first row.
The second uses 24 px track-on and 18 px solo/cue/arm buttons, followed by a draggable volume
field; pan and sends wait until the column is wider. Group bands compress to reserve at least
114 px of inner width, keeping these controls separate from the right-edge meter at 160 px.

Every header keeps the room of the arm button and the MIDI monitor button, whether its track has
them or not (an audio track has no MIDI monitor, a return track no arm): the room stays empty, so
the buttons stand in the same columns and the names start on one line down the track list.
Settings › Arrangement › Track header buttons shows or hides the solo, cue, arm and monitor
buttons in every header (`track_header_solo`, `track_header_cue`, `track_header_arm`,
`track_header_monitor`); the cue button is hidden by default. A hidden button keeps no room: the
name moves up into it. The mixer strips keep all their buttons.

The header reveals groups as the track grows. Thresholds are the heights at which a group fits;
a lane between 20 and 26 px shows the first row clipped.

| Track height | Shows |
|---|---|
| ≥ 26 px | Row 1, 15 px: track on (30 px, the track number in 10 px mono), solo (18 px, "S"), cue (18 px, "C"), arm (18 px, on a track that plays notes or audio), 2 px apart, the name in 11 px 6 px after them (on a group, a fold arrow first, 7 px, pointing down open and right folded); the color is the band down the header's edge. The row steps in 8 px per group the track is inside |
| ≥ 48 px | Row 2, 6 px under row 1: the volume field (the rest of the row) and the pan field (40 px), 4 px apart |
| ≥ 70 px | Routing, 4 px under row 2: "→" and the output dropdown ("Main" or a group track, `track.setOutput`); audio input and monitor In / Auto / Off (planned, with recording) |
| ≥ 90 px | On a track that plays audio, 4 px under routing: "Audio" (28 px, 10 px `text.hint`) and the audio input dropdown ("No input", or "In 3" or "In 1/2" and " · Auto", " · Monitor in" or " · Monitor off"; `track.setAudioInput`); its menu, also under "Audio input: …" in the track's menu in both views, offers No input, each channel of the input device and each neighbouring pair (the first eight while no input device is open, saying so), then Monitor auto, in or off. On a track that plays notes, 4 px under routing: "MIDI" (28 px, 10 px `text.hint`) and the MIDI input dropdown, the rest of the row ("All ports", a port, or "No input", then " · Ch N" for one channel; `track.setMidiInput`). The track's menu, in both views, has the same choices under "MIDI input: …": every port, each port there is (one chosen but not connected says so), none; every channel, or Ch 1 to 16 in a grid of four |
| Sends | Panel uses the name row for a disclosure button where space permits. Inline shows as many send fields as fit next to the name or volume, with navigation for additional destinations. |

### Mixer panel

The strips of [Mixer strip](#mixer-strip-session) in a panel between the timeline and the detail area
([spec](../spec/arrangement-mixer.md)).

| Part | Spec |
|---|---|
| Panel | Strips with the Launcher column headers below: 166 px by default, from 46 px up to all but 160 px of the view, with the strip's height steps; `#panel-mixer` |
| Splitter | 6 px above the panel, as the detail area's; a double-click gives 166 px |
| Strips | 116 px, returns too unless the settings make them narrower, as the Launcher's columns; a bus has a group's parts without the fold arrow |
| Main | At the right edge, fixed while the others scroll, 1 px `border.strong` at its left |
| Gaps | 8 px before the buses and before Main |
| Too low a window | The panel is drawn lower, to 46 px, then not at all; the timeline keeps 160 px |

### Menu rows

A row that does something has an icon at its start: every command, and every row that opens a
submenu of commands or settings. The same action has the same icon in every menu, the menu bar's
too, and the words and the key stay beside it. A check box shows its state in the same column. A row that is a choice in
a list (a grid size, a note, a launch mode) or a name (a track, a device, a recent project) has no
icon; the chosen one is filled.

### Value field (slider)

In a menu, click the value beside a slider, type and press Enter. The field accepts numbers
within the slider's range, rounds to the same step as dragging and keeps the previous value
on invalid input. The menu stays open. Scale, Depth, Smooth and Simplify accept percentages.
Min and Max in an LFO mapping's menu do too.
Rate accepts a slider position or a note length such as `1/16` or `1/8T`. The field's accessible
name is the slider name followed by “value”.

Track pan in the mixer and Arrangement steps in whole positions on its 50L to 50R scale.
Right and Up increase the value. Left and Down decrease it. An arrow moves five positions
by default, or one with Shift. [Settings › Keys](../spec/ui-settings.md) controls both steps.
The whole-number choices also apply to [Utility](../spec/utility.md#panel).

A number field that is its own slider: drag vertically to change (Shift for fine steps),
double-click to reset (typing a value is planned). A track's volume and pan are heard while
dragging, and a drag is one undo step.

| Part | Volume | Pan | Send |
|---|---|---|---|
| Size | 16 px high, full width | 16 × 40 | 16 px, half width each |
| Background | `control.background` | `#1F1E1C` | `control.background` |
| Value shown as | Fill from the left, `#545472`, full height | 2 px bar along the bottom from the centre, `#D0CCC6` | Fill `#3E3C38` |
| Marker | 1 px tick in `#D0CCC6`, only the top and bottom 2 px | 1 px centre tick `#817F7A`, top and bottom 2 px | none |
| Text | Value right-aligned, 10 px mono | Centred | Label left (sans), value right (mono) |
| Mapping | the volume fader's law: 0 dB at 85 % of the travel, 40 dB per travel down to -18 dB at 40 %, faster below ([automation](../spec/automation.md#the-volume-fader)) | 50L … C … 50R | as volume |

### Shared form fields

Browser search, folder/tag fields, rename popups, project/open/save dialogs, missing-file
locators and Settings share `widgets::text_input` / `text_input_at`: a transparent frame,
2 px inset and one bottom underline. Numeric DragValue fields use the same underline,
retaining drag, wheel and typed entry. Shared ComboBox styling affects its closed button
only: the menu restores the original theme's fills, hover/selection states and popup surface.
Focus accents the line; hover strengthens it. Caller styles and subsequent buttons are
unchanged. Custom routing dropdowns also retain only a contrast-aware underline.

### Dropdown and segmented control

| Part | Spec |
|---|---|
| Dropdown | 15 px high, transparent surface with a 1 px bottom underline, 4 px padding, 10 px `text.value`, 6 × 4 chevron `text.hint` right |
| Segmented | 15 px, equal parts 1 px apart (in Settings each part is as wide as its longest text needs, 48 px at least; a choice of more than five is a Dropdown instead); selected `#D0CCC6` with `window.background` text, others `control.background` with `text.secondary`, 10 px text |

## Settings

The Agents and updates page's MCP write permissions use the standard switch row for the project's folder,
showing that folder in the note. Explicit allowed folders occupy separate rows with fitted
path text and a Remove button on the right. Add folder… opens the system folder picker.
The list scrolls with the page, and its note says that each grant includes subfolders.

Options › Settings (Ctrl+,) opens a dialog over the window until it is closed (Close, Escape or
Ctrl+, again): the view stays behind it, dimmed with `window.background` at 60 % (all but the status bar, which
stays undimmed so a message from the page can be read) and taking no
clicks, wheel or pinch (they reach only the dialog, as with every dialog over the window);
embedded plug-in editors hide while it shows. Adjusting a control removes the tint during
the adjustment; it returns immediately on release, while background input stays blocked.
Drag the title to move the embedded panel within the main window.
Open in window moves Settings to a native resizable window, with Dock to return;
that window does not dim the main view or hide its plug-in editors, and shows the status in a
20 px bar of its own at the bottom. Detached Settings
uses a solid background rather than sampling the main window's content.
The dialog is at most 772 × 720 px (6 px
less than the window on each side when that is smaller), `window.background` with a 1 px
`border.strong` border. Inside, a centred block at most 724 px wide: the title "Settings" in 13 px
with a 52 px Close button and an Open in window/Dock button on the right;
text input and dropdown fills are transparent, with only a thin `border` underline,
stronger on hover and accented on focus. Unselected navigation rows stay transparent,
with a faint hover tint; the selected row has a translucent selection tint.
Under the title, the list of pages (140 px), 24 px of space, and
the page (560 px). A change applies at once and is saved; one that needs a restart (the
renderer) says so in its note.

The list of pages: 20 px rows, 11 px names 6 px in, `text.secondary`; the page shown is filled
`control.background` with `text.primary`, a hovered one `#31302C`. Over it an 18 px search field,
"Search settings" as its hint, 8 px above the list. Which setting is on which page, under which
heading, and how the search filters them is the [Settings spec](../spec/ui-settings.md):

- Projects and backups
- Audio
- MIDI
- Plug-ins
- Devices
- Importing
- Arrangement
- Launcher and mixer
- Clip editor
- Browser
- Keys
- Appearance (with Themes under it)
- Agents and updates

A page starts with its first section's title (10 px `text.hint` over a 1 px `border`), level with
the top of the search field; 8 px above each next section. While searching, a title names the page
too ("Browser › Previews"). The page scrolls when it is taller than the dialog: a scroll bar in
the 12 px right of it, the wheel over it, and a control given the focus scrolled into view. Each
setting is a 34 px row with its name (11 px `text.primary`), a note under it
(10 px `text.secondary`, wrapped to the row's width, so a long note makes the row taller) and its
control on the right: a 34 × 15 px switch for yes/no, a segmented control for up to five choices, or a
260 px dropdown for more. A status readout (Audio › Status) is drawn in a `panel.background` panel
first on its page, and a row of commands (Plug-ins › Actions) first on its page, apart from the
settings. A group named Advanced is last on its page, folded behind a "> Advanced" heading until it is
clicked. The page is drawn under the title only; a page taller than a small window scrolls with the
wheel over it, as far as its last row and no further.

| Page › Section | Setting | Values |
|---|---|---|
| Projects and backups › Projects | Open projects in | Ask (default), New tab, Replace |
| Projects and backups › Projects | At start | Panel (default), New, Template, Last: what opens when Suhina starts without a project given (ADR 0010); Panel is the [start panel](#start-panel) |
| Projects and backups › Projects | Projects folder, Templates folder | A 300 px field each, ending in a 60 px **Browse…** button (the system's folder dialog); empty uses `Documents/Suhina/Projects` and `…/Templates`, shown as the hint |
| Projects and backups › Projects | Startup template | Shown with At start › Template: a 300 px field, a template's file name in the templates folder or a path, ending in a 60 px **Browse…** button (the system's file dialog) |
| Projects and backups › Backups | Backup interval | A 260 px dropdown: Before critical operations, Every minute, Every 5 minutes (default), 10, 15, 30 or 60 minutes, Every 4 hours, Never ([spec](../spec/backups.md)) |
| Projects and backups › Backups | Delete old backups | On (default): the newest 20 backups of each project are kept; Off |
| Importing › Dropping files | Tracks for dropped files | One track (default), One each; Ctrl while dropping does the other ([browser spec](../spec/browser.md) › Files) |
| Importing › Dropping files | Warp mode for samples | Rhythmic (default), Tonal, Texture, Smooth, High quality, Re-pitch: how a dropped sample with a known tempo is stretched |
| Agents and updates › Updates | Check for updates | On (default): once per start, asks GitHub whether a newer build is out ([spec](../spec/updates.md)); Off |
| Agents and updates › Updates | Update source | Nightly (default); Test builds as well while developer mode is on |
| Agents and updates › Advanced | Developer mode | Off (default); On lists test builds of pull requests as a channel |
| Audio › Output | Driver | Default (the host's own), then each host (WASAPI, ASIO, …): a 260 px dropdown |
| Audio › Output | Device | Default (the host's default device), then the host's devices; a saved device that is gone says so and the default plays |
| Audio › Output | Sample rate | The device's own (default), then the rates the device offers |
| Audio › Output | Buffer size | Default (the ASIO driver's preferred size, the one set in its control panel; 1024 frames elsewhere), then the device's sizes with their length in ms. An ASIO driver that takes one size has its size said as text ("2048 frames (46.4 ms)"), with a note that it is set in the driver's own control panel, instead of a dropdown |
| Audio › Output | Engine block | Where the device's buffer is not Suhina's to set — WASAPI shared mode, or a driver whose declared sizes the engine cannot render in — the row says *Engine block*, and on WASAPI its note names the period Windows gives the device in milliseconds (WASAPI reports that period in frames at each sample rate, lowest first); ASIO says *Buffer size*, with the driver's declared range in the note; WASAPI exclusive mode says *Buffer size* too, and asks the device for the period |
| Audio › Output | Exclusive mode | On, Off (default): WASAPI only; the note says when the device does not allow it |
| Audio › Output | Input | Off (default), Default (the host's default input), then the host's input devices with their channel count ("Line In (2 in)"); a saved device that is gone says so. Tracks with an audio input hear it |
| Audio › Cue | Cue output | Same as main (1/2) (default), then Outputs 3/4, 5/6, … as far as the device has outputs: a 260 px dropdown; a saved pair the device lacks is listed as "(not there)" and the note says the cue plays with the main output ([spec](../spec/cue-output.md)) |
| Audio › Cue | Cue volume | −12, −6, 0 (default), +6 dB |
| Audio › Status | Output, Latency, Key to sound, Input now | Read only: the device in use (", until X is back" when it plays in place of the chosen device X, which it goes back to once connected again), its measured latency and underruns, the longest a key on a MIDI controller takes to be heard (saying whether a track is armed, which keeps one block ahead), and the input device open with its channels and underruns; "List devices again" (120 px) on the Output row. Changes on this page run `audio.setOutput`, or `output.setCuePair` and `output.setCueVolume` for the cue |
| MIDI › MIDI inputs | Each MIDI input port | On (default), Off: the note says whether it plays the armed tracks or why it could not be opened; "None" when no controller is connected. Listed again every 2 s while the page shows; runs `midi.setInput` |
| Plug-ins › Editors | Editors | Window (default), Device view: where a plug-in's editor opens; the note says when the device view is not available on this system |
| Arrangement › Clip editing | Let audio clips overlap, Let MIDI clips overlap | On, Off (default): moved clips stack instead of replacing ([spec](../spec/arrangement-editing.md)) |
| Arrangement › Clip editing | Double-click makes a clip | On (default): a double-click on an empty slot (Launcher view) or an empty spot of a lane (Arrangement view) makes an empty clip of the track's kind — MIDI on a notes track, audio with no file yet on an audio track — (`clip.create`); Off: it does nothing ([spec](../spec/ui-session-view.md) › Clip slots) |
| Arrangement › Tracks | Track header side | Left, Right (default) |
| Arrangement › Groups | Empty group processing | Ask (default), Remove; remembers consent to remove an emptied group's effects, mixer state and routing for desktop edits. The conditional dialog offers Remove processing, Cancel and Remember my choice; cancelling leaves the complete operation unapplied |
| Launcher and mixer › Launching | Select launched clip | On (default), Off: launching a clip in the Launcher view selects it, so the detail area shows it ([spec](../spec/ui-session-view.md)) |
| Launcher and mixer › Mixer | Mixer control style | Field (default): the volume bar and the pan filled from its middle; Knob: a knob with its value beside it, in the Arrangement headers and the Launcher mixer ([spec](../spec/arrangement-editing.md) › Volume, pan, mute and solo) |
| Clip editor › Piano roll | Full-height piano roll covers | Edited track (default), Whole window ([clip editor spec](../spec/ui-clip-editor.md)) |
| Clip editor › Piano roll | Piano roll toolbar size | Normal, Large (default), Larger; the toolbar's box, gaps and icon strokes scale with it ([clip editor spec](../spec/ui-clip-editor.md) › Layout) |
| Keys › Mouse and key behavior | Click on empty grid, Right click on a note, Shift+right drag, Alt+right button, Duplicate key, Double-click on empty grid, Double-click on a note | The workflow settings, each set on its own; changing one makes the workflow **Custom**; kept in `keymap.json` ([shortcuts](../shortcuts.md) › Presets) |
| Arrangement › Time and play | Play from | Marker (default): Play and Space start from the play start marker; Selected clip: from the start of the clip selected in the Arrangement view, the marker moving there ([spec](../spec/arrangement-editing.md) › Play position) |
| Arrangement › Time and play | Playhead after Stop | Marker (default): back to the play start marker; Stay: the marker moves to where it stopped ([spec](../spec/arrangement-editing.md) › Play position) |
| Devices › Device panels | Device chain layout | Row (default), Stack |
| Devices › Device panels | Detail area width | Beside (default): the detail area starts right of the browser, which runs down to the status bar; Full width: it spans the whole window, under the browser too. Not used while the device chain is stacked ([spec](../spec/ui-session-view.md) › Window regions) |
| Browser › Browser | Browser side | Left (default), Right |
| Browser › Previews | Preview selected file | On (default), Off: selecting a sample or MIDI file previews it |
| Browser › Previews | Preview volume | −18, −12, −6 (default), 0 dB |
| Browser › Sample map | Sample map layout | Cloud (default), Grid ([sample map](../spec/sample-map.md)) |
| Browser › Sample map | Preview on map hover | On (default), Off |
| Browser › Sample map | Map sample length limit | 5, 10 (default), 30, 60 s |
| Browser › Tags | Color tag limit | 64 (default), 128, 256, 1024 color tags (`library.setTag`'s `limit`) |
| Appearance › Window | Window zoom | Three parts: −, the value ("100 %", a click goes back to 100 %), +; 50–200 % in 10 % steps, the size of the whole window ([spec](../spec/window-zoom.md)) |
| Appearance › Window | Animations | On (default), Off |
| Appearance › Waveforms | Waveform scale | Linear (default), dB ([waveforms](../spec/waveforms.md)) |
| Appearance › Advanced | Graphics renderer | GPU (wgpu, default), OpenGL (glow) |

**Appearance › Themes** features the active theme once in a full-width card whose thumbnail is
16:9 and at most 170 px high, followed by the other themes in two columns, each with a 16:9
thumbnail across the card's width. The thumbnail is the theme's `thumbnail.svg` drawn with the
values of the theme and variant shown; a theme without one shows a card filled with its swatch
color. Drawing cards does not install a theme; a 10 px gap separates them. The active card has
an accent border, the theme's name at 13 px and the variant's name under it in the caption style,
and clicking another card applies it immediately. A theme
with variants has a row of swatches under its name, the default variant first:
each is a `theme-swatch` element in the variant's swatch color, styled by the theme in use
(a rounded square by default), and the variant in use has a 2 px accent outline. The active card
ends its row with an outlined + box that adds a variant, greyed when the theme declares no quick
controls. Above it are Edit current variant and a More menu for file actions; right-clicking a
swatch or a card opens a menu of what can be done to it, with greyed items saying why.
Holding the active card clears the backdrop until the primary button is released.
Confirmations (delete, discard, unsaved changes) and the New theme and Theme info forms are
panels in place, never pop-ups.

Edit current variant opens a child view with Back to themes, the theme's and variant's names and
an Edited marker, the variant's Name, the theme's quick controls, and Save, Save as new variant
and Discard changes. An open picker keeps
the background undimmed while the primary button is held, even when stationary;
release restores dimming immediately.
See [brief](brief.md) › Themes.

**Shortcuts › Keys** lists every action under its group (File, Transport, View, Edit, Tracks, Commands): its
label (300 px, 10 px), its keys (130 px, 10 px mono `#DAD6D0`, "Press keys" in `accent` while
waiting), Change and Clear; Reset all at the top; a key bound twice in red above the list
([shortcuts](../shortcuts.md)).

**Plug-ins › Library**, under the Editors row: "Folders" (11 px), then one 18 px row per
folder: a 16 px checkbox (scans look in it), its path in 10 px `text.secondary` (`text.hint`
when off; the standard ones with "(standard)"), its format on the right in `text.hint` ("CLAP
and VST3", "VST3", "CLAP"), and for an added one a 64 px Remove button; a 20 px field to add
one, a format switch (All, VST3, CLAP, VST2 in `text.hint`, not choosable until VST2 is hosted,
and AU on macOS) and a 64 px Add button; a 34 px Scan row (the count found, switched off, failed
and built for another processor as its note, Scan and Rescan all on the right, run in the
background; while one runs, its progress line as the note and Stop scan across both buttons); a 34 px Plug-in manager row with **Manage plug-ins** on the right. Read and changed
through the `plugin.*` commands.

**Plug-in manager**, in the Settings dialog's place: the title (11 px) and the counts (10 px
`text.secondary`), Scan, Rescan all and Close on the right (Stop scan and Close while a scan
runs); a 260 px search field; the column
headings (20 px, 10 px `text.hint`, the sorted one `text.primary` with ▲/▼): On 28, Name and
File sharing what is left (42 % and the rest), Vendor 130, Type 72, Format 52, Version 70,
Status 96, and 84 for **Scan again**; 20 px rows, hover `panel.hover`, a plug-in's name in
`text.value` (`text.secondary` when switched off), a failure's status and reason in the
recording red ([plug-in manager](../spec/plugin-manager.md)).

The app keeps them in `settings.txt` (`key = value` lines) in its app-data folder, the theme in
use as `theme = <id>`; unknown lines are skipped with a warning in the status bar.

## Project dialog and save prompt

File › New or open (Ctrl+N) and Open (Ctrl+O, the path field takes the keys) show a dialog over
the window, as the plug-in loading dialog: the window dimmed with `window.background` at 60 %,
a 620 × 380 px panel, `panel.background` with a 1 px `border.strong` border, a 20 px
`control.background` title "New or open a project" with Close on the right. Escape closes it;
shortcuts wait while it shows.

| Part | Spec |
|---|---|
| New (left half) | "New" heading (10 px `text.hint` over a `border` hairline); a 20 px row "New blank project" with "4 tracks, 2 returns, 8 scenes" on the right; "From a template" and the templates folder's `.suhina` and `.als` files by name, 20 px rows that scroll, "Suhina project" or "Live Set" on the right; "No templates yet: File › Save as template" when there are none; the folder at the bottom in 10 px `text.hint` |
| Open (right half) | A path field (hint "Path to a .suhina or .als file"; Enter opens; quotes around a pasted path are dropped), a 64 px **Browse…** button (the system's file dialog, offering `.suhina` and `.als`; the dialog stays behind it, and a project chosen opens) and a 56 px Open button; "Recent": the projects opened and saved lately, newest first (12 kept), the name and its folder, or "Nothing opened yet" |
| Rows | Hover `panel.hoverBackground`; name 11 px `text.primary`, note 10 px `text.hint` |

A new project opens in a new tab. Save (Ctrl+S) writes the project's own `.suhina` file; the first
time, Save as (Ctrl+Shift+S) and Save as template ask in a 420 px prompt: Name and Folder fields
(the projects folder, the project's own folder, or the templates folder; Folder ends in a 64 px
**Browse…** button, the system's folder dialog), the file that will be
written under them (in the recording red when it is there already and will be replaced), Cancel
and Save (Enter). A name with `/`, `\` or `:` cannot be saved.

Closing a project, opening another in its place or quitting while a project has unsaved changes
first shows a 420 px "Unsaved changes" prompt in the same style: "Save the changes to *name*
before closing it?" (or "opening another project in its place", "quitting") in 11 px
`text.primary`, and Cancel, Don't save and Save (Enter) at the bottom right; Escape cancels.
Quitting asks about each project with changes in turn; Save on a project without a file shows
the save prompt first, and cancelling it cancels the close.

On start, a backup a crash left that is newer than its project file shows a 520 px "Backup found"
dialog in the same style ([spec](../spec/backups.md) › The offer on start): "Suhina closed before
*name* was saved." and "A backup from *date time* is newer than the project file." in 11 px
`text.primary`, and Ignore, Show the folder and Open the backup (Enter) at the bottom right, 120 ×
18 px each; Escape and Close ignore it. Several backups are offered one after another.

**Browse…** buttons ask the desktop app to show the system's own dialog (`pick.rs`; the app uses
`rfd`: the native dialogs on Windows and macOS, the desktop portal on Linux) and put what is
chosen in the field; cancelling leaves it as it was. The dialog opens in the field's folder
(the projects or templates folder) when it is there. Every path can still be typed.

## Start panel

While no project is open, the start panel (`start_panel.rs`) fills the area below the menu and
control bar on `window.background`; the browser is hidden while it shows (Ctrl+B's setting keeps
its value for when a project opens), and Ctrl+N (File › New or open…) does nothing there, since the
panel offers the same: at start when Settings › Projects and backups › Startup project is Panel (the default), and
after the last project is closed. Its content is at most 820 px wide, centred, 24 px from the
top. Files dropped anywhere on it open as on the rest of the window.

| Part | Spec |
|---|---|
| Actions | Three 132 × 24 px buttons along the top, 6 px apart: **New project** (a blank one), **From a template** (shows the Templates tab), **Open…** (the system's file dialog; a project chosen opens) |
| Drop hint | One line under the actions, 11 px `text.secondary`: "Drop a project (.suhina) or an .als file here to open it"; the status bar says the same at start |
| List | A `panel.background` card with a 1 px `border`: the tabs **Recent** and **Templates** (11 px, the chosen one `text.primary` over a 2 px `accent` line, the other `text.hint`) and a search field up to 200 px wide on the right (hint "Search") that filters both lists by name, ignoring case |
| Recent | The projects opened and saved lately, newest first, as 20 px rows: the name, and on the right when it was last saved in words ("Just now", "5 minutes ago", "Yesterday", "3 weeks ago", "Last year"), or its folder when that cannot be read; the whole path as the tooltip. A click opens it as File › Open would; right-click › **Remove from list** takes it off `recent.txt`. "No projects yet: start a new one, or drop a project here" when there are none |
| Templates | The templates folder's projects as in the project dialog; a click makes a new project from one; the folder in 10 px `text.hint` at the bottom |
| Audio | A 240 px card on the right: "Audio" heading, Output, Sample rate and Buffer as the settings choose them ("Default" when unset), and an **Audio settings…** button that opens Settings › Audio. Below 560 px of width it goes under the list |
| Footer | "Suhina" and the version on the left, 10 px `text.hint` |

## Device panel

| Part | Spec |
|---|---|
| Panel | `panel.background`, panels 1 px apart, end of chain is empty `window.background` |
| End of chain | In a row, after the last panel, a 24 px wide slot as tall as the panels, `drop-target[kind="append"]`: its box as the sheet styles it and a + in its `color`, named "Add a device to …". A click opens quick add for that track with devices only; a drop on it or after the last panel adds the device in its usual place: audio effects at the end, instruments and MIDI effects among their roles. No hint text is drawn over the chain |
| Header | 20 px, `control.background`, 6 px padding: on switch, name (the preset's name for a device added from a preset, else the device's own; hovering the name says "Preset of <device>" for a device added from a preset and nothing extra for one without), and what it is on the right in 9 px `text.hint` (Suhina, CLAP, VST3, VST2, or "Not supported (<format>)" for a device of another DAW). A right-click anywhere on the panel opens its menu: **Remove device** (`device.remove`); the panel's hover says so. A click on the panel selects the device: a 1 px `selection` outline (yellow; one at a time), and the Delete key takes the selected one off the track |
| On switch | An 11 × 11 power symbol (a ring open at the top and a stroke down into it, 1.4 px); on: in `text.primary`, or the theme's `background-color` for `button#control-device-on[checked]`; off: in `text.hint`, or the theme's `border-color` for it, name `text.hint`. A click bypasses the device or enables it again (`device.setEnabled`): a bypassed **effect** passes the sound through untouched, and a bypassed **instrument**'s notes play the track's plain tones (as on a track without an instrument); either way its settings are kept. The switch's hover and label say which way a click goes: "Bypass <name>" / "Enable <name>" |
| Parameters | The compact panel, at most 168 px high under the header ([sdk-custom-ui.md](../spec/sdk-custom-ui.md) › Compact and expanded panels): a layout's canvas, or the generated list, 260 px wide, one 24 px row a parameter in its order (its name on the left, the stock `.sd` control, the value with its unit on the right), scrolling past 168 px. Built-in effects, instruments and MIDI effects, `.sd` devices and running plug-ins all have one; a change is `device.setParam` |
| Bowed-string panels | Violin, Viola, Cello and Double Bass use a compact 408 × 140 canvas and an expanded 428 × 204 canvas, each binding all 15 parameters and drawing the green Expression value graph; both canvases share the layout across the four instruments |
| Expand | On a device with an expanded panel, a 12 px button left of what it is, two corners pointing out in `text.hint` (`text.primary` hovered or open): "Expand <name>". It opens the expanded panel over the main area: a 26 px title row in `control.background` with the name in 11 px and a 24 × 20 px close button ("Close expanded panel"), the canvas centred under it on `panel.background`, scrolling when the area is smaller. A canvas marked `strip` opens instead as a strip at the bottom of the main area, over the device row, its canvas stretched to it on each axis; its header is the strip's resize handle (drag up or down, 80 points to the whole area, or 238 for a strip with a display such as the EQ's, `ResizeVertical` cursor, a double click fits it to its canvas), and a dialog opened over it stays on top. Escape (once a menu open in it is closed and a value typed into is let go), the close button or a second click closes it |
| Plug-in | A 16 px row with where it stands, 10 px: the plug-in's name and vendor (and its latency in frames) in `text.secondary` while it runs; "Loading …", "Not running" (the project is not playing) or "Not installed; kept with its settings" in `text.hint`; "Crashed: …" or "Could not start: …" in `recording`. Under it a 96 × 18 px button, `control.background` (hover `control.hoverBackground`), 1 px `border.strong` border, 10 px `text.primary`: "Open editor" or "Close editor" while it runs, "Restart" after a crash; none otherwise. It runs `device.openEditor`, `device.closeEditor` or `device.restart`. While the plug-in has listed parameters, a **Configure** word in its header, left of **Sidechain**, opens the plug-in's parameter manager over the main area, in the plug-in manager's style: a library sidebar, a searchable table of parameters with a check box, name, group, value, **Slider**/**Knob** control and shown/hidden state (its heading check box shows or hides every filtered row at once), a detail panel for the one picked last, **Show all** and **Done**; its title row drags it about the window ([plugin hosting](../spec/plugin-hosting.md) › Choosing the parameters a panel shows). With Settings › Plug-ins › Editors › Device view, an open editor sits under the button, 6 px in: in a row the device is as wide as the editor plus 12 px (at least 220 px) and the detail area at least as tall as the tallest open editor; stacked, the device is as tall as the editor needs; what does not fit is cut off at the panel's edge |
| No parameters | Another DAW's device: "Kept so the chain keeps its shape"; a built-in effect or instrument without parameters: "No parameters" (10 px `text.hint`) |
| Embedded editor | A plug-in's editor shown in its panel: the panel takes the detail area's whole height and the editor is fitted to the room under the panel's header when the plug-in allows resizing (a fixed-size editor keeps its size). The area opens tall enough for the editor once, as it opens; after that its height is the user's, set with the splitter, and is not held to the chain's panels (#689) |
| Stacked | In a column 272 px wide by default, each device is as tall as its compact panel (20 px header, 6 px padding, then its canvas or its list up to 168 px; a plug-in as tall as its state row and button, then its list or an open embedded editor), 1 px apart |
| Menu | The device's name in a field, applied with Enter (`device.rename`); on a device that reads a key, **Sidechain: …** with its choices ([sidechain](../spec/sidechain.md) › As built); **Group** (Ctrl+G, `device.group`), **Duplicate device** (`device.duplicate`), **Remove device**; on a device group also **Ungroup** (Ctrl+Shift+G, only with one branch) and **Add branch** ([device groups](../spec/device-groups.md)) |

### Device group panel

A device group ([spec](../spec/device-groups.md) › The device panel) is one panel in the chain, 260 px wide in a row (the column's width stacked), followed by the devices of its shown branch as the chain's own panels; nested groups do the same.

| Part | Spec |
|---|---|
| Header | 20 px as a device's: on switch, name, then **Mix** (62 px) and **Gain** (66 px) value fields 2 px in from the header's edges, 2 px apart, then the remove ×. A value field is `control.background` (hover `control.hoverBackground`), its label 10 px `text.hint` on the left, its value 10 px `text.value` on the right; dragged sideways it changes (Mix 0.5 % a point, Gain 0.1 dB a point), a double-click resets it (100 %, 0 dB); the values go out while dragging, as `device.setParam` continuous edits |
| Macro row | Under the header, only once a macro maps a parameter: 36 px tall, 38 px apart, 6 px in, the eight macros in equal cells. A knob (the cell's width less 6 px, at most 22 px; disc `device-control[kind="knob"]`'s background, ring its `color`, pointer its `accent-color`, sweeping 270°) with its name under it, 10 px tiny text clipped to the cell; a macro that maps nothing has its ring, pointer and name in `text.hint`. Dragged up and down (400 px the whole travel, Shift a tenth of that), double-click back to 0; every frame of a drag goes out as `device.setParam` on `macro.N`, one gesture, one undo step |
| Mapped parameter | A control whose parameter a macro maps has a 2.5 px dot in `accent` in its top right corner; its drags send nothing; its right-click menu has **Unmap from** *the macro's name*. Any other parameter of a device inside a group has **Map to macro ▸** with the group's eight macros by name |
| Branch row | 18 px tall, 20 px apart, 6 px in: the name (a click shows that branch's devices after the panel; the shown branch on `control.activeBackground`, a muted one's name `text.hint`), its volume (44 px, "-6.0 dB") and pan (32 px, "C", "25L", "40R") value fields, then **M** and **S** (16 px each, 2 px apart; M lit as a track's toggle, S on `accent`). Volume and pan are drafts while dragged and set once when let go (`branch.setVolume`, `branch.setPan`), one undo step a drag; a double-click resets them to 0 dB and the centre |
| Add branch | A last row "+ Branch", `window.background` (hover `control.hoverBackground`), 10 px `text.hint`: `branch.add` |
| Inside a group | A device after a group's panel has a 2 px `accent` line along its top, one more 3 px lower for each group further in |
| Picks | Ctrl+G groups the devices picked on the track (next to each other) in the place of the first; Ctrl+Shift+G takes the picked group of one branch apart. Devices inside a group are not picked yet |

A drum kit is a group whose panel shows a four-by-four pad grid in place of the branch rows, with
its pad mixer and shared returns opening beside it at the same height;
[drum kit](../spec/drum-kit.md) › Panel describes it.

## Plug-in loading dialog

Shown over the window while the active project's plug-ins start (`crates/ui/src/app/loading_dialog.rs`),
until none is loading or it is sent to the background; a project opened next shows it again.

| Part | Spec |
|---|---|
| Behind | The window dimmed with `window.background` at 60 %; clicks there do nothing |
| Panel | 360 px wide, centred, `panel.background`, 1 px `border.strong` border; 20 px `control.background` title "Loading plug-ins · <project>" in 11 px `text.primary` |
| Progress | A 4 px bar, `control.background`, filled with `accent` for the share ready; under it 16 px rows in 10 px: "N of M ready, K not installed" `text.secondary`, "Loading <name>" `text.hint` (six, then "and N more"), "Could not start <name>" `recording` |
| Button | 150 × 18 px, bottom right, as the device panel's: "Continue in the background"; Escape does the same. The project plays meanwhile |

## Splash

Shown while Suhina starts (`crates/ui/src/app/splash.rs`), drawn inside the main window over its
first frames rather than in a window of its own: a second window would need its own GL or wgpu
context, the slowest part of starting, and one window that shrinks and grows would fight the
main window's remembered size and position (and Wayland lets a program neither place nor
re-decorate its window). The window opens; the splash is drawn for at least two whole frames and
0.2 s, so it is on screen; then the desktop app starts the browser's library, the sample map and
the project asked for, and the splash fades out over the window that is ready. Frames alone are
not enough: on macOS the first frames are drawn before the window has come on screen, so a
splash that went after them was never seen.

| Part | Spec |
|---|---|
| Behind | The whole window `window.background`; clicks there do nothing until it has gone |
| Panel | 300 × 200 px (smaller in a smaller window), centred, `panel.background`, 1 px `border.strong` border |
| Logo | The Suhina logo (`assets/brand/suhina-logo.svg`) 200 px wide (24 px clear of the panel's sides in a narrower one), its centre 12 px above the middle; the name in `text.primary`, the wave in its own `#FFD97D`. The app fills the file's paths itself (`crates/ui/src/kit/logo.rs`, tiny-skia) at the screen's pixel density; if that fails, "Suhina" in 13 px `text.primary` instead |
| Version | "Version x.y.z" (the app's `CARGO_PKG_VERSION`), 10 px mono `text.secondary`, under the logo |
| Status | "Starting", 10 px `text.hint`, centred at the bottom |
| Going | Fades out in 120 ms once the start-up work has run, it has been shown for 1 s, and 0.3 s have passed since the first frame after that work (where the window comes on screen only once the work is done, it is still seen there); at once with animations off |

## Clip properties

The detail area for a selected clip, on the arrangement or in a clip slot: a 196 px `panel.background` column with the clip's name
(20 px title, 11 px) and 16 px rows of label (10 px `text.secondary`) and value (10 px mono
`#DAD6D0`): Track, Start (bar.beat; for a slot's clip, Scene and its number), Length (bars.beats), Loop, then Gain, Fade in and Fade out (beats,
"-" for none) for an audio clip, or Notes for a MIDI clip; a value keeps 52 px clear of its label, so a long track name is shortened
rather than drawn over it. The track's device chain follows to the right (in a row) or below (stacked:
the column is then as tall as its rows). For a MIDI clip the piano roll (below) takes the place of the
device chain. Editing the properties is planned.

For a clip with an editor (a MIDI clip) the title row ends in the **Clip / Devices** switch, 6 px
from the column's right edge: a segmented control 15 px high, two 44 px parts 1 px apart, "Clip"
and "Devices" in 10 px; the part on is `text.value` (`#DAD6D0`) with `window.background` text, the
other `control.background` (`control.hoverBackground` hovered) with `text.secondary`, and the change
eases over 120 ms. The clip's name keeps 6 px clear of it and is shortened with an ellipsis. On
**Devices** the column stays and the track's device chain takes the piano roll's place
([clip editor](../spec/ui-clip-editor.md) › Where it opens).

## Follow action

**(proposed)** The detail area for a selected slot clip starts with its follow action
([Launcher view spec](../spec/ui-session-view.md) › Detail area: follow action): a 196 px
`panel.background` column in a row, or 140 px at the top of the stacked column.

| Part | Spec |
|---|---|
| Title | 20 px, "Follow action" 11 px `text.primary`, 6 px padding; the on switch at its right |
| On switch | 32 × 15, "On" / "Off" 10 px; on: `accent` with `window.background` text, off: `control.background` with `text.secondary` |
| Rows | From 6 px under the title, 18 px apart: a 10 px `text.secondary` label (`text.hint` while off) in 64 px, the 15 px control in the rest |
| Time, chances | Value fields: `control.background`, value right-aligned 10 px mono `#DAD6D0`; a chance's share fills from the left in `control.playingBackground`; a linked time, or a chance of 0, in `text.hint` |
| Linked | 32 × 15 toggle as Track on: `#D0CCC6` with `window.background` text on, `control.background` with `text.hint` off |
| Actions | Dropdowns (above); the menu lists the actions, then "Jump to scene N" |

## Clip editor (MIDI)

Built so far (`crates/ui/src/detail/piano_roll.rs`, the ruler in `crates/ui/src/detail/piano_roll_ruler.rs`): the 36 px ruler (the 14 px clip loop row over 22 px of bar numbers and lines, with the start and end markers), the 26 px scale strip, the 60 px
key column, the note rows, notes and the velocity lane (72 px, or 30 % of the detail area's height
when that is less, with 127 and 1 in its scale column). Rows are drawn as white-key rows
(`panel.background`) and black-key rows (`window.background`) until the clip has a scale; with
one, the rows of the keys in the scale are `control.background`, its root's `control.hoverBackground`,
and the others `window.background`, and each key in the scale has a 2 px mark at the right edge of
the key column, 1 px in from the column's line, in `text.secondary` (the root's `text.value`); the
grid's lines are `border`, bar lines `border.strong`; the grid outside the part of the content the
clip plays (before its start marker or loop, past its loop's end or end marker) is darkened, and
the notes there are drawn at 0.45 of their opacity.
A rectangle being dragged is a 1 px `text.secondary` outline. The toolbar is built too
([#442](https://github.com/suhina-daw/suhina-daw/issues/442), icons
[#443](https://github.com/suhina-daw/suhina-daw/issues/443) and
[#460](https://github.com/suhina-daw/suhina-daw/issues/460)): 22 px at **Piano roll toolbar size** Normal on
`panel.background` with a
1 px `border` under it, 28 px at Large (the default) and 33 px at Larger, with the 14 px icon box,
the 3 px gap and the 1.1 px strokes scaled by the same factor (so at Large the box is 17.5 px and
the stroke 1.4 px), and never taller than the room the editor has; 32 px in from the left, the tools Select, Draw, Paint,
Erase, Slice and Mute as icons drawn in code (1.1 px strokes at Normal: an arrow, a pencil, a
brush, a slanted eraser block with a lighter rubbing end, a blade, and a speaker with a cross),
3 px apart, the chosen one `control.activeBackground` with a `text.primary`
shape, the others `control.background` with a `text.secondary` shape; each has a tooltip and an
accessible label of its name and key ("Draw (2)"). The pointer over the grid takes the tool's
shape: an arrow, a crosshair, an eraser (the eraser icon, not a no-entry sign), a text cursor, an
arrow, an arrow. After a 1 px `border.strong` divider and 5 px,
the note clipboard's Cut, Copy, Paste and Duplicate icons, greyed out (`text.hint`, no highlight)
when there is nothing to act on; then the quantise icon (notes snapping onto a line), which shows
Quantise in the Transform tab of the clip panel's note tools, and the **MIDI tools** icon (three
horizontal sliders, `control.activeBackground` while the tools show), which shows and hides them,
and the **Audition** icon (headphones: a 1.1 px band over two filled 3 × 5 px cups,
`control.activeBackground` with a `text.primary` shape while on, off at start; accessible label
"Audition"), which makes drawn and moved notes sound once.
4 px after it the 96 px **workflow menu**: the mode's name in 10 px `text.value`, its menu
the four modes as selectable rows, a divider, and one row per workflow setting ("Double-click on a
note: Deletes it") opening a submenu of its choices, the chosen one highlighted; it is left out when
the toolbar is too narrow for it and the grid menu.
After it the 64 px **ghost menu**: "Ghosts" in 10 px `text.value` (`text.hint` while it
shows none), its accessible label and tooltip naming what it shows ("Ghost notes Playing
together"); its menu the rows None, Playing together and This track, the chosen one highlighted, a
divider, and **Clip…** opening a submenu of every other MIDI clip ("Walk on Bass at bar 17"),
scrolling past 320 px. It is left out, before the workflow menu, when the toolbar is too narrow for
it and the grid menu. **Ghost notes** are plain rectangles in their own track's color at 0.25,
under the clip's notes, with no name, edge or velocity stem
([clip editor spec](../spec/ui-clip-editor.md) › Ghost notes).
After it the **Scale menu** (at most 56 px): "Scale" in 10 px `text.value` (`text.hint` while the
clip has no scale), its accessible label and tooltip naming the scale ("Scale D dorian", "Scale
off"); its menu the row Off, a divider, **Root: D** and **Mode: Dorian** opening submenus of the
twelve roots and the modes, a divider, and the toggles **Fold** and **Fold to scale** (greyed out
without a scale), the chosen ones highlighted. The workflow, ghost and Scale menus each take the
width their button needs, 4 px after the one before; the Scale menu is left out when the grid
value would not fit after it, and the "Grid" caption is left out first when it needs the room.
Folded, the rows are drawn the same way with no gap for the keys left out, and every key-column
row is named in 9 px mono `text.secondary` when it is at least 8 px tall
([clip editor spec](../spec/ui-clip-editor.md) › Scale and key).
Each toolbar menu's button ends in a small filled triangle, 6 px wide, drawn as a shape 7 px from
its right edge in the button's text color.
At the right end
"Grid" in 10 px `text.hint` and a 76 px grid menu button (its value in 10 px mono `text.value`). Its menu lists, in 10 px text and separated by dividers: **Snap to grid**; the heading
"Adaptive grid" in `text.hint` and the five widths; the heading "Fixed grid" and the nine values;
**Narrow grid** and **Widen grid**; **Triplet grid**. Each entry's key is right-aligned in 10 px
mono `text.hint`; the chosen entries are highlighted as selected, and an entry the control bar
cannot hold is greyed out while the piano roll follows it. Then the
**Hide editor** button: a box as tall as the tool buttons with a 1.1 px × in `text.secondary`
(`text.primary` on `control.hoverBackground` hovered), 3 px from the right edge. The piano roll's
least height is 132 px of detail area, and 16 px more for each row of the strip of several picked clips, up to four (the toolbar, the 36 px ruler and five 12 px key rows; the
velocity lane is left out when it would leave fewer than five rows or be under 12 px). The lane's
top edge (the 1 px `border.strong` line over it) is grabbed within 3 px either side, the pointer a
vertical resize cursor: dragged, the lane is 24 to 480 px tall, never leaving fewer than five key
rows. A velocity line being drawn in the lane is 1 px `accent`; an Alt+drag on a note shows its
velocity over it, "Velocity 112" in 9 px mono `text.primary` on a 76 × 14 px `control.background`
box with 2 px corners. Notes a draw or
paint drag is making are the track color at 0.7 with a 1 px `text.primary` inset; notes an erase
drag has passed over fade to 0.12; the cut line of a slice drag is 1 px `accent`, and a note it
would split is marked with a 1 px `accent` line over it. A key with the pointer over it, or one
that is playing, is `control.hoverBackground`. A **muted** note is the track color at 0.25 with a
1 px dashed `text.hint` outline under its 1 px `text.primary` inset when selected, and its velocity
stem is `text.hint`; it keeps its name and position.
Pulled to the top with **Edited track**, the Arrangement view's
one lane is `panel.hoverBackground` with a 2 px `accent` edge on its left, its header
`control.background` as a selected one. The quantise block is built at the top of the MIDI tools
column (112 px: a 20 px title "Quantise", then one row each for the 64 px Grid menu, the 150 px
Amount slider with its value behind it, the "Move ends too" box and the two 18 px buttons
**Quantise notes** and **Close**; nothing is placed beside a field whose value would fall off the
column's edge); the clip's own properties stay in the properties column beside it, and the block is
no pop-up.
The rest of this table is planned.

| Part | Spec |
|---|---|
| Columns | Clip properties 196 px · MIDI tools 112 px · editor (the tools column is not drawn with the detail area stacked) |
| Clip properties | 20 px title with 2 px clip-color strip; 6 px padding and group gap; each pair = labels row (10 px `text.secondary`) and values row (15 px mono fields); Loop as a 15 px toggle; with notes selected, a Notes row "N of M" and, under it, From, To, Pitch and Velocity rows in the same pair shape, all 10 px/15 px |
| MIDI tools | 112 px on `panel.background` with a 1 px `border` on its right; 10 px head ("Selected notes" / "Whole clip") with a 10 px `text.hint` count under it; the quantise block (above); Transpose as a 64 px value field with −/+ steppers; then a two-column grid of 18 px buttons (×2, ÷2, Fit scale, Invert, Humanise, Reverse, Legato, and the velocity Randomise) plus a Ramp row of two 48 px fields (From, To) |
| Toolbar | 22 px at Toolbar size Normal, 28 px at Large, 33 px at Larger (built: the six tool icons, the clipboard's four, the quantise icon, the MIDI tools icon and the grid value); later also tabs (current has a 1 px underline), divider, Fold, Scale (on = `#DAD6D0`), scale name |
| Ruler | 36 px: the 14 px clip loop row, then 22 px of bar numbers (10 px mono `text.value`) and `border.strong` bar lines (built); later beats `text.hint` and beat lines `#3F3D3A`. The start marker is a 1 px `text.primary` line down the bar-number row with a 6 × 7 px flag at its top pointing right; the end marker (a clip that does not loop) the same flag pointing left. Within 4 px of a marker a press drags it (the cursor shows resizing); anywhere else a drag zooms time (up out, down in) and scrolls it (sideways) (built) |
| Clip loop | 14 px row on `window.background` with a 1 px `border` under it; a 6 px bar, centred, from the loop start to the loop end: looping, `control.activeBackground` with a 1 px `text.secondary` inset and 2 × 8 px handles `text.primary`; not looping, where turning the loop on would put it, `control.background` with a `text.hint` inset and handles. Within 4 px of a handle a press drags it, the middle moves the loop (the cursor grabs), on the piano roll's grid, Alt for free; a click on the bar turns the loop on or off (built) |
| Scale strip | 26 px with a 1 px `border` on its right, `panel.background`; octave names in 9 px mono `text.secondary`; the row under the pointer named in a 23 × 13 px chip, `text.primary` behind `text.inverse`, radius 1 |
| Key column | 60 px with a 1 px `border.strong` on its right; black keys 40 px wide, the row's height; a white key runs on past a black key's tip to the middle of its row; 1 px lines only under F and C; names 9 px mono, 5 px from a white key's right, 4 px from a black key's; shading from dark on the left, clear at two thirds, to light on the right, and on a black key from clear to light; a 2 px scale mark along the right edge; styles Bone, Stone and Night, values in `crates/ui/src/detail/piano_roll/keys.rs` |
| Range being selected | `accent` at 11 % over the rows, 1 px dashed `accent` edges, only while the drag lasts |
| Note rows | Scale rows `#23221F`, others `#1A1917`; 1 px row lines `#31302C`, under C `border.strong` |
| Note | Track color; opacity 0.4 + 0.6 × velocity / 127; name in 9 px from 2 px inside its left edge, cut at the block's edge, in `text.inverse` from an opacity of 0.55 and `text.primary` under it; 1 px gap to neighbours; selected = 1 px `text.primary` inset |
| Velocity lane | 72 px default (resizable); 36 px scale column (127, 64, 1); one 1 px stem per note with a 5 × 2 head, chord notes 4 px apart; selected stem `text.primary` |
| Velocity tools | 18 px: Randomize, Ramp, Deviation as small value fields |

## Local UI polish: Arrangement and transport

The control bar is 40 px tall; custom transport fields and buttons are 28 px tall with
6 px vertical padding. Dense list rows retain their existing height. Arrangement headers
default to 336 px wide; new lanes default to 40 px; existing saved dimensions and manual
resizing remain in use. Header surfaces use `track.headerBackground` and
`track.headerSelectedBackground`, both editable theme colors, with a colored edge band
and a selection outline. Muting, solo, arming, cueing, routing and sends remain available.

### Track button experiment

Shared solo, cue, arm, track-on and automation surfaces have a thin theme-colored outline,
a distinct focus outline and a small proportional corner radius. Arrangement buttons are
22 px wide (track-on remains 30 px). At roomy widths, the name and sends occupy the top
line and transport-related track controls, volume and pan sit below. Narrow headers retain
the compact layout: the volume row starts directly below the automation button, using
its full available width before the sends and pan. Sends, meters, routing, selection and command identifiers are preserved.
The radius is currently a shared drawing rule, not yet an exposed appearance setting.

### Header proportion refinement

The default header width is 336 px, with a 72 px minimum volume field before the compact
layout takes over. The pan field is 40 px wide. Track names use a 12 px label, separate
from the 10 px values. The horizontal volume uses a capsule silhouette with its level fill
clipped inside that silhouette and 8 px horizontal text padding. Existing header resizing
and compact layouts remain available. These dimensions are still implementation constants.

### Send fields and active value targets

Arrangement sends use 64 px labelled fields with destination letters, numeric dB values and a small level rail.
Dragging, double-click reset, numeric entry and pre/post context actions retain their commands.
The pre-fader dot remains visible. The active numeric target uses an outside rounded accent
ring so later surface drawing cannot leave sharp corner fragments; it does not change the
background fill. Keyboard handling is unchanged.

### Send overflow

Sends remain on one horizontal line. When the available width cannot fit them all, reserve
space for previous/next arrows and show a window of the send list. Shift plus mouse wheel
over the send area moves that window by one destination per wheel event; the timeline
does not scroll simultaneously. Each track keeps its own offset, clamped when the return
count or header width changes. No automatic track-height changes or wrapping.

### Quiet timeline grid

Arrangement bar lines and track separators read `grid.major`; subdivisions read `grid.minor`.
These are independent editable theme colors rather than shared panel/border colors. Studio
Light uses pale warm-grey lines, following the Suhina website visual direction. Grid spacing
and snapping are unchanged; bars remain stronger than subdivisions.

### Typography, track tint and clip hierarchy

Manrope explicitly uses weight 500; the variable font asset defaults to weight 200 and must
not be used without selecting its weight. UI text is 12 px and small labels/values 11 px.
Track header surfaces mix the theme background with the chosen track color strength (82 percent by default, matching clips). Selection lifts
that surface 7 percent toward the theme text color. The edge band retains the track color.

Clips use one strong color surface (82 percent clip color, 94 percent selected) with a 3 px
leading edge, without a contrasting title stripe. A clip tall enough for its title reserves that strip for the name; note/waveform
previews start below it with a gap. Short clips omit the title rather than painting it over
the preview. Waveforms, MIDI previews and ARA notes share the chosen content ink: dark by default, or Light, Auto or Custom in Arrangement settings. Audio clip color strength has its own live percentage slider. Muting reduces color strength while preserving the source hue.

### Compact track-header default

New Arrangement lanes default to 40 px and return rows to 20 px, with a 336 px header. The quick-expanded 40 px
two-row layout uses 16 px controls, 2 px vertical padding and a 4 px row gap. At 60 px or
more the name uses 14 px text and controls use 20 px rows with 6 px vertical padding. Below
that height the compact metrics remain in use. Solo/cue/arm controls are 26 px wide. Manual
resizing remains available. Arrangement volume fills use the neutral `text.value` color
(soft white in dark themes), including Main. Values use contrasting ink over the filled
portion and normal text over the unfilled portion. The selected-header outline is 1 px and more restrained.

Arrangement clips retain a strong track-derived fill against the subdued grid. Selection lifts
brightness within the same hue; track headers use a restrained brightness lift and color-aware
outline rather than a global blue fill. Clip names reserve a top strip above content previews.

### Minimal control hierarchy

The Arrangement grid blends major lines 55 percent and minor lines 35 percent toward their
editable theme tokens from the canvas background. Horizontal lane boundaries follow the major
line strength. Clip titles reserve up to 22 px (less than half the clip height), with 7 px left inset and 12 px type. Content stays below
the title. A contrasting, same-hue leading edge is 3 px, widening to 4 px when selected; selection
outlines are 1 px. Loop seams use half the leading-edge contrast with a 1 px continuous vertical line and a
canvas-colored shallow circular top cutout (up to 1.25 px deep); there is no bottom notch.

Track buttons keep their filled hit areas but draw outlines only on hover or keyboard focus.
Sends show their destination, value and level rail without an idle box. Secondary routing fields
are text and chevron until hovered or focused. Menus, keyboard focus and drag targets remain available.

A single-row Arrangement header reserves a 48–80 px volume field after the name whenever
28 px of name space remains. It uses the same drag, keyboard and reset behavior as the expanded
volume field; pan and sends remain in the expanded rows.

The automation visibility button stays at the leading edge of the header in compact, default
and expanded layouts; it is not moved to the trailing edge when the row shrinks.

Ordinary tracks and returns have a leading quick-expand arrow: return rows compact at 20 px by default, regular tracks expanded at 40 px, restoring the last expanded height after a collapse. Compact rows use
18 px solo/cue/arm controls, a 24 px track toggle and 2 px vertical padding.

Clips with a visible title have a 1 px separator below it, using 40 percent of the leading-edge
contrast. It runs from the inner edge of the leading stripe to the right edge. Short clips without
a title omit this separator, preserving the full preview area.

### Named row sizes

Arrangement › Track sizes has Tiny, Compact, Small, Medium and Large defaults, independently for
tracks and returns. Each size has a tuning slider; Advanced offers directly editable pixel fields.
Neighbouring sizes bound each slider, preserving strict order. The same presets are available
through Resize all in the header corner beside the returns toggle and waveform zoom. Below
210 px header width the returns toggle moves to the middle line to avoid overlap. Value-field
keyboard focus uses a neutral `text.secondary` outline. Ctrl/Cmd+wheel adjusts a value field;
Alt+wheel remains available to zoom track heights.

Loop notches scale with the on-screen pass width and disappear below 64 px per pass. The
continuous loop separator remains, and live right-edge resizing reveals new boundaries before release.

Surface gradients are set in a theme's `theme.css` (`window { panel-gradient; track-gradient;
clip-gradient; }`), separately for Panel, Track and Clip; no project track or clip colors are
rewritten.
Content refraction uses one foreground-free substrate per frame, inserted before sharp
labels, controls, notes and waveforms.

### Application identity bar

The 28 px application bar precedes the menu. Suhina is always present; Appearance chooses
Left or Centre. Optional project name/unsaved marker and tempo/time signature share their own
position. Single-line text truncates with an ellipsis inside separate cells before reaching
the three 32 px window buttons. On Windows this replaces native decorations, supports dragging,
double-click maximise and a 5 px resize edge/corner. Other platforms keep the system's title bar, which names the window, and show no application bar.

Arrangement track headers and Launcher column headers show a non-interactive type marker immediately before the track name, on the name row: a miniature keyboard (two white keys with a shorter black key between them) for MIDI, a waveform for audio, and both for mixed-content tracks. The tooltip and accessibility label name the type. Groups and returns are not labelled as audio or MIDI tracks. The marker uses 16 px plus a 3 px gap within the name area, without shifting the mute, solo or other mixer buttons. It stays beside the name on compact headers.

The automation parameter popup uses an opaque theme panel surface so lane hints cannot show through its search or menu rows. Selected parameter labels use contrasting text against the selection fill, including their duplicate entries in the Automated section.

A note-playing Arrangement header has a neutral Auto / On / Off chip after record arm.
It is 24 px wide on a compact row and 32 px on an expanded row. The popup explains
what input monitoring means, offers Auto, Always on and Off, and shows a contextual
footer for the current or hovered choice. MIDI monitoring is independent of record
arm and headphone cue. Only record arm uses red; the MIDI input menu has the same
choices. Header layout reserves this chip's width before names and level controls.
