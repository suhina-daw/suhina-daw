---
description: The plug-in manager and the plug-in folders: every plug-in and every file that gave none in one table, plug-ins switched on and off, failed files scanned again, folders per format and switched off, Audio Units from the system registry, and the scan results that are settled
read_when: plug-in manager, which plug-in opens a preset, plugin.setPresetPlugin, owned plug-ins, mark as owned, plugin.setOwned, manage plug-ins, switch a plug-in off, disable plug-in, blocklist, plug-in folders, VST2 folder, folder format, scan again, failed plug-ins, incompatible architecture, Intel plug-in on Apple silicon, plugin.setEnabled, plugin.setFolderEnabled, plugin.scanFile, Audio Unit, AU, AUv3
type: spec
status: current
last_verified: 2026-12-30
covers:
  - crates/ui/src/settings/plugin_manager.rs
  - crates/ui/src/settings/plugin_manager_tests.rs
  - crates/ui/src/settings/settings_view.rs
  - crates/plugins/src/arch.rs
  - crates/plugins/src/library.rs
  - crates/plugins/src/scan.rs
  - crates/session/src/plugins.rs
---

# The plug-in manager

Settings › Plug-ins holds the folders scans look in and the scan itself; everything the scans
found is in the **plug-in manager**, opened with **Manage plug-ins** on that page. The manager
takes the Settings dialog's place, larger than it where the window has room, until **Close**
(or Escape) shows Settings again. What it changes goes through the `plugin.*` commands, so an
agent and `suhina-cli plugins` do the same. Every color, font and surface in it comes from the
current theme: switching the theme changes the manager with the rest of the app.

Settings reads the scan counts and folders when their sections appear, including in search
results and in a separate Settings window. Only the manager requests the full list and its
preset choices. After a scan, the next view of each section shows the current folders, counts
or rows. Switching a plug-in off or on refreshes both the count and the manager's choices.

## Layout

