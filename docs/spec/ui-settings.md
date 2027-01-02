---
description: The Settings window's pages and their headed sections, which setting is on which page, how a page scrolls, the search field, and the one table the window is drawn from
read_when: Settings window, settings page, where a setting goes, adding a setting, settings scroll, settings search, settings table, settings_rows, page order, General page, Appearance page
type: spec
status: current
last_verified: 2027-01-01
covers:
  - crates/ui/src/settings/settings_view.rs
  - crates/ui/src/settings/settings_rows.rs
  - crates/ui/src/settings/track_sizes.rs
  - crates/ui/src/settings.rs
  - crates/ui/tests/settings_window.rs
---

# The Settings window

Options › Settings (Ctrl+,) opens the Settings window over the main window. The window's status
bar stays visible under it, undimmed, so an error or a confirmation from the page is read while
it is open; moved into its own window, Settings has no status bar, and what it reports shows in
the main window's. How it
is drawn (sizes, colors, the controls) is in
[components](../design/components.md) › Settings; this spec says what is on each page, how the
pages scroll and how a setting finds its place.

The title's Open in window button moves Settings into a separate native, resizable
window that can be moved to another monitor. Dock returns it to the main-window
overlay, preserving page, search and edited settings. Closing either form closes
Settings. The detached window never dims or blocks the main view. Its background
is solid: it must not sample the unrelated main-window backdrop.
The embedded panel can also be dragged by its title, within the main window.
In the overlay, dimming disappears during control adjustments and returns immediately
on release, without a delayed comparison interval. Background
clicks remain blocked. Only holding or dragging a value control starts that preview: a click that changes a
value or chooses a theme or variant keeps the dimming on every frame, and background and
navigation drags must not toggle the dimmer.
Text inputs and dropdowns use transparent fills and only a
theme-colored underline, stronger on hover and accented on focus. Navigation rows
have no opaque background: only selected/hovered rows add a translucent tint.
Long settings dropdowns scroll within a bounded popup at least as wide as their field, with a
separate scrollbar gutter that cannot cover choice centers, so all MIDI bend-range values remain
reachable in a short window.

### Choosing an audio driver and device

Each resolved host remembers its last applied device across application restarts,
including an explicit Default selection. The system-default host and the same host
chosen by name share this history. Choosing Driver restores an available remembered
device and applies the pair together, without opening an intermediate default.
For a new host or an unavailable remembered device, Driver only changes the devices
shown in the form. Device then shows “Choose a device…”; selecting a named device or explicitly
selecting Default applies the driver and device together with `audio.setOutput`.
Until then Now continues to describe the output still playing. Closing Settings
or selecting the active driver abandons the pending driver choice. Sample-rate
and buffer edits made while a driver is pending belong to that pending choice.
There are no preferred driver brands. A change that keeps the sample rate carries
existing plug-ins over; a different rate reconfigures the retained instances while
processing is stopped, without reloading their state or recreating their editors.

The active ASIO device's **Device settings → Control panel…** button sits directly
below Device, before Sample rate. It is absent for a pending selection or a device
other than the one currently running; it always addresses the retained active
ASIO instance. Exclusive mode is shown only for WASAPI. Audio status reports the
engine block and measured driver callback separately from total output latency;
internal driver buffers are configured through the native panel.

## Pages and groups

The list on the left shows the pages in this order. Each page has headed groups; every setting is
on exactly one page, under one heading. A group that holds rarely changed settings is called
**Advanced**, comes last on its page and is folded until its heading is clicked (a search shows
what is inside it).

