---
description: What of ARA hosting is built and how it behaves - scanning, the clip host, the bindings, binding an instance, the document and its edit batches, audio sources, the archive, the editor, notes on clips, playback control, carrying edits between tracks, and where it still differs from ADR 0033
read_when: ARA, ARA plug-in, clip host, Edit with, clip.setAra, araEdits, ara_update, ara_notes, ara_playback, ara_export, ara_import, test:ara, ARA archive, audio source region, suspended region, ARA editor
type: spec
status: draft
last_verified: 2026-12-24
covers:
  - crates/plugin-host/src/ara.rs
  - crates/session/src/ara.rs
  - crates/session/src/ara_render.rs
  - crates/session/src/clip_ara.rs
  - crates/ipc/src/source.rs
---

# ARA hosting

What runs of [ADR 0033](../decisions/0033-ara-hosting.md) (proposed), stages 2 to 6 of its list
in a first form. Where the code differs from the ADR's decisions it is marked *interim*; the
decision stays the goal. Own design; the ARA API's own documents are the ADR's sources.

## Scanning

the scan marks each VST3 plug-in that supports ARA (`PluginInfo::ara`, shown
by `plugin.list`): its module declares a class in the category `ARA Main Factory Class`
with the plug-in's class name, as `ARAVST3.h` pairs them, or the module has one of each. It
is read from `moduleinfo.json` without loading anything, or from the factory's class list in
the scan worker without making any object. Catalog version 5 clears ambiguous ARA marks from version 4
multi-class VST3 files and schedules them for the next **Scan for new**. Earlier versions
rescan all VST3 files. Until then, a genuine editor in a shared module may be absent. `plugin.setHosting
... instance` is refused for such a plug-in, and an `instance` choice saved before its
support was known starts it in its file's process. The factory's API generations are checked
when an instance is bound.

The host binds the instance before its first edit and registers the playback regions
with the renderers inside that edit. This lets editors that start reading at the first
`endEditing` see their audio. An offline render gives the editors together 400 ms for
their first model update and waits up to 30 seconds in total for reported analysis.
A plug-in that exports no analysis types can still report progress for its own editor.
A negative answer about notes cannot end that analysis while progress is arriving.

