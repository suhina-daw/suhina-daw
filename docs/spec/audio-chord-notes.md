---
description: Experimental. The notes of the struck chords in an audio clip found, each strike a chord of its own, shown on key rows in the audio editor and moved, made shorter or silenced one by one in place; the method, its commands, what the project keeps and its limits
read_when: chord notes, notes in audio, edit a note of a chord, move one note of a recorded chord, mute a note in audio, shorten a note in audio, the chords of a loop, strikes, clip.findNotes, clip.takeNotes, clip.setNote, clip.clearNotes, note search, Notes tab, note_edits, Note edits folder, quasi-harmonic model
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

**Experimental.** An audio clip that holds struck chords (a piano or a guitar chord left to ring,
or a loop of several) can have the notes of each chord found and each of them moved to another
pitch, made louder or quieter, let go earlier, or silenced, while the rest of the recording stays
as it is. Every strike is a chord of its own, from where it is struck to the next strike. The
clip plays the changed sound from a file of its own; the file the notes were found in is never
changed, and every edit starts from it again.

The analysis follows [ADR 0045](../decisions/0045-instrument-sample-analysis.md): the method is
in `instrument-analysis`, which owns no files, jobs or projects, and the session owns the search,
its cancellation and the commands.

## Method

A chord's partials are measured on the recording itself, and an edit replaces only the edited
note's partials.

1. **The first strike.** The search starts at the first frame louder than 5 % of the loudest in
   the range it is given, less 2 ms, so the range may begin a little before the chord.
2. **The later strikes.** A range searched without keys is split where something is struck over
   sound that still rings. In hops of 5 ms the energy of the sound's change from one sample to
   the next is taken (a ringing string has little of it, an attack much). A strike is where its
   mean over the next 20 ms is at least 4 times its mean over the 60 ms before, and at least a
   hundredth of the loudest such stretch in the range; it lies at the first of those hops that
   reaches a quarter of their loudest. Strikes closer than 0.12 s to the one before count as the
   same. Each chord is the stretch from 2 ms before its strike to the next chord's start, the
   last to the end of the range; a stretch shorter than a tenth of a second is no chord.
3. **The notes struck.** The notes of a chord are those whose partials rise at its strike. The
   spectrum of the first 0.37 s from the strike (less in a shorter chord; a four-term
   Blackman-Harris window, so no side lobe passes for a partial) is compared with that of the
   same stretch before it. A peak between 27 Hz and 10 kHz counts as a partial when at least
   15 % of its level after the strike is new and it stands within 40 dB of the strongest such
   partial; the 200 strongest are split into notes as the modal fit splits its modes
   ([fitting](instrument-modal-fitting.md) › Splitting a chord into notes). A note that only
   rings on from the chord before has no partial that rises, so it is no note of this chord.
   Where nothing rises (a range that starts inside a ringing chord), the notes are the ones the
   modal fit tells apart.
4. **The partials.** The modal fit names the chord's partials. Each note is a stiff string's
   series, partial `k` at `k · f0 · √(1 + B·k²)` (`B` the string's inharmonicity); a note given
   by its key takes the `f0` and `B` that fit the measured partials best. A partial the series
   predicts and the fit did not find is added.
5. **The carriers.** From the strike on, in overlapping frames, every partial is a carrier at its
   frequency with a complex amplitude and a slope, and all the carriers of a frame are solved
   together by least squares (the quasi-harmonic model). The slope corrects each carrier's
   frequency. Low partials are measured in long frames (0.372 s under 1 kHz), which tell the
   partials of notes a third apart from each other; higher ones in shorter frames (0.186 s, 0.093
   s, 0.046 s over 4 kHz), which follow their fast decay. The first frame's window rises in 2 ms
   and stays up, so the strike's first moments weigh as much as what follows.
6. **Shared partials.** A partial two notes have at the same frequency (an octave's, a fifth's) is
   split between them by what each note's neighbouring partials lead one to expect of it
   (spectral smoothness).
7. **The edit.** The output is the input, less the edited note's carriers as measured, plus the
   same carriers at their new frequencies and levels. Nothing else is synthesized: with no edit
   the output is the input sample for sample, and what the carriers do not describe (the strike's
   noise, the room) stays where it was. The edit fades out over 10 ms at the end of the chord, so
   the sound after it goes on without a step.
8. **A note let go early.** A note given a length sounds for that long from the strike and is
   silent after it: its carriers, moved or not, are multiplied by a half cosine that falls from
   one to nothing over the last 0.15 s before the length's end (over the whole length when that
   is shorter).