| Page | Group | Settings |
|---|---|---|
| Projects and backups | Projects | Open projects in, Startup project, Projects folder, Templates folder, Settings folder (used at once; changing it asks, backs up and moves the files), Startup template (shown with Startup project › Template) |
| Projects and backups | Backups | Backup interval (the note names the newest backup of the active project), Delete old backups |
| Projects and backups | Frozen tracks | Space for frozen tracks (2, 5 or 10 GB, Custom, No limit; 5 GB by default), Custom space (shown with Custom, 1 to 1000 GB, 20 by default; [track freeze](track-freeze.md) › The cache) |
| Audio | Status | Audio status: the output and input in use, how long sound takes to come out, dropouts, the render threads and their late blocks, List devices again (a panel, not a setting) |
| Audio | Output | Audio device: Driver, Device, Sample rate, Buffer size (or Engine block), Exclusive mode, Input; Default track input (None, each channel and each pair of the input device; each audio device keeps its own with its Input, so choosing another Device brings both back; only a note while Input is Off) |
| Audio | Cue | Headphone output: Cue output, Cue volume |
| Audio | Advanced | Render threads (Off, Automatic, 2, 4, 8; [render threads](render-threads.md)) |
| MIDI | MIDI inputs | Each MIDI input port, on or off |
| MIDI | Expression | MPE mode per input (Off, Automatic, Manual); manual lower/upper member counts and member/manager bend ranges. Independent expression works in FM Synth, Sampler, direct SDK voice groups and Faust instruments; other chains use ordinary-note compatibility. |
| MIDI | Arming | Arm selected track |
| MIDI | Drum pads | Pad controller follows bank, Follow MIDI notes ([drum kit](drum-kit.md) › Opt-in pad controller sync and MIDI follow) |
| Plug-ins | Actions | Scan, Rescan all (Stop scan while one runs, with its progress as the note), Manage plug-ins (commands, set off above the folders) |
| Plug-ins | Folders | Folders (each on or off, with its format; add with a format, or by the system's picker with nothing typed, remove) |
| Plug-ins | Editors | Plug-in editors open in (Window, Device view; where the embed is not possible — macOS, or no display — a note says so, and on macOS the editors still open in a window of their own) |
| Plug-ins | Editors | Open editor when added (off by default: on, a plug-in added to a track opens its editor once it has loaded; one added by a preset file always does) |
| Plug-ins | Editors | Shortcuts in plug-in windows (on by default: Suhina's shortcuts pressed in a plug-in's own window run in Suhina; the button on the window's title bar switches it too, [plug-in hosting](plugin-hosting.md) › Editors) |
| Devices | NAM | Amp models folder, Cabinet sounds folder ([nam spec](nam-amp-and-cab.md) › Folders) |
| Devices | Instruments | Tone without instrument |
| Devices | Device panels | Device chain layout, Devices beside piano roll, Long parameter lists, Detail area width |
| Importing | Dropping files | Tracks for dropped files, Warp mode for samples |
| Arrangement | Clip editing | Let audio clips overlap, Let MIDI clips overlap, Double-click makes a clip, Clip menu name field, Clip drag handle, Paste replaces clip |
| Arrangement | Take lanes | Take crossfade (10 ms, 20 ms, 40 ms, Custom; 10 ms by default), Custom take crossfade (shown with Custom, 1 to 500 ms; [recording](recording.md#take-lanes)) |
| Arrangement | Time and play | Select time with, Start marker follows selection, Play from, Playhead after Stop |
| Arrangement | View | Grid inside clips, Waveform size, Waveform and note color (Theme, Auto, Light, Dark, Custom), Custom waveform color (shown with Custom), Audio clip color strength |
| Arrangement | Tracks | New track color, New clip color, Track header color strength (10% by default), Track header side (Theme, Left, Right), Alt+wheel resizes |
| Arrangement | FX tracks and buses | FX tracks, FX tracks at end, Bus tracks, FX in new projects (None, 2, 4 or 6, #898) |
| Arrangement | Track header buttons | Show sends (Panel opens a list below the header, Inline keeps the level fields in the header), Show Solo button, Show Cue button (Off by default), Show Arm button, Show Monitor button: which buttons the Arrangement's track headers have ([components](../design/components.md#track-header-levels)); the mixer strips keep theirs |
| Arrangement | Groups | Empty group processing (Ask, the default, or Remove; desktop consent for removing a dissolving group's processing, never inherited by CLI/MCP) |
| Arrangement | Tools | Toolbar (On or Off, Off by default, #991), Default grid |
| Arrangement | Automation | Click anywhere adds (On or Off, Off by default: a click adds a point only on or near the line, a double-click anywhere), Group plug-in lanes (On or Off, On by default: a lane mounted from a plug-in goes into that plug-in's group, #1322), Top lane shows, Automation color (Track color, the default, or Fixed, #1518), Automation line color and Automation point color (shown with Fixed: the theme's `automation-line[kind="fixed"]` and `automation-point[kind="fixed"]` colors until one is picked, **Theme** beside the picker gives the theme's back) |
| Arrangement | Gain envelope | Show gain envelope (On by default), Gain envelope ceiling (+3, +6, +12, +24 dB; +6 by default), Gain envelope grid (0.5, 1, 2, 3, 6 dB; 1 dB by default), Envelope points move (On the grid by default, or Freely; [clip panel](clip-panel.md#gain-envelope)) |
| Arrangement | Track sizes | Default track size, Default FX track size, Tiny height, Compact height, Small height, Medium height, Large height |
| Arrangement | Advanced | Edge drag stretches audio, Rename all selected clips, Exact track heights, Copy names |
| Launcher and mixer | Launching | Select launched clip |
| Launcher and mixer | Mixer | Mixer control style |
| Clip editor | Audio editor | Audio editor waveform colour (Track colour, the default; Theme), Drag markers by line (off by default) |
| Clip editor | Piano roll | Full-height piano roll covers, Piano roll toolbar size, Allow stacked notes, Piano key style, Piano key names, Note names, Default scale |
| Clip editor | MPE | Pitch bends drawn as (Bent notes, the default; Lines), Bent note thickness (Thin; Medium, the default; Full row) |
| Clip editor | Advanced | Covered notes |
| Browser | Browser | Browser side, Recent item kinds layout, Dropping on a folder |
| Browser | Previews | Preview selected file, Preview volume |
| Browser | Sample map | Sample map layout, Preview on map hover, Map sample length limit, Map labels |
| Browser | Tags | Color tag limit |
| Keys | Mouse and key behavior | The clip editor's workflow settings (click, right click, double-click, duplicate key); kept in `keymap.json` |
| Keys | Arrow key steps | Whole numbers and Whole numbers with Shift (1, 2, 3, 5 or 10, defaults 5 and 1) for track pan and Utility’s Balance, Width and Bass Mono frequency. Decimals and Decimals with Shift (0.1, 0.2, 0.5, 1 or 5, defaults 1 and 0.1) for controls that step in tenths, including Utility’s Mid/Side percentage. These four settings live in `settings.txt` and apply immediately. |
| Keys | Shortcuts | The preset, every action's keys, Reset all |
| Appearance | Window | Window zoom, Animations, Hide pointer while dragging (On by default; a theme's `drag-pointer` wins for its controls), Menu bar in window, View switch (Text or Icons, Text by default) |
| Appearance | Waveforms | Waveform scale |
| Appearance | Selection | Selection color (From theme, the default; Clip's own color; Custom, #1218), Custom selection color (shown with Custom; a color and its opacity) |
| Appearance | Background | Background image, Surface opacity, Background blur |
| Appearance | Application bar | Application name position, Show project name, Show project timing, Project information position |
| Appearance | Advanced | Graphics renderer, Panel liquid, Track liquid, Clip liquid (experimental) |
| Themes | Theme | The themes, their variants, the theme in use and its settings; Edit current variant |
| Themes | Folder | Themes folder (changing it asks, backs up and moves the themes) |
| Agents and updates | Agents | AI agents edit projects (off by default; [ADR 0028](../decisions/0028-mcp-in-the-running-app.md)) |
| Agents and updates | Agents | Share audio over MCP (off by default). An approved connection may request bounded audio excerpts. Turning sharing off cancels pending responses. |
| Agents and updates | MCP write permissions | Project folder for agents (on by default, with the active folder shown), More agent write folders (Add folder… and Remove); all grants include subfolders |
| Agents and updates | Updates | Check for updates, Update source (Test builds only in developer mode) ([spec](updates.md)) |
| Agents and updates | Advanced | Developer mode |

The Settings window opens on the page used last in the session. Descriptions are shown whole: they
wrap under the setting's name. A yes/no setting is a switch; a choice of up to five is a row of
option buttons, each as wide as its text needs; more than five, or buttons that would run past
the row's right edge (long names, a narrow window), is a drop-down.

Where a setting is shown never changes how it is saved: each keeps the key it has in
`settings.txt` (or `keymap.json` for keys and the mouse switches), so a settings file written
before a setting moved loads with the same values.

Export permissions apply to attached MCP writes only. The person adds a folder through the
system folder picker or removes its grant; the project-folder grant can also be switched off.
The settings persist across restarts. Missing folders grant no access, and each subsequent
operation uses the current grants. File › Export still writes to the destination the person
chooses. Agents cannot change these settings. Standalone MCP keeps its `--write-root` option.

### Keeping playback through an output change

Changing the output or engine block restores the current playhead and keeps the play start
marker separate. If stretched audio is still being prepared on the new output, the pending
start accepts the restored playhead and launched clips before playback begins. Cancelling
that pending start clears the resume target; the next ordinary Play uses the marker.


## Theme gallery and variant editor

**The theme in use** is featured once at full width, its thumbnail at most 170 px high: the
theme's name at the page-title size (13 px) and under it the variant's name in the caption style
(*Default*, or the name `theme.json` gives the default variant). Under it is a row of swatches,
one per variant with the default first, and an outlined **+** box that adds a variant (below). The
**+** is greyed, with a tooltip saying why, when the theme declares no quick controls, since a
variant of it could hold nothing. Above the card are **Edit current variant** and **More**. More
holds *New theme…*, *Import theme…* (a theme package or zip, chosen in the system's dialog),
*Export theme…*, *Open the themes folder*, *Back up themes* and, last and in the warning color,
*Delete variant…* (greyed for a variant that cannot be deleted). Theme files are read again
within a second of changing, so there is no Reload.

**All themes** lists every theme, the one in use too, in a two-column grid, with a search field:
it shows the themes whose name, id or a variant's name contains the text, ignoring case, and
*No themes match* when none does; the theme in use always shows. Each card shows its thumbnail
(`thumbnail.svg`, 16:9, drawn with the values of the theme and the variant shown), or a blank card
filled with its swatch color when it has none
([theme skins](theme-skins.md#theme-folders-themejson-themecss-thumbnail-and-variants)), its name,
and *Built-in* or *Custom* under it. A theme left in an earlier file format says *Not converted*,
with the reason when hovered, and a theme whose sheet has notices shows a warning badge that lists
them when hovered (line, column and message; the rest of the sheet still applies). A theme with
variants has a row of swatches under its card. Drawing them never installs a theme. Clicking a card
uses and saves that theme and returns the gallery to the top; clicking a swatch uses that variant.
The theme in use is highlighted, on its large card and in its place in the list: a 2 px accent
border and a tint of the accent over the card, and on its variant's swatch a 2 px accent ring. On
macOS the window's title bar and the system's menus follow the theme: light for a theme with dark
text, dark otherwise (worked out from the text color; a variant has no appearance field). The bar
at the top of the screen itself is drawn by the system and follows the desktop. Holding the
primary button on the active card keeps the background clear, including stationary frames;
release restores the blur and dimming immediately.

Each swatch is a `theme-swatch` element in the variant's swatch color, styled by the theme in use:
a rounded rectangle the color fills to its edge, larger on the active theme's card than in the
grid. All of a theme's swatches stay on one line, narrowing together when they do not fit. A card
without variants keeps the row's room, so all the grid's cards are one height.

**Right-click menus** offer what can be done to the thing clicked. A swatch: *Use*, *Edit…*,
*Duplicate*, *Delete…* (for a variant a built-in theme ships that the user edited in an earlier
version, *Revert to built-in…* in its place); a variant is renamed in the variant editor. A card:
*Use* (not on the large card, which is the theme in use), *New theme from this…*,
*Theme info…*, *Export theme…*, *Show in folder*, *Add default artwork* and *Delete theme…*. An
item that does not apply is shown greyed with the reason when hovered: a built-in theme and the
variants it ships cannot be changed (make a new theme or variant from them), and the default
variant is the theme's own values, renamed in *Theme info…* and never deleted.

**Variants.** The **+** box is drawn as the theme's buttons are (their fill, edge and text, lighter
under the pointer, faded when greyed). It opens the editor on a new variant with the values of the
variant in use, named *New variant* (numbered when one is there): nothing is written until
**Save**, which saves it under a free id and uses it, and **Cancel** goes back to the themes and
leaves nothing behind. *Duplicate* saves a copy of the swatch clicked, *<name> copy*, at once. A
variant added to a built-in theme is the user's and can be edited, renamed and deleted.

**Edit current variant** opens a child view of Themes: *Back to themes*, the theme's and the
variant's names, and *Edited* while there are unsaved changes. It shows the variant's **Name** and
the theme's quick controls: the settings it declares with `@property` and a label, under *Theme
settings* (a theme that declares none says so). The palette colors, liquid strengths and surface
gradients are not listed there (#1019); a theme sets them in its `theme.css`. Changes preview at
once across the whole app, and nothing is written until **Save**. **Save as new variant** writes
the edits as a new variant (named from the Name field, with *copy* added when it is unchanged) and
uses it; **Discard changes** asks first, then puts back the saved values. Save is greyed,
with the reason when hovered, for the default variant and for a variant a built-in theme ships:
only Save as new variant then. A new variant from the + box offers only **Save** and **Cancel**.

Leaving the editor with unsaved changes — *Back to themes*, another Settings page, closing
Settings by its button, Escape, the window's close box or any command that closes it — first shows
*Save changes to <variant>?* (*Save the new variant <name>?* for one the + box started) with
**Save** (or **Save as new variant** where Save is not allowed), **Don't save** and **Cancel**
(Escape, or a click beside the box). A command that closed Settings to
show something else does not run when the answer is Save or Don't save; run it again. A variant
whose file goes away while it is being edited drops its edits with a note in the status bar, and
quitting Suhina drops them: nothing was written.

**Questions and forms** of the Themes page (*Save changes…?*, *Discard…?*, *Delete…?*, New
theme, Theme info) are boxes over Settings, which is dimmed behind them, so nothing on the page
moves when one opens; Escape or a click beside the box cancels it.

**New theme…** (More, or *New theme from this…* on a card, which preselects that theme) is a form: **Start from** (*Suhina's defaults*, or any theme, built-in or the user's),
**Name**, **Author**, **Description** and **Include the default artwork** (off: the built-in
control images copied into the theme's `assets/` with a rule for each in its `theme.css`, so they
can be edited). **Create theme** makes the folder and uses the new theme; a theme started from
another carries its look and the variant in use's values, not its other variants.

**Theme info…** (the user's own themes) is a form: **Name**, **Author**,
**Description** and **Default variant's name**. **Save** writes `theme.json`; the folder keeps its
name, since it is the theme's id.

**Delete** asks first, naming what goes: *Delete <variant>? Its file will be moved to the
Trash* (or *Delete the theme <name>? Its folder will be moved to the Trash*), with **Delete** in
the warning color and **Cancel**. The file or folder goes to the system's Trash or Recycle Bin.
The theme leaves the list, and a theme or variant in use gives way to the theme's default variant
or Suhina Studio, only once the move succeeded; a move that fails says why in the status bar and
leaves the file. *Revert to built-in…* asks the same way and moves the user's copy of the variant
to the Trash, so the variant the theme ships is used again.

*Add default artwork* copies the default artwork the theme lacks
([theme skins](theme-skins.md#the-user-agent-sheet)); on a built-in theme it is greyed. A theme
sets no track or clip colors: new tracks get Suhina's own MIDI and audio colors, a new clip
takes its track's color (Suhina's own MIDI and audio colors only with *New clip color › By
clip type*), and the color picker offers Suhina's eight, in every theme.

An open color picker holds the undimmed preview for the entire primary-button press,
including frames with no pointer motion or color change. Release restores dimming on
the same frame. This also applies to the custom waveform color picker.

Theme files write opaque colors as `#RRGGBB`, translucent colors as `#RRGGBBAA` (alpha last).
Premultiplied interpolation preserves transparency, including the liquid body gradient.
Holding a quick control's color picker or slider previews the background without dimming.

Under the gallery, *Themes folder* (`themes_folder`) is where themes are kept and read from. It is
shown, not typed into: **Browse** chooses a folder and **Reset** goes back to `themes` in Suhina's
data. Either asks *Move the folder?* first; **Move** makes a backup of the current folder beside it
(`<name>-backup-<date and time>`), moves its themes into the new one (keeping what that has) and
reads the themes from there at once; a folder that is itself a link stays as it is, with its
themes; themes that cannot be copied stay in use where they are, and
the setting goes back; **Cancel** changes nothing. `SUHINA_THEMES` wins over it.

Projects and backups › Projects › *Settings folder* (`data_folder`) chooses Suhina's data folder: its
settings, keys, recent projects, themes, extensions, the browser's library with the sample map's
analysis, the backups of projects never saved, crash files and frozen tracks' files. It is not
written in the settings file, which lives in that folder: `data-location.txt` in the default
folder names it. It changes as *Themes folder*
does, through Browse or Reset and the same question; **Move** backs the files up beside the
current folder, moves them into the new one (keeping what it has) and uses it at once: settings,
keys and recent projects the new folder has already replace the ones in use, as they would at the
next start, and an audio output that is open stays open. The files
are copied first and taken out of the old folder only once `data-location.txt` names the new one:
when a copy fails or that file cannot be written, the old folder stays whole and in use, and what
the move made in the new one is taken out again. A file that cannot be taken out of the old folder
afterwards stays there, and the status bar says so. A folder in the place of one of the files
stops the move, and so do two lists of backups too large to be joined in one that can be read.
Frozen tracks' files, which are rendered again when they are missing, move without
a backup. Links stay where they are, neither backed up nor moved, and the question says so; saving
the settings or keys through one writes the file it names, and is an error when that file is not
there. Settings that cannot be saved do not move the folder. A
*Themes folder* that names the themes in the old folder goes back to the default, since they moved.
`--data-dir` and `SUHINA_DATA` win over it.

## Scrolling

Liquid panel refraction samples the current frame's captured backdrop through a bounded
edge lens. Texture coordinates bend smoothly near the perimeter and stay unchanged in
the centre; sampling is clamped to the captured screen. Text, inputs and musical marks
are painted after the lens. No prior frame or another window's pixels are sampled.
Reduced effects, unsupported renderers and zero strength retain the solid fallback.

Text inputs and closed selection fields throughout the native UI use the shared
transparent, underline-only treatment. Popup lists keep opaque theme surfaces and
selection highlights. Keyboard focus accents the underline; hit targets, text editing,
selection, commit/cancel behaviour and accessibility labels remain unchanged.

Each page scrolls when it is taller than the room under the title, at any window size: with the
mouse wheel over the page, by dragging its scroll bar on the right, and by moving the keyboard
focus (Tab) to a control out of view, which scrolls it into view. Opening another page shows it
from its top. A list that fills the space left on its page (the theme colors, the shortcuts, the
plug-ins found) is at least 160 px tall, so in a short window the page scrolls down to it, and
the list scrolls on its own.

## Search

A field above the list of pages, "Search settings", filters the settings by what is typed. A
setting matches when every word typed is in its name, its note, its section or its page (case
does not matter). While the field has text, the page shows only the matching settings, from
every page, under headings that name the page and section ("Browser › Previews"), and no page
in the list is lit; "No setting matches" when none does. Clicking a page empties the field and
shows that page; Escape in the field empties it (a second Escape closes Settings). Advanced groups are searched while folded.

## The table

The window is drawn from one table, `ROWS` in `crates/ui/src/settings/settings_rows.rs`: an entry per
setting with its page, its section, its name, its note, the keys it is saved under, and how its
control is drawn. A page shows its entries in the table's order, starting a section where the
section changes. Most entries are one row (a name, a note and a segmented control or a field); a
few are a block that draws several rows or a list (the audio output, the themes, the shortcuts).
Adding a setting to the window is adding its entry under its section; moving one is changing its
page and section. Tests check that every saved setting is on exactly one page.

## Adding a setting

The pages stay tidy only if each new setting follows these rules; a test in `settings_rows.rs`
checks the ones a machine can check and names this section when one fails.

1. **Pick the page by task**, from the table above: the page where someone doing that task would
   look. Do not add to a page because the code that reads the setting is near it. A new kind of task
   gets a new page, added to `Page::ALL` and to this table.
2. **Keep groups small:** at most seven entries in a group outside Advanced. Start a new group
   (with a heading that names the sub-task) rather than extending a full one. Rare or expert
   settings go under the page's **Advanced** group, last on the page.
3. **Settings only.** A readout of what is happening (latency, what is playing) is a status panel
   first on its page (`.status()`); buttons that do something once (Scan) are a row of actions
   first on its page (`.actions()`). Neither sits among the settings.
4. **Two columns, words a newcomer reads at once.** Names sit in the first column and every
   control starts at the second (`CONTROL_COLUMN` in `settings_view.rs`), so both run straight down
   the page; a row is its name and its control, with a second line only for what the setting
   reports now (the last backup). The wording follows (the Microsoft and Toptal guidance in Sources: plain words that
   say what a setting does, short, no jargon):
   - The **name** says exactly what the setting does, in one to four words, so that with its value it
     reads as one line (*Playhead after Stop: Marker*, *Arm selected track: on*, *Warp mode for
     samples: Rhythmic*). A noun for a choice, what it makes happen for a switch; not a sentence cut
     off before its buttons (*Grab a clip by*), not only the topic (*Moving clips*).
   - The **description** is one whole sentence that says what changes when the setting is on or
     chosen. How it is shown is chosen in **Help**, the button beside Close at the top of the window: as
     the name's tooltip (the default), as a ? after the name to point at, or under the name. The
     choice is kept as `setting_descriptions` (`tooltip`, `icon`, `shown`). It holds one thought: no semicolon, no second clause about the off state
     (the switch shows that), no shortcut keys (the Keys page lists them), and it does not end with
     a full stop.
   - **Plain words:** the effect, not the mechanism. Not *underruns* but dropouts, not *IR* but
     speaker cabinet recordings, not *MCP* but AI agent; a technical word may follow in the
     setting's options or help when someone needs it. No file paths into the docs, no ADR or issue
     numbers, no code names.
5. **One control per kind of choice:** a switch (`cx.on_off`) for yes/no, option buttons
   (`cx.choose`) for up to five choices that exclude each other, a drop-down beyond that or when
   the buttons would run past the row (`cx.choose` switches by itself). No text is cut off.
6. **The stored key never changes** when a setting moves: it keeps its key in `settings.txt`
   (`keymap.json` for keys and the mouse switches). A new setting gets a new key, listed in the
   entry's keys.
7. **Application settings apart from project settings.** What belongs to one project (its tempo,
   loop, a project's own defaults) lives with the project, not in Settings.
8. Update the table above and `docs/guide-data/settings-help.json`, and run
   `python scripts/settings_guide.py` for the website guide.

Named row sizes and their ordering, live application and persistence are specified in
[Arrangement editing](arrangement-editing.md#named-row-sizes). Pixel values are hidden until
Arrangement › Advanced › Exact track heights is on; the same bounded controls remain editable in both modes.

Track sizes is an interdependent search group: a match on any of its settings shows the whole
group and Exact track heights, so searching for the default also shows the per-size tuning. Default changes
and tuning apply on the next frame, including while Settings is open. A changed default applies to
the next project opened, not to the rows of the open one; preset tuning preserves manual heights
that do not match a named size.

## Experimental surface materials

Appearance › Advanced has three experimental independent percentage sliders: Panel liquid,
Track liquid and Clip liquid. All default to 0 (solid/flat), update the material on the next
frame and persist as `liquid_panel_strength`, `liquid_track_strength` and
`liquid_clip_strength`. Input is clamped to 100; invalid values preserve the default and
produce the usual settings warning. Older files leave all three off.

Panel liquid controls how much of the Settings backdrop shows through the theme tint.
Track liquid controls a curved directional rim on MIDI/audio track headers in both
views; Clip liquid controls the same coating on clip bodies. A source-colored body
gradient supplies the broad reflection under the rim. Both effects decrease on smaller
surfaces. Labels, controls, notes and
waveforms are drawn afterward. The latter two are surface reflections, not per-clip blur.
The renderer is described in [Glass rendering experiment](../design/glass-rendering.md).

Controls remain editable and save their values even in a host without the GPU provider.
Global controls show when preview is unavailable, on hover. Selecting GPU in Graphics renderer requires restarting the app if it is
currently running on OpenGL. Disabled animations or
the built-in high-contrast theme keep the material off without erasing saved strengths.
The feature remains experimental: full playback performance qualification is not complete.

A theme can offer a separate Browser text group (primary, secondary, hint and value) as quick
controls of its own, to change browser text without recoloring the rest of the interface. Text on colored
tracks, returns and clips uses `text.onColorLight` or `text.onColorDark`, whichever has
greater contrast with the surface, rather than reusing the window background as text.
Older theme files inherit these new roles from their previous text/background tokens.

### Surface gradients and content refraction

A theme's `theme.css` sets independent Panel, Track and Clip gradient overlays
(`window { panel-gradient; track-gradient; clip-gradient; }`): a clockwise direction (0 degrees
left to right, 90 down) and 2–8 stops, each with position 0–100 and color. They copy and export
with the theme, without changing project colors.
Gradients work without GPU liquid; high contrast and reduced effects suppress materials.
An optional `gradients` object stores `panels`, `tracks`, `clips`; each enabled surface
has an `angle` integer 0–360 and `stops` array of `position` integer and RGBA `color`.
Missing surfaces remain unmodified. Invalid surfaces warn and fall back independently.

Track and clip refraction samples a shared current-frame substrate of visible colored
surface bodies and their gradients, with a bounded edge lens. Foreground notes, labels,
waveforms and controls are excluded from this capture and painted sharply afterward.
Only one content capture is made per frame, independently of the panel backdrop; no
per-clip capture, previous-frame image or recursive sampling is allowed. Missing GPU
sources keep the optical gradient/rim fallback.

### Menu bar

Appearance › Window › Menu bar in window shows File, Edit, View, Projects, Options and Help under the
title bar. It is off by default on macOS, whose menu bar at the top of the screen has the same
menus and items, and on by default on Windows and Linux, where it is the only one. Keys work
whether it shows or not.

### Application bar and private background

Appearance › Application bar keeps Suhina visible, with Left or Centre placement.
Project name (including its unsaved marker) and project timing (tempo and time signature)
are optional and share a separate Left/Centre position. Long names are clipped inside
non-overlapping cells. On Windows this bar replaces native decorations; dragging, double-click
maximise, minimise, close and all eight edge/corner resize directions remain available.
Other platforms keep the system's title bar and show no application bar, so these settings change nothing there.

Appearance › Background accepts a user-owned PNG, limited to 32 MiB and 8192 pixels per
axis. Loading and image blur run away from the UI thread; the displayed image is reduced
to at most 1600 pixels per axis. The decoded image is cached separately from filtering. After a failed load, selecting the repaired file again with Browse retries it; ordinary frames do not retry failures.
Only one image job runs at a time; obsolete results are discarded before publication.
Background blur is measured in logical display pixels, converted to source pixels using
the cover scale, so resizing and different image sizes retain the requested visual strength.
Zero blur bypasses filtering. Background blur ranges from 0 to 40 pixels and Surface
opacity from 0 to 100 percent. Clearing the path removes the image. High Contrast does
not show it. While the image is displayed, neutral UI surfaces blend over it, including
on hosts that support desktop transparency. Surface opacity reveals the chosen image,
not other windows. Clearing the image restores the theme's desktop transparency on a
supported GPU host; OpenGL and unsupported compositors keep ordinary opaque rendering.
The image feature does not capture the desktop or discover its wallpaper.

Color and gradient editors retain unmultiplied RGB at zero opacity, including after
saving and loading a theme. Returning opacity to 100 percent restores the original hue.

Suhina Glass is a bundled, editable blue glass preset. Its JSON includes all color tokens,
subtle surface gradients and liquid overrides. Its *Glassiness* (0 to 60) sets how far the desktop
shows through the menu bar, toolbar and status bar, and macOS's title bar strip with them, on a
host that supports it; the main window's views let through half as much. Menus and dialogs float
over the window as glass of the bars' strength. 0 makes all of them opaque. A background image remains a local user
choice, so sharing the theme does not share an image or a machine-specific file path.

The background source, image processing and placement are separate internal modules.
They do not introduce an extension protocol; future animated sources must follow ADR 0015.
Settings uses its unattenuated theme surface as the liquid base, independently of the
main background surface opacity, to avoid multiplying two transparency controls.

Holding the Background blur slider keeps the Settings live preview active even while the pointer is stationary; the modal dimmer returns only on release, so individual value changes do not flash the surrounding view.

Global liquid strength sliders are disabled while the active theme supplies liquid overrides. Their notes say the theme sets them in its `theme.css`, and that removing those rules there gives the sliders back. Stored global values remain unchanged and become editable again when inheritance is restored.

Color-picker popups use an opaque readable surface even when Settings uses liquid transparency.

## Sources

Suhina's own layout, shaped by public design guidance on settings screens (Apple's and Microsoft's
settings guidelines, and articles on settings UX; the wording rule in *Adding a setting* follows [Microsoft's guidelines for app settings](https://learn.microsoft.com/windows/apps/design/app-settings/guidelines-for-app-settings) and [Toptal's settings UX article](https://www.toptal.com/designers/ux/settings-ux)) and by how three other programs arrange theirs,
all summarised in [#868](https://github.com/suhina-daw/suhina-daw/issues/868) in our own words: group by what the
user is doing, small groups, the most used first, no status or commands among settings, a change
applies at once. The grouping follows what the user is doing when they look for a setting (setting
up audio, editing clips, browsing samples), not which part of the code reads it.
