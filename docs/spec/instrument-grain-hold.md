---
description: Hold style Recording of the Instrument's Continue playback - a held note carried past its recording by grains of its own held part, each partial's level and stereo phase and the bow or breath noise taken together from the same moments, chosen so the pitch curve and the vibrato run on
read_when: grain hold, hold style, held note from the recording's own material, matched grains, partial level paths, vibrato kept, stereo kept, residual noise, continuing a cello note, sustain beyond the sample
type: spec
status: planned
last_verified: 2026-12-28
covers:
  - crates/dsp/src/grain_hold.rs
  - crates/dsp/src/grain_hold/**
  - crates/instrument-analysis/src/grain_hold.rs
  - crates/instrument-analysis/src/grain_hold_tests.rs
---

# A held note from its own grains

The [held-note continuation](instrument-held-continuation.md) carries a held note on with a
stochastic model: new material with the statistics of the held part. This document carries it on
with **the held part's own material**, cut into short grains and put back together. Every
partial's level, its stereo phase, the pitch and the noise between the partials are taken from
the same moments of the recording, so the bow's level paths, the recording's vibrato and its
stereo image are the recording's own. What is new is the order: each next grain is chosen where
the pitch curve runs on from the one before, among the places where the vibrato is alive.

It is the second **hold style** of the Instrument's Continue playback, beside the model: Hold
style Model plays the continuation, Hold style Recording plays the grains. Both come from the
same Fit hold, use the same join `J` and the same release splice, and are stored together.

Listened to as an offline prototype on eight recordings (cellos, a violin, flutes, a duduk), it
was approved by ear; in a mono A/B with the continuation's prototype both sounded equally good,
and the grains keep the recording's stereo and vibrato.

## What is analyzed

The analysis runs in the same fit as the continuation (`instrument.fitContinuation`), on what that
fit has already measured: the refined pitch track `f0(t)` and its phase `phi(t) = 2 pi integral
f0` from the mid, every harmonic `h = 1..H` demodulated on `phi` (`a_h`, the mid's, and `s_h`,
the side's, both `2 LP60(x exp(-j h phi))` decimated to the control rate `fr = sr / floor(sr /
300)`), the residual (the signal minus the resynthesized partials, the mid's and the side's) and
the mean pitch `f0m`. The **material** is the analyzed held region `[t0, t1]` (the loop region,
its last 4 s); the join `J` lies inside it.

Per channel the partial is `e_h = a_h + s_h` (left) and `a_h - s_h` (right); a mono recording,
or one whose channels are equal, has one channel, `e_h = a_h`. Over the material, per frame:

- **Level** per harmonic and channel, in dB: `20 log10 LP50(|e_h|)` (a third-order Butterworth
  low-pass at 50 Hz, run forward and backward), at least -127 dB.
- **Stereo phase** per harmonic and channel, for two channels: the angle of
  `e_h conj(a_h)`, the channel's phase off the mid. One phase reference for both channels keeps
  them comparable; each channel tracked on its own pitch broke the stereo in the prototype.
- **Cents**: the first harmonic's pitch, `1200 log2((f0 + w) / f0m)`, `w` the first harmonic's
  phase advance per frame (`arg(a_1[n] conj(a_1[n - 1])) fr / 2 pi`) low-passed at 40 Hz. The fit's
  track weighs eight harmonics and is smoothed to 12 Hz; on a cello the first harmonic swings
  wider in the vibrato (on one recording 10 cents against 7 standard deviation), and it is what the
  approved prototype played.
- **Feature**: the cents low-passed at 20 Hz (forward and backward), what grains are matched on.
- **Vibrato depth**: the magnitude of the analytic signal (FFT, negative frequencies dropped) of
  the cents band-passed at 3..10 Hz (low-passed at 10 Hz minus low-passed at 3 Hz, forward and
  backward). A frame is **eligible** as a grain's start when the mean depth over the grain from
  there is at least 0.7 of that mean's median over all starts. Without this the pitch match kept
  choosing flat stretches (a flat piece fits a flat end best) and the vibrato stopped for seconds.

And:

- **Start phase** per harmonic: its phase at `J`, `h phi(J) + arg a_h(J)` (`a_h` linearly
  interpolated between frames), so every partial continues the recording's phase at the join;
  and `phi(J)` itself.
- **Residual** per channel at the recording's rate: the mid's residual plus or minus the side's.

The residual is quiet (on a cello about -25..-39 dB under the partials) but heard: without it the
note lacks the bow noise.

## How it plays

With Sample playback Continue, a stored continuation with its grains and Hold style Recording, a
forward note plays the recording from Start up to `J`, and the grain hold takes over through the
continuation's 40 ms `sin^2` join crossfade. Its first grain starts at `J`, so the two sides of
the crossfade are the same moment of the recording. When less than a grain of material follows
`J`, the first grain is the eligible start whose feature over the 80 ms before it best matches
the recording's over the 80 ms before `J`. A note claims one of eight grain generators at
note-on, as a model note claims a model generator; a ninth note held at once holds in Sustain's
segments.

**Grains.** 250 ms grains every 170 ms, so neighbours overlap by an 80 ms crossfade. Time runs 1:1:
a grain reads the material at the speed it was recorded, whatever the note, so the vibrato keeps
its rate. Inside a crossfade (weight `w` rising linearly from 0 to 1) levels and cents mix
linearly, the stereo phasors mix and are normalized, and the residual mixes at `sqrt(1 - w)` and
`sqrt(w)` (equal power).

**Choosing the next grain.** Candidates are the eligible frames from which a whole grain fits in
the material (all frames, when none is eligible), and of those the ones whose mean total level
over a grain is within 2 dB of the median grain's (all of them, when that leaves fewer than
eight): the held part's first moments after the attack are louder or still rising, and a grain
from there is heard as the note starting again. The outgoing grain's own continuation over the
crossfade (its feature and its total level at the 24 or so frames it would have read next) is
compared with each candidate's first 80 ms by mean squared distance, a dB of level weighing as
much as two cents of pitch (`cents^2 + 4 dB^2`). A candidate within a hop of the start of one of
the last three grains is left out unless it is the natural continuation or nothing else is left:
matching the pitch alone kept choosing the same vibrato cycle again, heard as a loop. Of the eight
best candidates at least 50 ms apart, one is drawn with the note's seeded random generator. The
natural continuation is among them, so the material runs on where it can and moves where it
must; random grains without the match jumped like an LFO in the prototype.

**Synthesis.** The pitch is `f = f0m r b 2^(d c / 1200)`, `c` the assembled cents, `d` Vibrato
depth, `r` the key ratio and `b` what the pitch wheel, the LFO and the glide move the note by; the
phase `theta` is its integral from 0 at the join. Partial `k` of a channel is
`Re(10^(L/20) u exp(j (k theta + p_k)))`: `L` the assembled level, `u` the assembled
stereo phasor (1 for mono) and `p_k` the start phase. The sum of the partials and the assembled
residual is the channel. The generator works in control frames of `round(sr_out / 300)` samples:
at each frame's end it computes every partial's complex level and the phase, interpolates the
level linearly across the frame, rotates each partial by a constant step within the frame and
sets it exactly at the next frame's start, so the phase never drifts. The residual is read at
the material's sample positions, linearly interpolated. Mid and side go to the Instrument's
Width as the model's do. Vibrato depth moves from 1 to its value with a 0.6 s time constant, so a
note starts with the recording's own pitch at the join.

**Transposition.** A note `r` times the recording's pitch plays harmonic `k` at `k f0m r` with the
level path of the fractional harmonic `k r` (dB interpolated between its two neighbours) and the
stereo phase of the nearest, so formants and body resonances stay where they are, as the
continuation does. The start phase is harmonic `k`'s, as the recording resampled to the note has
it. The harmonic count is the smaller of `0.46 sr_out / (f0m r)` and `H / r`; a partial above
0.48 of the output rate at its frame's pitch is silent. The residual is not transposed.

**Release.** As the continuation's: the recording's own release, when it has one, splices in after
note-off, lined up with the grain hold's next 0.25 s. The generator then frees. Without a release
of its own the grains go on under the envelope's release.

**Determinism.** The grain choice uses a seed derived from the note; the generator produces a
control frame only when its output needs one, so a render is the same for every block split.
Nothing after note-on allocates: the candidates, their costs and the output ring are made with
the generator.

### Controls

| Control (`id`) | Range | Default | What it does |
|---|---|---|---|
| Hold style (`hold_style`) | Model, Recording | Model | Which hold Continue plays. Recording without stored grains plays the model. Applies to the next note. |

Width applies to the grains as to the model. Vibrato depth scales the assembled cents (0 is the
recording's mean pitch, 2 twice its vibrato). Vibrato rate and Hold morph do not apply to
Recording: its time runs as recorded, and it has no second recording to morph toward.

## How it is stored

The grains are their own encoding, stored on the Instrument as the extension
`instrument_hold_grains` beside `instrument_continuation`, at most 8 MiB, saved with the project
and part of the device's identity in the engine. `instrument.acceptContinuation` stores both
from the same fit; a stored continuation without grains plays Hold style Recording as Model.

The bytes: `SHMGRAN1`, version 1 (u16), the harmonic count `H` (u16, 1..160), the channel count
(u8, 1 or 2) and three zero bytes; little-endian `f32`: the recording's rate, `f0m`, `fr`, the
material's start and `J` (seconds from the recording's start), `phi(J)` (0..2 pi) and the
residual's two scales (the second 0 for mono); `u32` the frame count `N` (2..2000) and the
residual's sample count `M` (`N` frames' time at the recording's rate, within two frames); `f32`
per frame the cents and the feature; `u8` per frame the eligible flag (0 or 1); `f32` per
harmonic its start phase; `i16` levels, per channel, per harmonic, per frame, in 1/128 dB; for
two channels `i16` stereo phases in the same order, in units of `pi / 32767`; `i16` residual
samples per channel, times the channel's scale. The material is 0.3..4.5 s long and `J` lies in
it. Decoding accepts only canonical, in-bounds bytes; grains that do not decode play the model.
4 s of 160 stereo harmonics at 48 kHz is about 2.3 MB.

## Validation

Deterministic tests with self-authored signals: the encoding round trips and refuses hostile bytes
and values out of bounds; the analysis of a stereo tone with a 25-cent vibrato finds its levels,
its channels' phase offset and its vibrato, marks the flat part of a tone whose vibrato stops as
not eligible, and of equal channels keeps one; the generator continues a tone at its level within
1 dB, with its stereo phase, at the transposed pitch, keeps the vibrato's depth and rate (zero
crossings of a lone partial), renders the same for every block split and allocates nothing after
it is made; a matched grain is chosen where the pitch curve runs on. In the sample runtime Hold
style Recording plays past the recording's end within 3 dB of it and falls back to the model
without grains. Through the Instrument, Hold style is heard with a project's parameters set in
order after its stored state, and when the control is turned; loading another sample removes the
grains with the continuation, in one undo step.

## Not yet

The level match and the left-out recent grains were heard against a handover at the held part's
start, as the prototype's; the listener preferred the handover at the continuation's join with
them (2026-12-28). Two controls heard of but not tried: a noise amount (the
residual's gain) and level motion (0 freezing every partial's level at its mean, 1 as recorded:
a synth-like hold). Short held parts under 0.5 s give few candidates and are open, as for the
continuation.

## Sources

Public literature only; the method was found by listening to self-made prototypes.

- C. Roads, *Microsound*, MIT Press, 2001: granular synthesis, grains and their overlap.
- D. Schwarz, "Corpus-based concatenative synthesis", IEEE Signal Processing Magazine 24(2), 2007:
  choosing the next unit by how well it continues the last.
- X. Serra, *A System for Sound Analysis/Transformation/Synthesis based on a Deterministic plus
  Stochastic Decomposition*, PhD thesis, Stanford (CCRMA), 1989: partials plus a residual.
- J. A. Moorer, "The heterodyne filter as a tool for analysis of transient waveforms", Stanford
  AIM-208, 1973: demodulating each harmonic on a pitch track.
