---
name: core
description: How an agent works in Suhina so the result sounds like music - the working loop, the units, and how to read a pattern record
when: always, before writing any note
kind: guide
origin: shipped
---

# Working in Suhina

Read this once per session. Read `pop-form` next, then the guide of the genre you are asked for.

## The loop

1. **Look.** `project_inspect`, then `project.launcher` and `track.devices` for the tracks you
   will write on. Never assume a track, a device or a clip exists.
2. **Decide before writing.** Tempo, key and mode, the form (which sections, how many bars each)
   and the layers (drums, bass, chords, hook). Say the plan to the person in two lines.
3. **Set the frame.** The tempo, and `project.setDefaultScale` so every new MIDI clip carries the
   key.
4. **Write one layer at a time**, in this order: drums, bass, chords, hook. One `command_batch`
   per layer.
5. **Check the layer** before the next one (see *Checking*).
6. **Report.** Tell the person the key, the tempo, the progression as degrees and what each
   track holds.

Do not write every layer in one batch. A wrong octave or a clash is cheap to fix after one
layer and expensive after four.

## Units

- **Time is in beats.** One bar of 4/4 is 4 beats. A sixteenth is 0.25, an eighth 0.5.
- **Key 60 is C3 in Suhina.** Many sources call 60 "C4". Use key numbers, never note names with
  an octave, when you place notes.
- **Velocity is 1 to 127.** Never give every note the same velocity.

## Reading a pattern record

Pattern files hold one JSON record per line. Rhythms are written as steps:

- A string of 16 characters is one bar of 4/4 in sixteenths. Step `n` (from 0) starts at beat
  `n * 0.25` of the bar.
- `X` is an accented hit (velocity about 118), `x` a normal hit (about 100), `o` a ghost hit
  (about 62), `.` a rest.
- Move each velocity a few steps up or down so no two neighbours are equal.
- A record's `lanes` name sounds by role (`kick`, `clap`, `closed_hat`). Find the key each role
  plays on the track's instrument with `track.devices` before you write. When the project has
  one track per drum sound, write each lane on its own track.

Chords are written as degrees of the record's `mode`: upper case is a major triad, lower case a
minor one (`i VI III VII` in A minor is Am, F, C, G).

## Groove

- Swing is a setting, not moved notes: `clip.setSwing` or `transport.setSwing`. Leave the notes
  on the grid.
- `note.humanize` with a small amount (5 to 10 ms) on played parts such as chords and hooks. Not
  on the kick.
- A pattern repeats, and something small changes at the end of every 4 or 8 bars.

## Checking

After each layer:

1. `note.list` on the clip you wrote. Read what is there, not what you meant to write: the keys,
   the lowest and highest, the velocities.
2. Compare the keys with the clip's scale. `note.fitToScale` fixes a slip; a deliberate
   out-of-scale note stays, and you name it in your report.
3. Compare the registers with the genre guide. Two layers in the same octave fight.
4. When an audio output plays, `mixer.levels` shows whether a track is silent or clipping.
   Use `audio.analyze` for local measurements with playback stopped. Its transient times
   are relative to the measured range. For editing, read `clip.transients` and
   `clip.warpMarkers` on the source clip. Pass the clip id to `clip.splitAtTransients`
   only when the person wants cuts. It follows the clip's timing and loops.
5. Offer a render for the person to hear. Request `audio_listen` only when the person
   wants the client to receive audio and sharing is enabled. For what just played, use
   `audio_listen` with `{"recent":true,"seconds":4}`. It reads the active main output
   without starting another render. Add `"before":4` for the preceding four seconds
   after stopping. Up to 30 seconds are kept. If empty, ask for playback. Selecting
   a track, clip or arrangement time separately can reload plug-ins and render from
   the beginning of the song.

A check that passes does not mean the music is good. It means the obvious mistakes are gone.

## What not to do

- Do not copy the melody or a recognisable riff of an existing song. Progressions and genre
  habits are common language; melodies are not.
- Do not change notes the person wrote unless they asked.
