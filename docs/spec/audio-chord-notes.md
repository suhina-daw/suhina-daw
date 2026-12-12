---
description: Experimental. The notes of one struck chord in an audio clip found, shown on key rows in the audio editor and moved or silenced one by one in place; the method, its commands, what the project keeps and its limits
read_when: chord notes, notes in audio, edit a note of a chord, move one note of a recorded chord, mute a note in audio, clip.findNotes, clip.takeNotes, clip.setNote, clip.clearNotes, note search, Notes tab, note_edits, Note edits folder, quasi-harmonic model
type: spec
status: planned
last_verified: 2026-12-12
covers:
  - crates/instrument-analysis/src/chord_edit.rs
  - crates/instrument-analysis/src/chord_edit_tests.rs
  - crates/session/src/note_edits.rs
  - crates/ui/src/detail/audio_editor_notes.rs
---

# Notes of a chord in an audio clip

**Experimental.** An audio clip that holds one struck chord (a piano or a guitar chord, played
once and left to ring) can have that chord's notes found and each of them moved to another pitch,
made louder or quieter, or silenced, while the rest of the recording stays as it is. The clip
plays the changed sound from a file of its own; the file the notes were found in is never
changed, and every edit starts from it again.

The analysis follows [ADR 0045](../decisions/0045-instrument-sample-analysis.md): the method is
in `instrument-analysis`, which owns no files, jobs or projects, and the session owns the search,
its cancellation and the commands.

## Method

The chord's partials are measured on the recording itself, and an edit replaces only the edited
note's partials.

1. **The strike.** The search starts at the loudest rise in the range it is given, so the range
   may begin a little before the chord.
2. **The partials.** The modal fit ([fitting](instrument-modal-fitting.md)) names the chord's
   partials. Each note is a stiff string's series, partial `k` at `k · f0 · √(1 + B·k²)` (`B`
   the string's inharmonicity); a note given by its key takes the `f0` and `B` that fit the
   measured partials best. A partial the series predicts and the fit did not find is added.
3. **The carriers.** From the strike on, in overlapping frames, every partial is a carrier at its
   frequency with a complex amplitude and a slope, and all the carriers of a frame are solved
   together by least squares (the quasi-harmonic model). The slope corrects each carrier's
   frequency. Low partials are measured in long frames (0.372 s under 1 kHz), which tell the
   partials of notes a third apart from each other; higher ones in shorter frames (0.186 s, 0.093
   s, 0.046 s over 4 kHz), which follow their fast decay. The first frame's window rises in 2 ms
   and stays up, so the strike's first moments weigh as much as what follows.
4. **Shared partials.** A partial two notes have at the same frequency (an octave's, a fifth's) is
   split between them by what each note's neighbouring partials lead one to expect of it
   (spectral smoothness).
5. **The edit.** The output is the input, less the edited note's carriers as measured, plus the
   same carriers at their new frequencies and levels. Nothing else is synthesized: with no edit
   the output is the input sample for sample, and what the carriers do not describe (the strike's
   noise, the room) stays where it was. The edit fades out over 10 ms at the end of the range, so
   the sound after it goes on without a step.

At most 20 seconds from the strike are measured, mono or stereo; both channels of a stereo file
are edited alike.

## Commands

All take the clip's address as the other `clip.*` commands do.

| Command | What it does |
|---|---|
| `clip.findNotes { start, end, keys? }` | Starts a search of the range (seconds in the clip's file, at least 0.1 apart, at most 20 searched) on a worker. `keys` (0 to 127, at most 16, none twice) says which notes sound, when that is known; without it the notes are found. It changes nothing. One search runs at a time. |
| `clip.noteSearch` | Reads how the search stands (`none`, `running`, `ready`, `failed`, `cancelled`), its progress and the keys it found. |
| `clip.cancelNoteSearch` | Stops the search, or drops what it found and nobody took. |
| `clip.takeNotes` | Puts the found notes on the clip, one undo step. Notes the clip already had on the same chord keep their edits. |
| `clip.setNote { key, semitones?, gain? }` | Moves the note found on `key` by `semitones` (−24 to 24, fractions allowed) from where it sounds in the file, or sets its `gain` (0 to 4; 0 is silent, 1 as in the file). One undo step. |
| `clip.clearNotes` | Forgets the clip's notes and plays its file as it was. One undo step. |

A search ends as cancelled when the clip's content or its audio is gone. A clip that plays one
stream of a file with several is refused, as is a clip without audio.

## What is kept

- **On the clip's content**, the `suhina/note_edits` extension: the file the notes were found in
  (as the audio region named it, and its absolute path), the chord's range in it in seconds, and
  for each note its key, its `f0` and inharmonicity, how loud it starts, how long it sounds, and
  its edit (semitones and gain). Clips that play the same content share the notes. A project file
  holds it from version 25 ([format](suhina-format.md) › Versions). Data that does not read
  whole (another version, more than 16 notes, a value out of range) is treated as no notes.
- **The edited sound** is a 32-bit float stereo WAV file in the folder `Note edits` next to the
  project file, named after the clip's content (`<name> notes.wav`), and the content's audio region names that file.
  With no note edited the region names the file the notes were found in. Every edit writes a new
  file, so undo finds the one before it. A project that is not saved yet has no folder to write
  to: the notes are found and taken, and the first edit asks for the project to be saved.

## In the audio editor

The Notes tab of the audio editor shows the notes and edits them
([audio editor](ui-audio-editor.md) › The Notes tab).

## Limits

- One chord a clip, struck once at the start of the range. A second search in another place
  replaces the first chord's notes.
- A note an octave or a fifth from another shares many partials with it, and moving or silencing
  it leaves more of it behind, or takes more of the other, than for a third.
- The strike's noise is not part of any note: it stays where it was, at the pitch it had.
- Finding the notes without `keys` is as good as the modal fit's own guess; a low note is
  sometimes missed and an octave above a note is sometimes found with it.
- A note's start and length cannot be changed.
- After a project is opened again, the first edit measures the chord again inside the command.
- The path of the file the notes were found in is not rewritten when the project is saved to
  another folder: the edited file still plays, and a further edit needs the file where it was.
- The files in `Note edits` that no clip plays any more are not removed.

## Sources

Own design, from published research. No other program was observed, and no code or values are
taken from another project.

- Y. Pantazis, O. Rosec and Y. Stylianou, "On the properties of a time-varying quasi-harmonic
  model of speech", Interspeech 2008: the carrier with a complex amplitude and a slope, solved
  by least squares, and the frequency correction read from the slope.
- A. Klapuri, "Multiple fundamental frequency estimation based on harmonicity and spectral
  smoothness", IEEE Transactions on Speech and Audio Processing 11 (6), 2003: sharing a partial
  between notes by the levels of each note's neighbouring partials.
- H. Fletcher, "Normal vibration frequencies of a stiff piano string", Journal of the Acoustical
  Society of America 36 (1), 1964: the stiff string's partial frequencies.
