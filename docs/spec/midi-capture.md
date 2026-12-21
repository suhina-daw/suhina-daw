---
description: MIDI capture from the Launchkey MK4's Capture button: the rolling buffer of what the MIDI inputs played, the clip.capture command, which slot the clip goes in, how long it is and how the notes keep their timing, what is not captured yet, and the button's light
read_when: capture, MIDI capture, Capture MIDI, clip.capture, capture_notes, Launchkey Capture, captured clip, play without recording, retroactive recording
type: spec
status: current
last_verified: 2026-12-20
covers:
  - crates/session/src/capture.rs
  - crates/session/src/capture_tests.rs
  - crates/session/src/midi.rs
  - crates/session/src/projects.rs
  - crates/session/src/commands/clip.rs
  - crates/session/tests/capture.rs
  - packs/launchkey-61-mk4/script.lua
  - crates/lua-runner/tests/launchkey_61_mk4.rs
---

# MIDI capture

Suhina keeps what the MIDI inputs just played, so a phrase played without recording can become
a clip afterwards. The Launchkey 61 MK4's Capture MIDI button runs it.

## The buffer

The MIDI layer hands every open input port's notes to the active project's engine
([ADR 0017](../decisions/0017-inputs-and-latency.md)); the same path keeps a copy in the active
project's capture buffer (`crates/session/src/capture.rs`):

- a key down and up become one note, with the velocity and the live-clock times it was played
  at; while a drum kit's pad controller bank sync maps a controller note to the visible bank, the
  captured note is the mapped key the engine played, and a bank-change release closes it;
- the buffer of each project is filled only while that project is active, and a taken buffer is
  empty again;
- when another project takes the MIDI input, the old project's held keys are finished at that
  moment and its pedals are cleared; completed notes stay, so a key held across the switch is not
  stretched through the time away and a pedal let go in the other project does not hold it;
- at most 4096 completed notes and 2048 held keys are kept, and a note older than four minutes
  is forgotten, so a long session cannot grow it; four minutes cover the last eight bars at
  20 BPM in 8/4 (192 seconds);
- a key released while its source's sustain pedal is down lasts until the pedal comes up (or
  the key is pressed again, or an all-notes-off arrives), and the pedal is kept per source;
- an MPE input's per-note occurrences are not read by the buffer, and pitch bend and aftertouch
  are not captured.

A port a surface program claims is opened raw for that program and does not feed the buffer
(ADR 0019 › 10): the Launchkey's DAW port and pads are the surface's, while its keyboard plays
on the performance port, which stays with Suhina.

## `clip.capture`

`clip.capture` takes no parameters. It runs on one project and:

1. requires the selected Launcher slot to be empty and its track to play notes; a filled slot,
   an audio track or no slot is an error, and the buffer is left as it was;
2. takes the buffer, and keeps the notes that started in the last **eight bars** at the project's
   tempo — a note held from before the window is left out;
3. places the first kept note at beat 0 and keeps every other note's distance from it; the note
   lengths are kept and a note shorter than a 64th is lengthened to one;
4. rounds the clip's length up to whole bars of the time signature at the project's start, with
   at least one bar;
5. makes the clip in that slot, adds the notes in one edit, and selects the clip. One undo
   removes the clip and its notes together.

The command's result names the track, the scene, the clip, its length and the note count. A
failed capture (no slot, a filled slot, a track that is not MIDI or is frozen, no notes in the
window) changes nothing: it checks those cases before taking the buffer, and a later failure
puts the take back. The buffer counts as `capture_notes` in `project.info`; a successful take
empties it. `project.info` also
reports the keys of the last chord played (`last_keys`, lowest first) and the live-clock time of
its newest press (`last_key_at`), which a surface's sequencer uses to key a new step; they stay
after a take, as the memory of what was played last rather than notes waiting.

The notes are not quantized: they sit where they were played. `note.quantize` (Ctrl+U in the
piano roll, or `pianoRoll.quantize`) snaps them afterward when wanted.

## The Launchkey's button

The Launchkey 61 MK4 reports Capture MIDI as CC 74 on its button channel. The script sends
`clip.capture` on a press, and lights the button while `project.info` reports notes waiting.
Quantise is still left dark.

## Not yet

- MPE occurrences, pitch bend and aftertouch in the captured notes.
- A chosen window or a capture longer than eight bars.
- A window start, quantization or scale chosen at capture time.
