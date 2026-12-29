---
description: Export audio from unsaved sessions, multiple sources and ranges, file formats and a durable render queue
read_when: render matrix, stems, export audio, render queue, project.export
type: spec
status: draft
last_verified: 2026-12-29
covers:
  - crates/session/src/export.rs
  - crates/ui/src/app/export_dialog.rs
  - crates/media/src/write.rs
  - crates/engine/src/sends.rs
---

# Export matrix

[Design brief for #205](https://github.com/suhina-daw/suhina-daw/issues/205#issuecomment-8194911372).
This extends [single file export](export.md). Both use the running project's state. Neither
needs a saved project or adds an undo step.

## The job

`project.export` accepts a destination directory in `path`, optional `overwrite` and an
object `matrix` in place of the single file options. Each range names the cells checked
in its column. Each checked cell produces one file for each enabled format.

```json
{
  "path": "Exports",
  "matrix": {
    "pattern": "{range}/{source}",
    "ranges": [
      {"name":"Song", "sources":["main"]},
      {"name":"Intro", "start":0, "end":16, "sources":[1,2,{"name":"Backing","tracks":[1,2],"routed":true}]}
    ],
    "formats": [
      {"format":"wav","sampleRate":48000,"bitDepth":"24","dither":true},
      {"format":"mp3","sampleRate":48000,"mp3Rate":"320"}
    ],
    "mono":false, "normalize":false, "returns":false, "mainFx":false,
    "tailMode":"cut", "tail":0
  }
}
```

Bounds are beats unless the range has `frameRate` (positive Hz), in which case both
are integer sample frames on that clock. No bounds means the whole arrangement. The end
is exclusive. A positive duration must resolve to at least one frame at every output
rate. A source is `"main"`, a track ID or a named mix of track IDs. Mixes default to
direct summing. Routed mixes take their common downstream buses once. Keep key inputs
audible to their detectors. Warn about overlapping paths and nonlinear master effects.
The result lists the completed files and warnings. Resolve output names before the first
block, including subfolders, using the job's fixed date. Enforce the caller's permissions
on every expanded path. A name from the project cannot introduce a path separator.

## Using the dialog

Open on the arrangement time selection, otherwise the whole song. Loop, marker pairs,
typed bounds and dragging set export-local ranges. The clock, musical position and sample
frame displays describe the same instants. Expand to the matrix to see source names,
their routing and a column per range. Keep settings when switching. Use the same theme
and table components as the plug-in manager and missing files dialog. Show output names,
conflicts, progress and an explicit choice before replacement.

Tail mode `cut` ends at the boundary, `extra` continues the arrangement by the given
beats, `decay` lets existing effects ring without starting new material, and `wrap`
folds that decay into the start of the selected interval. Mono is a one-channel fold.
Normalize the resulting peak only if requested. Apply dither only for integer PCM.

## Queue

Queue private snapshots separately from autosave. Persist versioned job data atomically.
Materialize temporary audio and check stable media on restore. A missing dependency,
failed plug-in, destination conflict or unavailable grant holds that job for attention
while unrelated jobs can run. Restart leaves interrupted work paused. Revalidate paths
and access before starting, never assume that the desktop's grants belong to a client.
Remove unneeded private media only when no job needs it.

## Sources

Own design, the public [REAPER user guide, rendering regions](https://dlz.reaper.fm/userguide/ReaperUserGuide726c.pdf#page=409),
[Ardour's stem export manual](https://manual.ardour.org/working-with-sessions/interchange-with-other-daws/stem-exports/)
and the observations in [Export](export.md#observed-in-live).