At most 20 seconds from a strike are measured, mono or stereo; both channels of a stereo file
are edited alike. The chords of a clip are edited one after the other, each in its own stretch.

## Commands

All take the clip's address as the other `clip.*` commands do.

| Command | What it does |
|---|---|
| `clip.findNotes { start, end, keys? }` | Starts a search of the range (seconds in the clip's file, at least 0.1 apart) on a worker. Without `keys` the range (at most 120 seconds of it) is split into chords at its strikes, at most 32, and the notes of each are found. `keys` (0 to 127, at most 16, none twice) says which notes sound in the range, which is then one chord (at most 20 seconds of it). It changes nothing. One search runs at a time. |
| `clip.noteSearch` | Reads how the search stands (`none`, `running`, `ready`, `failed`, `cancelled`), its progress and, when ready, the `chords` it found: each its `start` and `end` in seconds and its `keys`. |
| `clip.cancelNoteSearch` | Stops the search, or drops what it found and nobody took. |
| `clip.takeNotes` | Puts the found chords on the clip, one undo step. The clip's chords in the searched range give way to them; a note on the same key of a chord with the same start keeps its edit. A clip holds at most 32 chords. |
| `clip.setNote { chord?, key, semitones?, gain?, length? }` | Edits the note found on `key` in the clip's chord number `chord` (from 0 in the order they are struck; 0 when left out): moves it by `semitones` (−24 to 24, fractions allowed) from where it sounds in the file, sets its `gain` (0 to 4; 0 is silent, 1 as in the file), or lets it go after `length` seconds from the strike (at least 0.02; the length it was found with, or more, gives it back whole). One undo step. |
| `clip.clearNotes { chord? }` | Forgets the clip's notes and plays its file as it was; with `chord`, forgets that chord alone. One undo step. |

A search ends as cancelled when the clip's content or its audio is gone. A clip that plays one
stream of a file with several is refused, as is a clip without audio.

## What is kept

- **On the clip's content**, the `suhina/note_edits` extension: the file the notes were found in
  (as the audio region named it, and its absolute path) and its chords in the order they are
  struck: each chord's range in the file in seconds, and for each of its notes its key, its `f0`
  and inharmonicity, how loud it starts, how long it sounds, and its edit (semitones, gain and
  the length it is let go after, when it has one). Clips that play the same content share the
  notes. A project file holds it from version 26 ([format](suhina-format.md) › Versions). Data
  that does not read whole (another version, no chord or more than 32, chords that overlap or
  are out of order, more than 16 notes in one, a key twice, a value out of range, more than
  64 KiB) is treated as no notes.
- **The edited sound** is a 32-bit float stereo WAV file in the folder `Note edits` next to the
  project file, named after the clip's content (`<name> notes.wav`), and the content's audio region names that file.
  With no note edited the region names the file the notes were found in. Every edit writes a new
  file, so undo finds the one before it. A project that is not saved yet has no folder to write
  to: the notes are found and taken, and the first edit asks for the project to be saved.

## In the audio editor

The Notes tab of the audio editor shows the notes and edits them
([audio editor](ui-audio-editor.md) › The Notes tab).

## Limits

- A strike is found where the sound changes fast: a soft strike under a loud chord that still
  rings can be missed, and the two are then one chord. Selecting the stretch and searching it
  alone finds it.
- A note that still rings when the next chord is struck is edited up to that strike and goes on
  unedited from there.
- A note struck again while it still rings as loud can be missed among the next chord's notes
  (its new sound may meet the old in opposite phase), and two ringing partials close enough to
  beat can pass for a note that is not there. A double-click on a row adds the missing note, and
  a note's menu takes one away.
- A note an octave or a fifth from another shares many partials with it, and moving or silencing
  it leaves more of it behind, or takes more of the other, than for a third.
- The strike's noise is not part of any note: it stays where it was, at the pitch it had.
- Finding the notes without `keys` is a guess: a low note is sometimes missed and an octave above
  a note is sometimes found with it.
- A note's start cannot be changed, and a note cannot be made longer than it was found.
- A note let go early is faded, not damped: what the room and the other strings took of it
  before rings on.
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
- J. P. Bello, L. Daudet, S. Abdallah, C. Duxbury, M. Davies and M. B. Sandler, "A tutorial on
  onset detection in music signals", IEEE Transactions on Speech and Audio Processing 13 (5),
  2005: finding a strike from the rise of an energy that weighs high frequencies, and from the
  difference of two spectra. The measures and thresholds here are Suhina's own.
- F. J. Harris, "On the use of windows for harmonic analysis with the discrete Fourier
  transform", Proceedings of the IEEE 66 (1), 1978: the four-term Blackman-Harris window.
