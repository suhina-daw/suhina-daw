---
description: Experimental. The notes of the struck chords in an audio clip found, each strike a chord of its own, shown on key rows in the audio editor and moved, made shorter or longer or silenced in place, one by one or several together, and notes added to a chord; the method, its commands, what the project keeps and its limits
read_when: chord notes, notes in audio, edit a note of a chord, move one note of a recorded chord, mute a note in audio, shorten a note in audio, lengthen a note in audio, add a note to a chord in audio, draw a note in audio, the chords of a loop, strikes, clip.findNotes, clip.takeNotes, clip.setNote, clip.setNotes, clip.addNote, clip.removeNote, clip.hearNote, clip.clearNotes, hear a note, audition, note search, Notes tab, note_edits, Note edits folder, quasi-harmonic model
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
pitch, made louder or quieter, let go earlier, made to ring longer, or silenced, while the rest
of the recording stays as it is. A note can be added to a chord as well: one of its found notes
played once more, at another pitch or a later time. Every strike is a chord of its own, from
where it is struck to the next strike. The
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
   same stretch before it. Each channel's spectrum is taken on its own and their powers are
   summed: two channels that cancel in a sum would pass for silence. A peak between 27 Hz and
   10 kHz counts as a partial when at least
   15 % of its level after the strike is new and it stands within 40 dB of the strongest such
   partial; the 200 strongest are split into notes as the modal fit splits its modes
   ([fitting](instrument-modal-fitting.md) › Splitting a chord into notes). A note that only
   rings on from the chord before has no partial that rises, so it is no note of this chord:
   it rings on into it (step 11). Where nothing rises (a range that starts inside a ringing chord), the notes are the ones the
   modal fit tells apart.
4. **The partials.** The modal fit names the chord's partials. Each note is a stiff string's
   series, partial `k` at `k · f0 · √(1 + B·k²)` (`B` the string's inharmonicity); a note given
   by its key takes the `f0` and `B` that fit the measured partials best. A partial the series
   predicts and the fit did not find is added. A chord too short for the fit to follow a decay
   in (under about 0.3 s, as chords strummed quickly are) has no modes: the peaks of its
   spectrum, found as in step 3 without the comparison, stand in for them.
5. **The carriers.** From the strike on, in overlapping frames, every partial is a carrier at its
   frequency with a complex amplitude and a slope, and all the carriers of a frame are solved
   together by least squares (the quasi-harmonic model). The slope corrects each carrier's
   frequency. Low partials are measured in long frames (0.372 s under 1 kHz), which tell the
   partials of notes a third apart from each other; higher ones in shorter frames (0.186 s, 0.093
   s, 0.046 s over 4 kHz), which follow their fast decay. The first frame's window rises in 2 ms
   and stays up, so the strike's first moments weigh as much as what follows. The last frame
   reaches past the chord's end: it is solved over the samples the chord has, under a window
   that falls to nothing in its last 2 ms, so what comes after counts neither as sound nor as
   silence.
6. **Shared partials.** A partial two notes have at the same frequency (an octave's, a fifth's) is
   split between them by what each note's neighbouring partials lead one to expect of it
   (spectral smoothness).
7. **The edit.** The output is the input, less the edited note's carriers as measured, plus the
   same carriers at their new frequencies and levels. Nothing else is synthesized: with no edit
   the output is the input sample for sample, and what the carriers do not describe (the strike's
   noise, the room) stays where it was. The edit fades out over 10 ms at the end of the chord, so
   the sound after it goes on without a step; the edit of a note that rings on into the next
   chord does not (step 11).
8. **A note let go early.** A note given a length sounds for that long from the strike and is
   silent after it: its carriers, moved or not, are multiplied by a half cosine that falls from
   one to nothing over the last 0.15 s before the length's end (over the whole length when that
   is shorter).
9. **A note made longer.** A note given a length above the time it was found to sound (the time
   until it is 40 dB under its level at the strike) decays more slowly. Its carriers are taken
   out as measured, and put back read at a moment that runs slower than the output: the first
   0.1 s (at most half of the time it was found to sound) as measured, so the strike keeps its
   shape, and the rest of the time it was found to sound spread evenly over the rest of the new
   length. Every carrier turns at its own frequency all the while, so the pitch stays; only the
   amplitudes and their slopes are read slower. The note may then sound past the end of what was
   measured, into the next chord, to the end of the file at most, and is let go at its new
   length as in step 8.
