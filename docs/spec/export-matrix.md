---
description: Export audio from unsaved sessions, multiple sources and ranges, file formats and a durable render queue
read_when: render matrix, stems, export audio, render queue, project.export
type: spec
status: draft
last_verified: 2026-12-29
covers:
  - crates/session/src/export.rs
  - crates/session/src/export_queue/presets.rs
  - crates/ui/src/app/export_dialog/presets.rs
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
    "prefix": "{project} - ", "suffix": " - mix",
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
are integer sample frames on that clock. Without bounds the default render uses the
engine's natural length, including release tails. The dialog sends explicit bounds for
**Whole** so a hard cut ends exactly at the last enabled clip, including any silence
after the last note. Reopening the dialog updates that end for arrangement edits. The end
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

## Export presets

**Presets…** saves the selected sources, named mixes, routing, file pattern, prefix,
suffix, formats and processing under a user name. A preset can open by default on a
new project. Keep the current destination. Never store audio, the project's path or
permission to replace files. A preset can follow the active time selection (or whole
song) for a single column. Multiple columns keep their named bounds. Whole follows
the project's clip end. Applying a preset only changes the export form.

Bind tracks by kind and name, including the members of custom mixes. A track's number
in a different project cannot identify it. Ask for explicit replacements if a name
is missing or ambiguous. A group or bus follows its current inputs. Deleting or
updating a preset leaves previously queued jobs intact.

The optional `prefix` and `suffix` accept the same fields as the pattern, without
path separators. They surround the base name inside each subfolder, before the
extension. Validate expanded names before rendering. For example, `{range}/{source}`
with prefix `01-` and suffix `-dry` can write `Intro/01-Drums-dry.wav`.

## Queue

Queue private snapshots separately from autosave. Persist versioned job data atomically.
Materialize temporary audio and check stable media on restore. A missing dependency,
failed plug-in, destination conflict or unavailable grant holds that job for attention
while unrelated jobs can run. Restart leaves interrupted work paused. Revalidate paths
and access before starting, never assume that the desktop's grants belong to a client.
Remove unneeded private media only when no job needs it.

## Files and rendering

The pattern is relative to the chosen folder. Literal slashes create subfolders.
Use `{project}`, `{source}`, `{tracknumber}`, `{range}`, `{format}`, `{samplerate}`,
`{date}` and `{counter}`. The encoder adds the extension. The counter starts at one
in range, source and format order. The preview rejects duplicate names even when they
differ only in case. A job accepts up to 1024 ranges, four format settings and 4096 files.

Each compatible pass retains at most 64 MiB of sample data in memory before switching
to temporary full-precision storage. Scratch and WAV space are checked where the volume
reports capacity. Files are staged beside their destinations. Publication starts only
when every encode has finished and the destinations have been checked again. Each file
is committed separately. A filesystem failure during publication can leave earlier
complete files in place. Inspect those paths before retrying.

## Command line

Save the inner `matrix` object above in `matrix.json`. Choose source IDs from your project.
For a first test, use just `"main"` in the sources lists.

```sh
suhina-cli render --demo --matrix matrix.json -o Exports
suhina-cli queue add --demo --matrix matrix.json -o Second
suhina-cli queue list
suhina-cli queue run
```

Replace `--demo` with a project path. Pass `--overwrite` only to authorize replacement.
For queue operations that take arguments, pass a JSON file after the operation, such
as `suhina-cli queue move move.json` with `{"job":3,"index":0}`. Other operations are
`edit`, `duplicate`, `cancel`, `retry`, `relink` and `remove`. The same commands are
available through MCP under `queue.*` with [the caller's grants](../mcp.md).
A run returns the updated list. Check each job's status and error independently.

Use `queue.presets` to list names and the default. `queue.presetSave` takes `name`,
`matrix` and optional `replace`, `default`, `single` and `followSelection` flags.
`queue.presetLoad` takes `name`. It returns an ordinary matrix for the current
project and a list of source bindings. If any binding has no unique match, the
matrix is withheld. Supply the chosen track IDs in binding order as `tracks`.
`queue.presetRemove` takes `name`. Agent presets use the same isolation as jobs.
For example, save this as `preset.json` and use `{"name":"Delivery"}` in `load.json`.

```json
{
  "name": "Delivery",
  "matrix": {
    "prefix": "01-",
    "suffix": "-dry",
    "pattern": "{range}/{source}",
    "formats": [{"format":"wav","bitDepth":"24","dither":true}],
    "ranges": [{"name":"Song","sources":[1,2]}]
  }
}
```

```sh
suhina-cli queue presetSave --demo preset.json
suhina-cli queue presets
suhina-cli queue presetLoad song.suhina load.json
```

## Sources

Own design, the public [REAPER user guide, rendering regions](https://dlz.reaper.fm/userguide/ReaperUserGuide726c.pdf#page=409),
[Ardour's stem export manual](https://manual.ardour.org/working-with-sessions/interchange-with-other-daws/stem-exports/)
and the observations in [Export](export.md#observed-in-live).
