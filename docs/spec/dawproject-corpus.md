---
description: How to author the DAWproject files used to test the reader and writer, from Suhina and from the programs that write the format
read_when: making DAWproject test files, corpus, new series, round trip, Cubase, Bitwig, Studio One, save as DAWproject
type: howto
status: current
last_verified: 2026-12-07
covers:
  - crates/dawproject/tests/corpus.rs
---

# Making the `.dawproject` test corpus

How to author the files under `corpus/dawproject/` used by `crates/dawproject/tests/corpus.rs`.
Read [`CONTRIBUTING.md`](../../CONTRIBUTING.md) › Clean-room first: every file must be made by
you, in your own copy of a program, from scratch.

## Rules

- **Change one thing per file.** Each file is the previous one plus one edit, saved under a new
  name, so a diff between neighbours shows what that edit changed.
- **Only your own content.** No samples, presets, loops or demo projects from a commercial
  library or pack. Audio comes from your own recording or from Suhina itself.
- **Save, don't click around.** A program also saves view state; every extra click adds noise.
  Make the edit, save, move on.
- **Name the writer.** Put the program and version in the file name or in the README beside the
  series, so a reader knows which implementation a file exercises.

## Setup

1. Note the program's name, version and edition and your OS.
2. Create `corpus/dawproject/` in your Suhina checkout. It is gitignored; nothing here is
   committed.
3. Start from a new, empty project and save it as a `.dawproject` file in that folder.

## Series 1: basics

| # | File name | Edit from the previous file |
|---|---|---|
| 00 | `00-base.dawproject` | Empty project, tempo 120, 4/4. |
| 01 | `01-tempo-128.dawproject` | Set the tempo to 128. |
| 02 | `02-midi-track.dawproject` | Add one MIDI track with no instrument. |
| 03 | `03-midi-clip.dawproject` | Add one MIDI clip with one note, C3, quarter note. |
| 04 | `04-audio-clip.dawproject` | Add one audio track and one short audio clip. |
| 05 | `05-session-clip.dawproject` | Put a clip in a launcher slot and add a second scene. |
| 06 | `06-warped-audio.dawproject` | Turn warp on for the audio clip and move one warp marker. |
| 07 | `07-plug-in.dawproject` | Add one VST3 plug-in with a saved state. |

## Series 2: another writer

Repeat Series 1 in a second program that writes DAWproject, in a folder named after it
(`corpus/dawproject/bitwig/`, `corpus/dawproject/cubase/`, …), so a failure names the writer.

## Running the tests

```sh
cargo test -p suhina-dawproject --features corpus
```

Without the corpus the test names the missing folder and this document. The files are never
committed; the test is gated by the `corpus` feature and does not run in CI.