10. **An added note.** A note added to a chord is one of its found notes put into the sound once
    more as step 9 puts a note back: at its own frequencies times a ratio (`semitones`), at a
    gain, from a moment after the strike (`at`), as long as that note was found or for a length
    of its own. The note it is made from stays as it is, and a later edit of that note does not
    change the added one.
11. **A note that rings on.** A note that still sounds where its chord ends rings on into the
    chord after it, and from there into the next, until it has faded or its key is struck again.
    It rings on where the chords follow each other without a gap (at most 0.05 s between them)
    and the note was found to sound to within 0.03 s of the end of the chord before. In every
    chord it rings into it is measured as one more note beside the struck ones (16 together at
    most, the latest struck first), with the `f0` and `B` it was measured with where it was
    struck and loudest: its series is not fitted again where it has faded under other notes.
    An edit of the note is made in every chord it rings in. A moved carrier there turns on from
    the phase it had counted from the note's own strike, and the edit does not fade out at the
    end of a chord the note rings past, so the note goes through the strikes without a step.
    - **How long it sounds** is followed from chord to chord: in each, on the carriers the note
      has alone, from their mean level over the first 0.1 s (a strike reaches every carrier for
      a moment), until it is 40 dB under the level it was struck at. Its length is counted from
      its own strike and can be longer than its chord. A note that reaches a chord sounds at
      least 0.02 s in it.
    - **What rose with a strike is not a ringing note's.** Each carrier's level before the
      strike is measured as in step 5, in one frame that ends at the strike: twice as long as
      the band's frames, since nothing is struck in it, and no longer than the time since the
      latest of the ringing notes was struck. A ringing string only fades, so the ringing notes
      together hold no more of a carrier than stood there then, counting what stood within 1.5
      bins of that frame around it, which the frame cannot tell from it. What this takes from
      them goes to the carrier's struck notes by their shares, or to the struck note whose
      series lies nearest when none had a share. A frame shorter than half the band's says
      nothing, and the shares of step 6 stay.
    - **A length** is counted from the note's strike. Let go early, the note is let go in the
      chord that moment lies in and is silent in the chords after it. Made longer, it is
      slowed in the last chord it rings in (step 9).

Each edit covers the measured range from its strike for up to 20 seconds. The pitch fit may
start later or use only eight seconds. Its shorter span never shifts or trims the edit. The
level and duration use the mean power of the channels, so a note heard only on the right
can ring through the next strike. The chords of a clip are edited one after the other, each in its own stretch,
a note that rings on in every chord it rings in; what a note made longer or an added note sounds
past its chord's end is added over the chords after it.

## Commands

All take the clip's address as the other `clip.*` commands do.