The 32-bit Windows host binds no ARA document: the bindings are generated for 64-bit
processors, so it builds `ara_off.rs` in place of `ara.rs`, and a 32-bit plug-in is never
marked as supporting ARA ([plug-in hosting › 32-bit plug-ins on Windows](plugin-hosting.md#32-bit-plug-ins-on-windows)).

## The plug-in belongs to the clip

[#990](https://github.com/suhina-daw/suhina-daw/issues/990). An ARA edit is the clip's, not the
track's, so the plug-in is no longer one of the track's effects:

- **A clip names its ARA plug-in** (`Clip::ara`, the device id of its channel's clip host;
  `clip.setAra {clips, on, plugin?}`); a clip holds no other effect. Only clips that name it are
  its playback regions (ADR 0033 › 5). Clips of one track can play through different ARA plug-ins
  ([ADR 0033](../decisions/0033-ara-hosting.md) › Amendment: several ARA plug-ins on a track):
  `clip.setAra` with `plugin` uses the track's clip host of that plug-in, adding it after the
  others when there is none; without `plugin`, the track's first clip host, or the installed one
  (Melodyne first). One live editor plays the clip. Earlier editors read their own retained
  sources, as described below. A clip from a file before clips named their host (`"ara": true`) plays through its channel's first one.
- **The clip's menu:** **ARA ›** lists the installed plug-ins that edit clips
  (`Session::ara_plugins`: the scan's mark, or a host that found it), the clip's own checked;
  picking the first editor binds the clip. Picking an existing track editor opens it.
  For a new editor after a live one, Suhina renders the live output into the new editor.
  Stage renders use a stereo link and 8,192-frame blocks. A tempo or meter change anywhere
  in the project keeps the engine block size, as does a host refusing the larger setup.
  Live playback and whole-project export keep their usual block sizes.
  While stopped, one visible ARA stage may prepare a stereo result in memory after 750 ms
  without edits. The worker yields between batches and stops on playback, recording or a
  change of target. Its own host runs without the audio thread priority boost and below
  normal process priority on Windows. It writes no files and changes no clips. **Ready** means a candidate
  is available. Adding an editor or choosing **Render this state** checks the live archive,
  controller values, sources, timing and stage again before using it. A mismatch falls back
  to a fresh render. Some VST3 components return different bytes on consecutive state reads.
  If three consecutive snapshots all differ in the component alone, use the nonempty
  ARA archive, controller state, exposed and hidden settings and edit revisions instead
  of the unstable component bytes. Other components must match byte for byte.
  Only explicit commands publish a WAV and change the downstream input: **Render this stage**
  and **Listen live** in the window, and `clip.renderAra` and `clip.listenAra` through
  `Session::execute` for scripts, CLI and MCP.
  An explicit render reads the editor's state and settings on a thread of the rack's own
  while the window keeps drawing (**Preparing**): an embedded editor's host that is being
  placed waits for the window's thread, so a window that waited for the host would stand
  still until the request's time limit.
  ARA modification and playback-region notifications invalidate the whole candidate. A time
  range alone does not establish a safe restart point for a stateful pitch processor.
  See [ARA model updates](https://github.com/Celemony/ARA_API/blob/main/ARAInterface.h#L1914-L1942).
  Save the project first so the intermediate WAV has a home. An edited clip
  also has **Open in** (Alt+M) and **Stop editing with** its plug-in.
- **ARA stages.** Save the project, then choose **Render <editor> into ›** on a clip to
  feed one editor's output to another. The numbered buttons open the retained editors.
  Choosing an editor to view leaves the signal path alone. The same plug-in can appear
  once per track and serve several clips. Both the clip editor and Devices › ARA show
  the selected clip's stages first, then the track's other editors. A tab for another
  clip selects that clip. A host without clips has no render target. The tab menu opens above the
  editor. Since plug-in protocol 22, on Windows, `place_editor` carries up to four menu
  rectangles; the host excludes only those pixels from the editor window. Other hosts retain a
  rectangular viewport. From protocol 23 the host reports `ara_changed` when an edit invalidates
  a speculative render. The editor stays visible during a divider drag. Suhina limits intermediate size
  requests while the plug-in catches up and sends the final size on release.
  The toolbar names the opening editor before the host reads the source state, then shows
  render progress, WAV saving and the destination editor's analysis. While a host loads or after it crashes,
  the source plays through the track directly. **Restart** retries a crashed editor.
  The ARA menu marks every plug-in already used on this track as **In use**.
  Dragging tabs changes their display order for this session. The stage numbers keep
  their meaning. A **Track** tab opens an editor assigned to a different clip or no clip.
  **Live** identifies the final processor. **Rendered** means the mix uses a snapshot.
  Choose **Listen live** on a rendered stage to audition its current settings without
  later stages. **End preview**, switching stages, hiding the panel, rendering, or
  rebuilding the playback graph restores the mix. Saving and exporting use the project
  chain. Right-click a tab to render it or delete the editor from the entire track.
  Deleting drops the editor's links but keeps existing prints until an upstream refresh.
  **Render this state** prints just the selected editor, before clip gain,
  fades and track devices, to a new stereo float WAV in the project's `ARA/` folder.
  A print that would exceed the project reader's 1 GiB decoded audio limit per file
  is refused before rendering. The clip keeps its current audio.
  On the last stage the WAV plays directly. On an earlier stage the next editor gets the
  new samples with the same source and modification IDs. The editor decides how it
  reanalyzes changed samples. Further printed stages keep their audio and show `*`
  until rendered in order. A refresh needs the same duration and a private output.
  Undo brings back the old source. The project keeps the ordered stage device IDs,
  input contents, original loop passes and refresh flags in `audio.ara_stages`.
  Only the live final editor occupies `clip.ara`. Keep the WAVs with the project.
- **Signal flow:** source → rendered stages → optional live editor → clip gain and fades → the track's
  devices → Main. The plug-in reads the source itself (ADR 0033 › 4), so gain never reaches its
  analysis; the host applies each clip's gain and fades to the renderer's output, as the ARA API
  describes for per-region processing in the host. The track's other clips go past the plug-in.
- **Hosting:** each ARA plug-in the clips name is one of the channel's clip hosts
  (`Device::clip_host`), which lead the chain in the order they were added, which the device lists
  leave out and which a device command never puts behind another device. The engine runs each on
  its own (never in a joint block with the plug-ins after it), fed with nothing, so it renders only
  its own clips. During playback only the assigned host passes each clip's frames, scaled by the
  clip's gain and fades. A previous editor still rendering a removed region stays silent. While
  stopped the hosts pass editor auditions at unity. The track's other clips are added after them. Overlaps of ARA clips stay refused (decision 6), so one
  renderer per host is enough; overlaps would need one per concurrently sounding region, round
  robin. A disabled or missing host leaves its clips playing as they are, and so does a removed
  one, whose clips then name none. The default render range includes the end of the last
  hosted clip even when there are no ordinary clips, before adding the device tail and latency.
- **The device area** of a track with clip hosts has **ARA** and **Devices** tabs on its left
  edge. **Devices** shows the ordinary chain first. **ARA** shows the clip hosts and a clip
  count in each header. Hover the count for the assigned clips' names and start beats. Its
  panels sit in a row above the selected stage's toolbar and editor.
- **An insert becomes a clip host, and back** (`device.setAra {track, device, on}`, the **ARA**
  button in the header of a plug-in that edits clips, lit while it is a clip host; its hover says
  that what an insert holds, such as audio it took in, does not carry over). On, the
  plug-in moves after the track's other clip hosts and the track's audio clips that play through
  no ARA plug-in play through it; refused for a device in a group, an instrument and a plug-in that
  neither the scan nor a running host has confirmed supports ARA, including VST3 effects.
  Off, it goes to the end of the chain
  as an insert, its clips play as they are, and its ARA edits stay in its state unbound (the
  `suhina`/`araInsert` extension) for when it is switched on again. The rack loads a switched device
  again, bound or not.
- **The editor** opens with a double-click on an ARA clip. It waits for the clip's own host
  and selects that clip there, even when another host on the track is already running.
- **Copies and moves** keep the clip's plug-in and its edits; a clip moved to another track names
  the clip host of the same plug-in there (or none), and a copied track's clips name the copy's
  clip hosts. The move prompt names only the editors of the clips leaving their tracks.
  A new host follows the existing hosts. A legacy `ara: true` stays with its original host if
  the order changes and is cleared when that host is removed or switched off.
- **In a chain it is an insert** ([ADR 0033](../decisions/0033-ara-hosting.md) › Amendment: an
  ARA plug-in in a chain is an insert). An ARA plug-in dropped on a track, added with
  `device.addPlugin`, or in an imported project is an ordinary effect where it was put, bound to no
  clip. Only clip hosts are bound (`Device::clip_host`, set by `clip.setAra` or `device.setAra`);
  a track with an insert of the plug-in gets a clip host of its own beside it. The session decides
  it in one place for the live rack and the offline render (`ara::binds_clips`).
- **Old projects:** a device whose saved state holds an ARA archive (it was bound when it was
  saved) is loaded bound again unless explicitly switched to an insert. With no clip hosts it keeps editing every audio clip of its track;
  the first selection of that plug-in through **ARA** or `clip.setAra` there makes it the clip host and names those clips. A
  device without an archive loads as an insert. One whose track has no audio clips it can be
  given loads without a document; the host keeps the archive and gives it back with the
  plug-in's own state, so a save or a restart keeps the edits and the binding until a document
  restores them.

## ARA signal flow and refresh decisions

The diagram follows one enabled arrangement clip. A, B and C stand for different
editors. The order belongs to the clip. Switching tabs only changes which editor
receives the selection.

```mermaid
flowchart TD
    S["Scan VST3 classes • apply per-plug-in ARA setting"] --> A["Clip menu → ARA → choose live editor A"]
    A --> Q{"User action"}
    A -->|Playback| L
    Q -->|Open a stage| V["Select its region • leave playback unchanged"]
    V --> Q
    Q -->|Choose a different live editor| X["Change live assignment • no audio transfer"]
    Q -->|Render this state| P
    Q -->|Render A into B| P
    Q -->|Add B after a printed final stage| B
    P{"Saved project, available source and host, earlier prints current?"}
    P -->|No| F["Keep prior playback • show reason"]
    P -->|Yes| R["Snapshot state → offline editor at song position → new float WAV"]
    R -->|Failed, silent or nonfinite| F
    R -->|Written| I{"Same clip and target? Private output on refresh?"}
    I -->|No| O["Reject install • WAV may remain on disk"]
    I -->|Yes| J{"Already printed?"}
    J -->|No| N["Retain host, input and passes • make WAV the clip source"]
    N -->|Render into B| B["Bind B to the new source"]
    N -->|Render this state| D["Play the printed WAV"]
    J -->|Yes| U["Replace only this output • keep content identity"]
    U -->|Has successor| H["Notify next editor of changed samples • flag later prints *"]
    H --> K{"Any later print marked *?"}
    K -->|Yes| W["Keep previous downstream sound until refreshed"]
    W -->|Render first starred stage| P
    W -->|Playback| M
    K -->|No| L["Live final editor"]
    U -->|No successor| D
    X --> L
    B --> L
    L --> M["Clip gain and fades → track devices → Main"]
    D --> M
```

**Example with three editors.** A and B have been printed. C is live.

```mermaid
flowchart LR
    O["Original"] --> A["A"] --> WA["WAV A"] --> B["B"] --> WB["WAV B"] --> C["C"] --> Mix["Mix"]
```

| Action | B reads | C reads | What reaches the mix |
| --- | --- | --- | --- |
| Open A and edit | A1 | B1 | C over B1 |
| Render A | A2 | B1 | C over B1, B marked * |
| Render B | A2 | B2 | C over B2 |
| Render C | A2 | B2 | C1 WAV alone |
| Undo the last print | A2 | B2 | C over B2 |

Each number identifies a file revision. The star tracks a changed upstream print,
not every unsaved gesture. A live successor can reanalyze immediately. Its own
note boundaries and edits are plug-in dependent. No stage writes back upstream.
While stopped, auditions are allowed. During playback only the assigned live host
can contribute at the clip's frames. A fully printed clip bypasses all clip hosts.

### Where to investigate a broken chain

| Symptom or boundary | First check | Implementation |
| --- | --- | --- |
| Wrong editor appears | Class identity and the library ARA override | [Scanner](../../crates/plugins/src/scan.rs), [manager](../../crates/ui/src/settings/plugin_manager.rs) |
| The wrong stage opens | Compare the selected tab with the live playback owner | [Detail area](../../crates/ui/src/app/detail_area.rs), [clip assignment](../../crates/session/src/clip_ara.rs) |
| Printing fails | Check duration, previous file, stale predecessors, state capture and offline response. A clip must fit in one hour, and with its plug-in's latency the stage render must fit the one-hour limit. An unconfirmed plug-in latency refuses the print. | [Prepare, render and install](../../crates/session/src/ara_render.rs) |
| The next editor reads old audio | Compare WAV versions, source ID, mapping address and modification ID. Check the host update after installation. | [Layout](../../crates/session/src/ara.rs), [rack](../../crates/session/src/rack.rs), [sample access](../../crates/plugin-host/src/ara.rs) |
| A voice doubles | Check playback masks even when an old renderer returns nonzero samples | [Host gains](../../crates/engine/src/lib.rs), [mix](../../crates/engine/src/chain.rs) |
| State differs after reopen or undo | Compare ordered host/input IDs, passes, stale flags, live owner, plug-in archives and external WAVs | [Model](../../crates/model/src/clip_audio.rs), [project file](../../crates/project-file/src/lib.rs) |

### Regression cases to keep

- Refresh A with B and C already printed. Refreshing C before B must fail. After B,
  C stays starred until its own render. Repeat after saving and reopening.
- Change a clip during the worker render, then try a shared output. Check both the
  previous sound and any unreferenced WAV. Undo changes references and can need old files.
- Test a moved, split, trimmed or looped clip and a tempo change. Compare saved passes
  with the new song range. A duration change currently blocks refresh.
- Change a pitch by hand upstream. Verify the downstream analysis and hand-edited notes
  separately. Stable IDs alone cannot prove musical edits still align.
- Simulate an editor refusing a source update. WAV installation and the host's later
  response are separate events. Check for disagreement between live playback and reopen.

Start with [the three-stage refresh and undo test](../../crates/session/src/ara_render.rs)
and [the two-renderer playback tests](../../crates/engine/src/plugin_tests.rs).


## What runs

What runs now, in [#667](https://github.com/suhina-daw/suhina-daw/pull/667) (stages 3 to 6 of
the list below, in a first form). Where it differs from the decisions above it is marked
*interim*; the decision stays the goal.

- **Bindings.** The ARA headers (2.3, Apache-2.0) are vendored in `third_party/ara-api`
  (`VENDORED.md` names the commit). `scripts/ara_bindings.sh` generates
  `crates/plugin-host/src/ara_sys/` from them with bindgen, with its layout checks, so a
  struct that does not match the C headers fails to compile. The three VST3 interfaces of
  `ARAVST3.h` are declared by hand in `crates/plugin-host/src/ara.rs`. The headers pack structs
  to 1 byte on x86 and to 8 on ARM, so the bindings are generated once for each (`x86.rs`,
  `arm.rs`) and the host builds with the one for its CPU.
- **Model updates.** The host calls the document controller's `notifyModelUpdates` every 250 ms
  while it is not editing, right after every edit and restore, and before storing the edits, as
  the API asks ("periodically by the host whenever not editing"). Without it a plug-in sends what
  an edit set off only on its own timer, which showed as a clip resize drawn about 2 s late in
  the editor (#718).
- **Musical context.** The document carries the song's tempo map as ARA tempo entries (seconds
  and quarter notes; a tempo ramp gets one a beat, since ARA takes the tempo as even between two)
  and its time signatures as bar signatures, and the host's content access controller hands them
  to the plug-in's musical context readers, so its timeline counts bars as the song does (it
  counted from 1 at the clip). A change in either reaches it as an edit
  (`updateMusicalContextContent`). A document without them, from an older engine, is an even
  tempo in 4/4.
- **Transport requests.** The plug-in's own play and stop buttons and a click in its editor's
  timeline reach Suhina's transport: the host's playback controller queues them and sends
  `ara_playback` (protocol version 12), and the window plays, stops or moves the play position
  through the tempo map. A newer position replaces one not sent yet. The app takes these requests
  in on the thread that reads the host's lines, before it wakes the window, so the frame it wakes
  moves the transport. Until the engine reports the position asked for (or a second has passed),
  the host shows the plug-in that position in its process context while the transport is stopped:
  the request goes to the engine and back, and the plug-in otherwise drew the old position from the
  next block, its playhead flickering back for a moment. A loop made or switched in the
  editor is the arrangement's loop (`ara_playback` `cycle` and `cycle_on`, protocol version 14):
  its start and length in seconds become beats through the tempo map and `transport.setLoop`, its
  switch `transport.setLoopEnabled`, and a newer loop replaces one not taken yet, as a dragged
  loop asks on every move. The plug-in sees the arrangement's loop, however it was set, in each
  block's process context (`cycleStartMusic`, `cycleEndMusic`, `kCycleActive`). A click on a clip in the arrangement
  moves the play position there, so the editor follows the clip it shows (#717). The rules that play
  from a selected clip's start (Settings › Play from, and a clip picked) give way
  on a track with an ARA plug-in, except that a click on a clip's name bar moves the marker to its start: there the editor's timeline and a click set where
  play starts.
- **Copies keep their edits** (ADR 0033 › 5). A clip that gets its own content (a paste, a split's
  second part, notes copied on edit) names in the update the modification it is a copy of
  (`clone_of`): the same clip's earlier one, or for a new clip the narrowest region of the same
  file whose span holds its own. The host makes the new modification with
  `cloneAudioModification`, so it starts with those edits; a plug-in that cannot clone gets a new
  one, as before.
- **Edits taken to another track** (stage 6 in part, #722). A clip an ARA plug-in edits that is
  moved or copied to another track asks first: **Keep edits** or **Copy as new** (or Cancel).
  `clip.moveMany` takes it as `araEdits` (`keep`, or `new`, the default). With keep, the track it
  goes to gets the same plug-in first in its chain as its clip host when it has no clip host of it
  (with no state of its own; an insert of the plug-in there is not one),
  and the clip's edits go along: the first track's plug-in stores the clip's modification and its
  source on their own (`storeObjectsToArchive` with a filter, a partial archive: `ara_export`),
  and once the other track's plug-in runs with the clip, it restores them for the clip's
  modification there (`restoreObjectsFromArchive` with a filter mapping the old persistent id to
  the new one, `ara_import`; protocol version 13). The session keeps each carry until it is done,
  for at most 60 s, and says when it could not be. A clip that keeps its content on the other
  track keeps its modification in the shared document (below), so its edits are already there;
  the archive carries them where it gets a content of its own.
- **Loading and analysis on the clips.** While an ARA plug-in loads, its track's audio clips say
  so (dimmed, "<plug-in> loading"); while it analyses them, how far (the least done of the
  track's sources, from the plug-in's analysis progress, sent as `ara_analysis` when it moves by
  a percent), with a bar filling along the bottom. The clips cannot be edited in it until then.
  An analysis ends when the plug-in reports it completed, or when, asked whether the source's
  notes are still incomplete (each time the notes are read, and every second while a clip shows
  the analysis), it says they are not: a plug-in that restores its analysis from an archive
  reports only that it started (#816). One progress covers all of a source's analyses, so
  while the plug-in says another content type it lists as analysable is incomplete, the
  analysis shows until that one is done too, or until it has not reported for 3 s (a type it
  never analyses unasked). A track that leaves the document forgets its sources'
  analysis, so the next track that plays one asks for it again. After an archive is restored
  every source's analysis is asked for again, as one asked for before may have been dropped for
  the archive's without a *completed* report; and a plug-in that keeps saying the notes are
  incomplete while every region of the track has them is taken as done once it has not
  reported for 3 s (Melodyne after a project is opened again, #816).
- **Notes on the clips** (#720). After a model update in which the plug-in said a region's,
  modification's or source's notes may have changed (not with "note scope remains unchanged"),
  and after the host's own edits, the host reads every region's notes with a playback-region
  content reader, outside the update as the API asks, and sends those that changed as
  `ara_notes` (times from the region's start, pitch, volume; at most 16 384 a region). The
  session keeps them by clip while the plug-in runs; the arrangement draws them as bars over
  the clip's waveform, which dims under them, placed through the tempo map. A bypassed
  plug-in's notes are kept and not shown. When the factory lists notes among what it analyses, the host asks it once
  for each source whose notes are not found yet (again after the tracks that played it left), so they show without the editor being opened. A
  finished analysis (its progress Completed) has the notes read too, and while a region has none
  yet they are looked for again every second, as a plug-in may finish without saying the content
  changed.
- **The document** (ADR 0033 › 2). `load` carries an optional `ara` document (protocol version 9):
  the track's name and place, the project's document key, the tempo, the sources (an id, a name
  and a shared-memory address each) and the regions (clip id, content id, start, length and
  offset in seconds). The host queries the component for `IPlugInEntryPoint`, requires ARA 2.0
  Final and initialises the factory once per process. The instances of one plug-in whose
  documents carry the same key (one per project: the session's rack makes it) share one document
  controller in their host process: the first makes it, with the host interfaces and the
  musical context, and each adds its track as a region sequence (named and ordered as the
  track), the sources and modifications it lacks (tracks that play the same content share its
  modification, and so its edits) and one playback region per clip, in one edit, then binds in
  every role (`IPlugInEntryPoint2` when there is one) before processing is set up. Its renderers
  get its own track's regions; its editor shows every track, so the plug-in's editor lists the
  project's tracks and shows the others' notes. On unload the track's regions leave its
  renderers and go with its sequence in one edit; the last track's unload takes the sources,
  modifications and context, then the document controller, as ARA prescribes. An instance let
  go of later (just loaded) leaves the document at once. An offline render's plug-ins share
  documents the same way, under a key of their own; a document without a key is the instance's
  own. A plug-in that cannot be bound
  does not load, and the reason is the device's (`... could not start: the plug-in does not
  support ARA`).
- **Persistent ids.** A source's id is its audio pool key, a modification's is `content-<id>`, a
  region's is `clip-<id>` ([#568](https://github.com/suhina-daw/suhina-daw/issues/568)).
- **Loops.** A looped clip is a region for each pass through its loop, all of one modification,
  so an edit plays in every repeat: the first pass's region is `clip-<id>`, the later ones
  `clip-<id>-<pass>`.
- **Audio** (ADR 0033 › 4). `suhina_ipc::AudioSource` writes a file's decoded samples once, planar
  32-bit floats after a checked header, into a region the host maps read only; `readAudioSamples`
  copies from it in chunks, as 32- or 64-bit samples, with silence outside the source.
- **Transport.** An ARA plug-in renders by the song position, so the engine sends a `Transport`
  event (playing, position in samples) and a `Tempo` event with every block to a plug-in loaded
  with a document, and the VST3 host turns them into the block's process context.
- **The project keeps the edits** (ADR 0033 › 7). The device's state is the component's state and
  its track's part of the document archive (`storeObjectsToArchive`, with the factory's
  `documentArchiveID`, filtered to the sources and modifications its clips played, and the
  document's own data) in one blob, so save, autosave, backups and a restart keep them as they keep any plug-in's state. On
  load the archive goes back with `restoreObjectsFromArchive` in an edit, once the document is
  built; an archive of a kind the plug-in does not read is refused with the reason.
- **Clip edits** (ADR 0033 › 3). When the track's clips change (moved, trimmed, added, removed,
  muted, a tempo change, an undo of any of these), the session sends the plug-in the whole new
  document at once (`ara_update`, answered `ara_updated`): the samples of files already shared
  are not shared again, only a new file's. The host matches it with what it holds by persistent
  id and changes it in one edit: a new source or modification is made, none goes (their edits
  stay in the archive, so an undo brings a deleted clip back with its edits), a region that moved
  or changed length is updated in place (`updatePlaybackRegionProperties`), a new one made, and
  one that is gone, or plays another content now, is taken out of the renderers and destroyed.
  Moving and trimming change nothing else, so the plug-in plays on and its editor stays open.
  Adding or taking out regions changes the renderers, which ARA allows only while the plug-in
  does not render: its processing stops for that and starts again, as for a latency change, a
  gap of a few blocks. Where an update fails, and for a plug-in loaded without a document (its
  track had no audio clips), the change instead loads it again with the new document once the
  clips have stayed put for 0.75 s, the edits of the clips still there coming back by their ids
  and an editor that was open opening again.
- **The editor in the clip's place** (stage 7, first part,
  [#594](https://github.com/suhina-daw/suhina-daw/issues/594)). An arrangement audio clip on a
  track whose plug-in is bound shows that plug-in's editor in the detail area's Clip view, where a
  MIDI clip has its piano roll ([clip editor](ui-clip-editor.md) › Where it opens). The
  session tells the plug-in which clip is selected with `ara_select` (a message that is not
  answered), and the host passes it to the editor view's `notifySelection`. The host keeps the
  selected clip's id: a selected region that an edit takes out (Stop editing) is unselected
  before it is destroyed, and when the region is made again (editing the clip again) or the
  hidden editor is shown again (an embedded editor placed where it shows, a floating one
  opened), the selection is told at once and once more 0.4 s later, when
  the plug-in has taken in the new region (the ARA API asks a host to send the selection when
  a view opens again). The editor is
  embedded whatever the embedding setting says for other editors; **Float** takes it out to a
  window of its own and **Dock** back (`Session::set_ara_floating`). The **×** at the right end
  of the row with **Float** hides the editor (View › Hide editor) and nothing else: the plug-in
  keeps the clip and its edits, and its tooltip says so. On Windows an editor's
  window passes the keyboard focus on to the plug-in's view, so its keys (Ctrl+Z) are its own. The clip's menu
  (**Open in** the plug-in) and Alt+M open it. The overlap marks and fixes, and the
  question when the plug-in is removed, come with the overlap guard.
- **Found when it loads, too.** The host tells the engine with `loaded` whether the plug-in
  answers `IPlugInEntryPoint` (`edits_clips`). One the scan did not mark (the module's ARA class
  named differently, say, or a catalog from before the scan read ARA) is then remembered by the
  catalog as an ARA plug-in, in any project. The device is not loaded again: an insert stays an
  insert, and only a clip host is bound to the clips. The answer
  counts only for a unique matching audio and factory class name, or one audio class and
  one factory in the entire module (`scan::may_edit_clips`). A shell that answers
  `IPlugInEntryPoint` on all components cannot qualify them all with one unmatched factory
  ([#1673](https://github.com/suhina-daw/suhina-daw/issues/1673)). A device an earlier build made
  a clip host that way, whose plug-in the catalog does not list as ARA, loses the mark at the next
  device edit, in that edit's undo step, and shows in its chain again.
- **Opened as a host with a pitch editor built in does.** A clip's menu (**Open in** the plug-in)
  and Alt+M work on any audio clip in the Arrangement: when the clip's track has no ARA plug-in
  running, the installed one (the scan's ARA plug-ins, Melodyne first, else Melodyne by name) is
  added to the track, and its editor opens in the clip's place once it runs with the clips.
- **A clip host goes first in its chain**, where `clip.setAra` adds it: it plays the clips from
  their files, so a device before it would not be heard. Observed in another host, which moves it
  there too. An insert stays where it was put (`device.addPlugin`'s result says `clip_host`
  false).
- **Other interim limits.** Warped clips are described at their file's speed (their start and end follow the song), and the overlap guard and suspension (ADR 0033 › 6) are not built: overlapping
  clips are both in the document. Offline renders load the plug-in with the same document. The
  `notifyDocumentDataChanged` flag is kept but not read yet: the edits are noticed when the
  state is read. `test:ara` (ADR 0033 › 10) does not exist yet; the test VST3 plug-in, listed as an
  ARA one, checks that a document reaches the host and that a refusal is reported.