- **Top bar:** the title and how many plug-ins were found on the left; **Scan for new** (drawn
  as the page's main button, in the theme's accent), **Rescan all** and **Close** on the right.
  While a scan runs, **Stop scan** stands in place of the two scan buttons (see
  [Stopping a scan](#stopping-a-scan)).
- **Library sidebar** on the left: **All** (every row), **Plug-ins** (the plug-ins, no files),
  **Enabled**, **Disabled**, **Owned** (the
  plug-ins marked as owned, below) and **Needs attention** (the files that failed and those built for another processor), each with how
  many rows it holds; under **Needs attention**, **Failed** and **Other processor** apart. Below,
  the filters: **Type** (all types, effects, instruments), **Format** (CLAP, VST3, VST2 and ARA
  checkboxes, and AU on macOS; none ticked shows every format, a file's format comes from its
  extension and a library file counts as VST2) and **Vendor** (a drop-down of every vendor
  found). A type or a vendor leaves the files out, since they have neither. At the bottom
  **Scan locations**, which
  shows the folders scans look in in the table's place (below), and **Reset filters**, which
  shows every row again (the search too); both keep their place, and the lines above them scroll
  where the window is too short for all. The
  counts beside the shelves follow the type, format and vendor filters and the search, so a
  shelf never says more rows than it shows.
- **In the middle:** the search field; under it, when files failed or are built for another
  processor, a notice that says how many ("6 files failed to scan · 6 use an incompatible
  architecture") with **Review issues**, which shows **Needs attention** and lets go of the type,
  format, vendor and search filters, which files have nothing for; then the table. Escape closes
  the manager, except while it closes an open menu or drop-down.
- **Scan locations**, in the middle in the table's place: the folder list of Settings ›
  Plug-ins (below, *Folders*), the same list with the same controls: each folder on or off, an
  added one removed, a folder added with its format, **Add** with nothing typed showing the
  system's folder picker. **Back to the plug-ins**, Escape, or any shelf or type in the sidebar
  shows the table again.
- **Selected plug-in** panel on the right: the row clicked last while it is picked (else the one
  picked last; nothing with no row picked), with its name and vendor (a file's folder), its
  format and type as tags, **Enabled** and **Owned** switches, its version, its architecture (a
  plug-in that loaded is built for the processor Suhina runs on; a file built for another names
  its processors in its reason) and status,
  the file's location (the bundle that installs an Audio Unit, when the registry names one) with
  **Show in folder** (an Audio Unit whose entry names no bundle leaves that out), and **Rescan
  plug-in** (**Scan again** for a file),
  which reads that file again now (`plugin.scanFile`). A plug-in switched off is hidden from the
  browser, which the panel says. With several rows picked, the panel says how many ("14
  selected", so many plug-ins and so many files), has one **Enabled** switch for every picked
  plug-in (on while every one is on, and a click switches them all off; otherwise off, and a
  click switches on the ones that are off, as `plugin.setEnabled` each), **Scan N files again**
  for the picked files, and the list of what is picked with each one's state.
- **Status bar:** how many plug-ins, how many rows the filters show when not all, and how many
  are picked. During a scan this area shows, in one line, the stage and count, how many files
  are left and how many failed, how many the catalog already knew unchanged, the time taken,
  and after **Now:** every file open in a worker, by name, with the seconds it has been open
  (`Scanning 7 / 12 files · 5 left · 1 failed · 1085 unchanged · 00:42 · Now: Delay (12 s)`).
  Once the file count is known, the bar and percentage show completed files out of those
  needing a read. A file with several plug-ins counts once, and a retry counts only when it
  finishes. Discovery, Audio Unit lookup and saving show a moving bar without a percentage.
  The Settings page's **Scan** row shows the same line as its note.

A dialog too narrow for all three drops the selected plug-in's panel first, then the sidebar.

## The table

One row per plug-in found, then one per file that failed or is built for another processor, in
one table (a file that loads and holds no plug-ins is not in it):

| Column | What it shows |
|---|---|
| (checkbox) | A plug-in's switch: on (the default) or switched off; greyed out while a scan runs, since the scan's result replaces the list. Files have none. The heading's checkbox picks every row shown, or none. |
| **Name** | The reported name, with `(Stereo)` and `(Mono)` to distinguish a matching pair of builds ([plug-in hosting](plugin-hosting.md) › Scanning); for a file's row, the file's name. |
| **Vendor**, **Type**, **Version** | From the scan; the type is *Instrument* or *Effect*. |
| **Format** | VST3, CLAP, VST2 (where the host's `vst2` feature is on) or, on macOS, AU; for a file, from its extension. |
| **Status** | A mark and a word: *Ready*, *Disabled*, *Failed* or *Wrong architecture* (the two last with a warning mark, in the theme's recording and warning colors). |
| **File** | The plug-in's file; for a file that gave none, why. It takes the width the other columns leave. |
| (action) | **Scan again** for a file that failed or is built for another processor; the column is there only while such a row is shown. |

Each column heading sorts by it, again for the other direction (the name in natural order, the
others by their text, the name breaking ties). The edge between two headings, from **Name** to
**Status**, is dragged to make the column on its left wider or narrower, with the resize pointer
over it and no column narrower than its least width; a double-click on the edge fits the column
to its heading and the rows the table shows. The widths are kept in the UI settings
(`plugin_manager_columns` in `settings.txt`), so the manager opens with them again, after a
restart too. When the columns need more room than the dialog
gives (the file column gets at least room for a path), the table scrolls sideways, its headings
with its rows. **Columns**, beside the search, and a right-click on the headings show or hide
every column but the checkbox, the name and the action (**Show every column** brings them all
back); the hidden ones are kept in the UI settings too (`plugin_manager_hidden`), and a hidden
**File** leaves its room to the name. The action column
(**Scan again**) sits before **File**, beside the status, so it is in view without scrolling.
The rows scroll down and sideways in one area with its scroll bars at the table's edges, and the
headings follow the sideways scroll. Text a cell cuts ends with an ellipsis, and the pointer over the cell shows the whole
text (the whole path, the whole reason); a file row's name shows the file's whole path.

The search field keeps the rows whose name, vendor, file or reason hold every word typed, within
what the sidebar shows. A plug-in switched off is drawn greyed out, and the row picked last has
a mark in the theme's accent on its left.

Each file row's **Scan again** button has an id of its own, made from the file's whole path, and
a label that names the file and its folder ("Scan again d3dcompiler_47.dll in C:\Plugins\VST"),
so two files of the same name in different folders get a button each and a click reaches its own
row (#1461).

## Switching a plug-in off

`plugin.setEnabled { plugin, enabled }`, or `{ plugins: [...], enabled }` for several at once with one save (the checkbox; `suhina-cli plugins disable <plug-in>`,
`enable`). A plug-in switched off stays in the catalog and in `plugin.list` (`enabled: false`),
and is kept off across starts (`plugin-disabled.json` in the settings folder). Sessions get the
catalog without it: the browser does not offer it, `device.addPlugin` and `track.add` do not find
it, and a project that uses it opens with the device missing, so it never loads. Switched on
again, it is offered at once and a project opened after finds it.

Several at once: a click on a row picks it (**Ctrl** or **Cmd** adds a row, **Shift** takes the
run from the last one picked), and a plug-in's right-click menu has **Turn off** for the ones
switched on and **Turn on** for the ones switched off, each saying how many it acts on and
missing where there are none (with every picked plug-in off, only **Turn on**). When
the right-clicked row is one of the picked ones, the menu acts on every picked plug-in the table
shows (the menu says how many, "Turn off 3 plug-ins"), in the order they were picked; a picked
plug-in the search hides, or a rescan removed, is left alone. When the row is not picked, the
right-click picks it and the menu acts on that plug-in alone. They go through one
`plugin.setEnabled` with the list, saved once; a name not found changes none of them and shows its error. The menu
entries wait while a scan runs, as the checkbox does.

## Switching ARA clip editing off

The **ARA** format filter shows detected clip editors and those switched off for ARA.
Select one row and switch **ARA clip editing** off to keep it available as an ordinary
insert while removing it from the clip menu. The switch applies to this plug-in class only.
Existing clip assignments stay in the project and are bypassed during playback and export
until enabled again. The filter keeps that row visible so the switch can be turned back on.
`plugin.setAraEnabled { plugin, enabled }` saves exceptions in `plugin-ara-disabled.json`
across restarts and rescans. `plugin.list` reports effective `ara` and the override `ara_disabled`.

## Marking a plug-in as owned

`plugin.setOwned { plugin, owned }`, or `{ plugins: [...], owned }` for several saved at once
(`suhina-cli plugins own <plug-in>`, `disown`). A vendor's
installer often puts every plug-in of a bundle on the system, the ones the user bought and the
rest, or keeps those of a subscription that ended. The user marks their own: a mark only, which
changes nothing a session offers or loads, kept across starts (`plugin-owned.json` in the
settings folder) and listed by `plugin.list` (`owned`). A mark names the product, its vendor and
name, not one file of it: a plug-in installed both as CLAP and as VST3 is owned in both formats,
so **Turn off the rest** never switches off one of the user's own, and a mark outlives an update
that moves the file. A mark of a plug-in no longer installed is taken away by its name
(`disown <name>`).

In the manager a plug-in marked as owned has a ring in the theme's accent before its name, and
the **Owned** shelf lists them. A plug-in's right-click menu has **Mark as owned** for the picked
plug-ins not marked and **Unmark as owned** for those marked (each saying how many, missing
where there are none), and **Turn off the rest of** its vendor ("Turn off the rest of Alpha
(712)"), which switches off every plug-in of that vendor that is on and not marked; it is there
only once at least one of the vendor's plug-ins is marked, so a vendor nobody marked is never
switched off whole. **Owned first**, beside the search, lists the marked plug-ins above the rest, each
group in the sort chosen (by name in natural order, for one), and is kept in the UI settings
(`plugin_manager_owned_first`). The selected plug-in's panel has an **Owned** switch, and with several picked
one switch marks them all (or, when all are marked, takes every mark away).

## Which plug-in opens a preset

A preset file can be for more than one installed plug-in: the `.fxp` files of a synthesizer
installed both as VST2 and as VST3, or the presets of a plug-in with a later version beside it.
The selected plug-in's panel then has a drop-down for each such type, **.fxp and .fxb presets open
in**, listing those plug-ins with their formats. It decides which one a preset dropped on a track
adds. A saved choice takes priority. By default a VST3 comes before a VST2, except that a
program of parameter values prefers VST2. When both VST2 builds of the same product open
the same `.fxp` or `.fxb`, stereo comes before mono regardless of file order.
The drop-down appears only when two or more enabled plug-ins can open the same type.
If the chosen plug-in is disabled or missing, Suhina uses the default again.

`plugin.setPresetPlugin { type, plugin }` sets it (`suhina-cli plugins preset-plugin <type>
[<plug-in>]`), without `plugin` back to the default. `plugin.list` gives each plug-in's `presets`:
the `type` (`vst2:<id>` or an extension), its `files`, the `plugin` it opens in now and the
`choices`. Choices are kept across starts in `plugin-presets.json` in the settings folder. A device
already in a project never changes.

## Files that gave no plug-ins

What a scan gives for a file is one of four (ADR 0006 › 9):

- **Plug-ins**: listed, and in the browser.
- **Failed** (crashed, hung, could not load, no factory): the scanner's answer is looked for
  anywhere on a line, since a plug-in may print its own text without a line break before it
  (Universal Audio's VST2 plug-ins do); a missed answer looked like a hang. May be passing, so it is read once
  more in the same scan and later scans try it again (a hang at most once a day). Listed as
  *Failed* with the reason; **Scan again** (`plugin.scanFile { file }`, `suhina-cli plugins
  scan-file <file>`) reads it again now. A file row's right-click menu has **Scan again**, for
  every picked file row when the row is one of them ("Scan 3 files again"), and **Show in
  Explorer** (**Show in Finder** on macOS, **Show in folder** elsewhere), which opens the system's
  file manager at the file, picked in its folder on Windows and macOS (on Linux the folder
  opens); a plug-in's menu has it too.
- **Built for another processor**: the executable's header (Mach-O, PE or ELF) lists only other
  processors than the one Suhina runs on, such as an Intel-only plug-in on an Apple silicon Mac.
  It is never loaded and is settled: not read again until the file changes. Listed as *Wrong
  architecture* with the processors it is built for, apart from the failures
  (`plugin.list` › `incompatible`).
  A 32-bit Windows plug-in is not one of them when the 32-bit host is installed beside
  Suhina: it is scanned and loaded through that host, and one settled here before is read
  again; once that host is gone, a file read through it is read again and settled here
  ([plug-in hosting › 32-bit plug-ins on Windows](plugin-hosting.md#32-bit-plug-ins-on-windows)).
- **No plug-ins**: the file loads and holds no audio plug-ins (a vendor's shell bundle with no
  classes). Settled and not in the table; `plugin.list` with `ignored: true` lists it.

## Stopping a scan

**Stop scan** (the manager's top bar, and the Settings page's **Scan** row, in place of the scan
buttons while a scan runs) ends the scan at once: no file starts any more, a file still being
read has its worker ended, and the status line says *Stopping…* until it is done. What was read
so far is kept and saved; a file the scan did not finish keeps what the catalog knew of it, so
even a stopped **Rescan all** loses nothing, and the next **Scan for new** reads the rest. A
stopped scan does not ask the Audio Unit registry. The message bar then says how many files
were read, how many failed and how many were not read.

## Folders

The Settings page lists every folder scans may look in: the system's standard ones (marked
standard) and the ones added. Each has a checkbox: a folder switched off is not scanned, its
plug-ins leave the list with the next scan, and it stays listed to switch on again
(`plugin.setFolderEnabled { folder, enabled }`, `suhina-cli plugins folder-off <dir>`,
`folder-on`). An added one has **Remove**. While a scan runs, its checkbox is greyed out, and
adding, removing or switching a folder is refused with a message to wait: the scan's result
replaces the library, so a change made meanwhile would be lost.

Each folder is for a format: a standard one for the format its name says (`…/VST3`, `…/CLAP`,
`…/VST`, the Audio Unit `…/Components`), an added one for every format Suhina hosts (**All**,
the default), **VST3**, **CLAP**, **VST2** or, on macOS, **AU**, chosen beside the field that
adds it (`plugin.addFolder { folder, format }`, `suhina-cli plugins add-folder <dir> --format vst2`).
**Add** with nothing typed shows the system's folder picker instead, and what it brings back
goes in with the format the row has chosen; a folder typed as `~` or starting `~/` is the one
under the home folder. Adding a folder already there with another format changes its format. A
folder for one format gives only that format's files, so a folder of mixed plug-ins can be split
between formats. An **AU** folder is not walked: its switch asks the registry for Audio Units
(below), and the standard Component folders are the ones installed AUs live in.

**VST2** ([ADR 0022](../decisions/0022-vst2-interface-description.md)): a VST2 plug-in is a
`.vst` bundle on macOS, and on Windows and Linux a plain library file, a `.dll` or a `.so`, that
only its folder marks as one. Loading a library runs its code, so a folder for every format takes
the bundles and no libraries: a VST2 folder is added with **VST2**, as many as the user keeps. The
system's VST folders are standard ones for that format. A build without the host's `vst2` feature
lists a VST2 file it finds as failed.

The folders file (`plugin-folders.json`) is `{ "added": [{ "path", "format" }], "off": [path] }`;
the earlier form, a list of paths, is read as folders for both formats.

Audio Units are not found by walking a folder: macOS registers AUv2 components and AUv3 app
extensions with the system, so a scan asks the host for the registry and lists each effect or
instrument under its `au:<type>/<subtype>/<manufacturer>` entry, or its
`au3:<type>/<subtype>/<manufacturer>` one for an AUv3. **Scan again** on one reads that component
again: an Audio Unit asks the registry again, so its architectures and bundle are current. Its
bundle's own executable gives the processors it is built for, with
`AudioComponentCopyConfigurationInfo` answering when the bundle cannot be found or read; one
built only for another is *Wrong architecture* with them in its reason, and is never loaded. The
bundle that installs it (a `.component` from the standard folders, or an AUv3's `.appex` from
`pluginkit`) is shown with **Show in folder** when it can be found, a wrong-architecture unit
included. Generators are instruments; a MIDI processor is not listed, since the plug-in link
carries no MIDI back to a following instrument. The standard Component folders
(`~/Library/Audio/Plug-Ins/Components`, `/Library/Audio/Plug-Ins/Components` and
`/System/Library/Components`) are listed with the **AU** format, and so can an added folder be;
none of them is walked. While one AU folder is switched on, a scan asks the registry, and when
every one is switched off the next scan drops the Audio Units. An answer the host does not give
leaves the previous units and, until the next scan, a failed `au:registry` row saying so.