| Command | What it does |
|---|---|
| `clip.findNotes { start, end, keys? }` | Starts a search of the range (seconds in the clip's file, at least 0.1 apart) on a worker. Without `keys` the range (at most 120 seconds of it) is split into chords at its strikes, at most 32, and the notes of each are found. `keys` (0 to 127, at most 16, none twice) says which notes sound in the range, which is then one chord (at most 20 seconds of it). It changes nothing. One search runs at a time. |
| `clip.noteSearch` | Reads how the search stands (`none`, `running`, `ready`, `failed`, `cancelled`), its progress and, when ready, the `chords` it found: each its `start` and `end` in seconds and its `keys`. |
| `clip.cancelNoteSearch` | Stops the search, or drops what it found and nobody took. |
| `clip.takeNotes` | Puts the found chords on the clip, one undo step. The clip's chords in the searched range give way to them; a note on the same key of a chord with the same start keeps its edit, and that chord's added notes stay while the note each is made from is still found. A clip holds at most 32 chords. |
| `clip.setNote { chord?, key \| added, semitones?, gain?, length?, at? }` | Edits one note of the clip's chord number `chord` (from 0 in the order they are struck; 0 when left out): the note found on `key`, or the added note with the index `added` (from 0 in the order they were added). Moves it by `semitones` (−24 to 24, fractions allowed) from where it sounds in the file, sets its `gain` (0 to 4; 0 is silent, 1 as in the file), or sets the `length` in seconds it sounds for (0.02 to 20; the length it was found with gives it back whole). `at` (0 to 20) moves an added note to that many seconds after the strike. One undo step. |
| `clip.setNotes { notes }` | Changes several notes as one undo step and one new file. `notes` is a list of changes, each `{ chord?, key \| added \| from, semitones?, gain?, length?, at?, remove? }`. One with `key` or `added` changes that note as `clip.setNote` does; `remove: true` takes an added note away. One with `from` adds a note as `clip.addNote` does, so a paste, a duplicate or a cut is one step. Each change names its note as it is before the command, and no note is named twice; several new notes may be made from the same found note. The settings are made first, then the removals, then the new notes, so a removal makes room in a full chord for a note added with it. Returns the new notes as `added`, a list of `{ chord, added }` in the order they were given. |
| `clip.addNote { chord?, from, semitones?, at?, gain?, length? }` | Adds a note to the chord: the note found on the key `from` played once more, `semitones` from it (0 when left out), from `at` seconds after the strike (0), at `gain` (1), for `length` seconds (as long as that note was found). Returns its index as `added`. A chord takes at most 16 added notes. One undo step. |
| `clip.removeNote { chord?, added }` | Takes the added note with that index away; those after it move down by one. One undo step. |
| `clip.hearNote { chord?, key, semitones?, gain? }` | Plays the note found on `key` alone through the preview, for at most 1.5 seconds: where it is now, or `semitones` (−24 to 24) from where it was found, at `gain` (0 to 4; 1 when left out). What a move there would be heard as. It changes nothing and is no undo step; like any preview it needs an audio output. |
| `clip.clearNotes { chord? }` | Forgets the clip's notes and plays its file as it was; with `chord`, forgets that chord alone. One undo step. |

Note searches share the two analysis workers with sample instruments. A canceled search keeps
its slot until the worker exits. Replacing the decoded source invalidates even a ready result.
If the search reaches a limit, its message says where it stopped. The next strike after chord
32 ends that chord and later material stays outside the replacement range.

A clip without audio or with one stream of a multistream file is refused. Turn off Reverse
before searching, editing or clearing. Reversing twice restores the edited recording and its
notes. Relinking the playing file to a replacement clears the old notes. Collecting copies
the original recording too and keeps the edits usable.

## What is kept

- **On the clip's content**, the `suhina/note_edits` extension: the file the notes were found in
  (as the audio region named it, and its absolute path) and its chords in the order they are
  struck: each chord's range in the file in seconds, and for each of its notes its key, its `f0`
  and inharmonicity, how loud it starts, how long it sounds from its chord's start, and its
  edit (semitones, gain and the length it sounds for, when it has one). A note that sounds for
  longer than its chord rings on into the chords after it (Method, step 11): nothing more is
  kept of that, and which notes ring into a chord is worked out from the chords as they are
  written; and for each note added to the chord the key of
  the note it is made from, its semitones from it, its gain, when it starts and its length, when
  it has one. Linked copies share the notes. An ordinary duplicate or a split placement keeps
  its own changes from its first edit, including taking or clearing notes. A counter records
  changes to the set of notes so the editor can discard a selection whose index now names a
  different note. A project file holds it from
  version 37 ([format](suhina-format.md) › Versions). Data that does not read whole (another
  version, no chord or more than 32, chords that overlap or are out of order, more than 16 notes
  or 16 added notes in one, a key twice, an added note made from a key the chord has no note on,
  a value out of range, more than 256 KiB) is treated as no notes.
- **The edited sound** is a 32-bit float WAV with the original channel count, in `Note edits` next to the
  project file, named after the clip's content (`<name> notes.wav`), and the content's audio region names that file.
  With no note edited the region names the file the notes were found in. Every edit writes a new
  file after validation and the frozen-track check. Only active renders stay decoded. Undo and
  redo load older renders from disk as needed. If a render is missing, the current sound and
  the history step stay in place. Save As writes active decoded renders to the new project's
  own `Note edits` folder. Use Collect and save to bring external originals along as well.
  A project that is not saved yet has no folder to write
  to: the notes are found and taken, and the first edit asks for the project to be saved.
- **While the project is open**, the session keeps what each single change to a note adds to
  the sound (step 7: the changes of two notes add up). A step that changes one note works out
  that note alone and adds the kept changes of the others, so a step takes as long with twenty
  notes edited as with one. About 64 MB of them are kept, the latest used the longest; they are
  not saved, and are worked out again when they are needed.

## In the audio editor

The Notes tab of the audio editor shows the notes and edits them
([audio editor](ui-audio-editor.md) › The Notes tab).

## Limits

- A strike is found where the sound changes fast: a soft strike under a loud chord that still
  rings can be missed, and the two are then one chord. Selecting the stretch and searching it
  alone finds it.
- A note rings on through the chords of its clip that follow each other without a gap. Past a
  stretch with no chord, or past the end of what was searched, it goes on unedited; a note let
  go later than its last chord ends is not let go at all.
- A ringing note's partial that lies on a struck note's is one carrier with it. How much of it
  rings on is known only as no more than stood there before the strike, so moving or silencing
  the ringing note can take a part of the struck note's partial with it, or leave a part of its
  own. The further the note has faded under what is struck, the less its edit is worth there.
- A note is heard alone (`clip.hearNote`) from its own chord only, so for no longer than to the
  next strike, and an added note is made from the found note as it is in its own chord.
- A soft note struck while a chord rings, with no hard strike of its own, is not found: it is
  taken for part of what rings.
- A note struck again while it still rings as loud can be missed among the next chord's notes
  (its new sound may meet the old in opposite phase), and two ringing partials close enough to
  beat can pass for a note that is not there. The rows' menu searches the chord again with the
  missing note, and a note's menu takes one away.
- A note an octave or a fifth from another shares many partials with it, and moving or silencing
  it leaves more of it behind, or takes more of the other, than for a third.
- The strike's noise is not part of any note: it stays where it was, at the pitch it had.
- A search without `keys` needs evidence of at least three partials, including the fundamental.
  It can miss a lone sine tone or assign upper notes to a lower note's harmonic series. A user
  can supply the keys to correct the list. That still leaves the problem of sharing overlapping
  partials when editing the sound.
- A found note's start cannot be changed.
- A note let go early is faded, not damped: what the room and the other strings took of it
  before rings on.
- A note made longer is its measured decay slowed down, not a string left to ring: a beat or a
  tremolo in it slows down with it, and where it was found to sound for a short time only, little
  is left to spread out. Made longer past its chord's end, it sounds over the same note where
  that still rings in the file after the next strike.
- An added note is a copy of a found one. It has that note's tone at every pitch (moved far, it
  sounds less like the instrument), no strike noise of its own, and where it starts after the
  strike it still begins with the found note's attack.
- After a project is opened again, the first edit of a note measures its chord again inside the
  command, and every chord the note rings in.
- Save As rewrites the original recording's relative path. The original must still be available
  for further edits. Collect and save copies it into the project.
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
  Following a note through the chords struck after it, and holding it to what stood before
  each strike, are Suhina's own.
- T. F. Quatieri and R. J. McAulay, "Speech transformations based on a sinusoidal representation",
  IEEE Transactions on Acoustics, Speech, and Signal Processing 34 (6), 1986: changing a sound's
  length by reading the measured amplitudes of its sinusoids at a slower moment while each keeps
  turning at its own frequency. Keeping the first moments unstretched and the times here are
  Suhina's own.
- H. Fletcher, "Normal vibration frequencies of a stiff piano string", Journal of the Acoustical
  Society of America 36 (1), 1964: the stiff string's partial frequencies.
- J. P. Bello, L. Daudet, S. Abdallah, C. Duxbury, M. Davies and M. B. Sandler, "A tutorial on
  onset detection in music signals", IEEE Transactions on Speech and Audio Processing 13 (5),
  2005: finding a strike from the rise of an energy that weighs high frequencies, and from the
  difference of two spectra. The measures and thresholds here are Suhina's own.
- F. J. Harris, "On the use of windows for harmonic analysis with the discrete Fourier
  transform", Proceedings of the IEEE 66 (1), 1978: the four-term Blackman-Harris window.
