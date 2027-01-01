---
description: The built-in Uni8 instrument - an eight-voice dual-oscillator analog-style polysynth with PWM, sub oscillator, noise, multi-mode filter, filter and amplitude envelopes, LFO routing, Poly/Mono/Unison voice modes, unison spread and gain compensation, expression routing and its compact panel
read_when: Uni8, uni8, polysynth, dual oscillator, pulse width modulation, sub oscillator, unison spread, unison gain compensation, voice stealing, mono legato, aftertouch sensitivity, synth panel
type: spec
status: current
last_verified: 2027-01-01
covers:
  - devices/uni8/**
  - crates/dsp/src/oscillator.rs
  - crates/dsp/src/envelope/adsr.rs
  - crates/dsp/src/synth_filter.rs
  - crates/dsp/src/lfo.rs
---

# Uni8

Uni8 is Suhina's built-in eight-voice analog-style polysynthesizer (`devices/uni8`,
`suhina-device-uni8`). It is an original clean-room design built from general subtractive
synthesis practice and Suhina's own tests; its curves, routing ranges, wording and panel layout
are Suhina's own.

## Signal path and voice architecture

Uni8 has eight fixed voice slots. Each voice runs two band-limited main oscillators (Saw,
Triangle and Pulse with pulse-width modulation), a square or triangle sub oscillator one octave
below the played note, a deterministic white-noise generator, a resonant multi-mode filter, a
filter ADSR and an amplitude ADSR, then velocity and aftertouch scaling, master Volume and
equal-power pan. Accent or expression controls apply per sample. The implementation is
per-sample throughout, so the output does not depend on how the host splits a stream into
blocks, and every audio-path operation is allocation-free and lock-free.

The output is summed across active voices, scaled by the smoothed Unison compensation gain and
passed through a soft limiter that is transparent below 0.8 and asymptotically bounded by 1.0.

## Oscillators, sub oscillator and noise

Osc 1 and Osc 2 each have a Wave choice (Saw, Triangle, Pulse), Coarse tuning in semitones
(-24 to +24), Fine tuning in cents (-100 to +100), Pulse Width (0 to 100%, used only by the
Pulse wave; the duty cycle is clamped to 5..95%) and a mixer Level in decibels (-70.6 to +6 dB,
where -70 dB and below is silent). Saw and Pulse edges use PolyBLEP anti-aliasing from
`suhina_dsp::oscillator`; the pulse uses a shared band-limited pulse primitive with an arbitrary
duty cycle. The default patch is Osc 1 Saw at -3 dB, Osc 2 Pulse at -6 dB with +7 cents fine
tuning, and the sub oscillator square at -9 dB.

The sub oscillator is fixed one octave below the played note (`pitch - 12`) with a Square or
Triangle wave and its own level. Noise is white and deterministic per voice slot and reset, with
its own level; the default level is minimum (silence).

## Filter and envelopes

The filter is the shared nonlinear state-variable design from `suhina_dsp::synth_filter` with
three modes: Low-pass (default), Band-pass and High-pass. Its controls are Cutoff (20 Hz to
20 kHz, logarithmic, default 1.8 kHz), Resonance (0 to 100%, default 20%), Key Track (0 to 200%,
default 50%, moving cutoff one octave per octave around middle C at 100%) and Env Amount (-100% to
+100%, default +45%, full amount moving cutoff +/-6 octaves). Velocity adds up to +3 octaves at
full Velocity > Filter sensitivity, aftertouch adds up to +3 octaves at full Aftertouch >
Filter sensitivity and the LFO adds its Filter depth in octaves.

Two per-sample exponential ADSR envelopes from `suhina_dsp::envelope::Adsr` shape the sound:

- **Filter Env:** Attack (0.5 ms to 20 s, default 5 ms), Decay (default 400 ms), Sustain
  (default 35%) and Release (default 350 ms).
- **Amp Env:** the same ranges, defaulting to 5 ms attack, 500 ms decay, 75% sustain and 350 ms
  release.

Both envelopes start and end at zero and release smoothly. A retriggered or stolen voice restarts
its envelopes from their current level, keeping oscillator phase and filter memory, so voice
stealing does not click.

## LFO and modulation

One LFO with five waveforms (Sine, Triangle, Saw, Square and Sample & Hold) modulates Pitch,
Filter Cutoff and PWM simultaneously through three bipolar depth controls:

- **To Pitch:** -100% to +100% depth, reaching +/-12 semitones at full depth (default 0%).
- **To Filter:** -100% to +100% depth, reaching +/-4 octaves at full depth (default 0%).
- **To PWM:** -100% to +100% depth, offsetting pulse width by up to +/-0.45 duty (default 0%).

The LFO is either free-running (Rate 0.02 to 40 Hz, default 5 Hz) or tempo-synced with a Sync
switch and one of six divisions (1 Bar, 1/2, 1/4, 1/8, 1/16, 1/32; default 1/8). Synced mode
follows the song beat position when the transport is playing and keeps running at the current
tempo when stopped. The device-level LFO phase does not reset on notes, giving every voice the
same modulation.

## Pitch and expression

Glide (0 to 2 s, default 0) adds portamento in Mono and Unison (including Mono legato overlaps
and note-priority returns); Poly notes start in tune. Pitch Bend follows channel pitch bend with
a Pitch Bend Range of 0 to 12 semitones (default 2), smoothed to avoid zipper noise.

Four expression controls route performance to the sound, all 0 to 100%:

- **Vel > Amp** (default 40%): amplitude scales from full at zero sensitivity to velocity
  scaling at 100%.
- **Vel > Filter** (default 25%): up to +3 octaves of cutoff at full velocity and 100%.
- **Aftertouch > Amp** (default 30%): adds up to +6 dB at full channel pressure and 100%.
- **Aftertouch > Filter** (default 50%): up to +3 octaves of cutoff at full pressure and 100%.

Channel pressure (aftertouch) is smoothed with the pitch bend; the expression sensitivity
parameters and continuous patch controls are smoothed with a 6 ms ramp. Velocity changes on an
active voice retrigger or Mono legato retune ramp over 6 ms, while a fresh voice starts at its
note's velocity.

## Voice modes and MIDI

The Voice Mode choice selects the allocation:

- **Poly** (default): one voice per note. A new note takes the first inactive slot; when all
  eight voices are active, it steals the oldest note (smallest start sequence, lowest slot on a
  tie).
- **Mono**: one note with last-note priority. Overlapping notes with Legato on retune the held
  voice without retriggering the envelopes (gliding when Glide is above zero); releasing the top
  note returns to the previous held note the same way. With Legato off, a new note retriggers
  the envelopes from their current level. Legato is effective only in Mono.
- **Unison**: all eight voices stack on the played note. Unison Spread (0 to 100%, default 50%)
  shapes both detune and stereo pan width through the curve `pow(spread, 1.4)`: at 0% every
  layer is centered, in tune and starts at phase zero; at 100% pan spans hard left to hard right
  and detune spans +/-30 cents. Entering Unison attenuates the output by -8 dB (linear gain
  0.398107...) and leaving it restores unity gain in Poly and Mono; the compensation gain moves
  on a 12 ms linear ramp so mode changes do not click.

CC 64 (sustain pedal, down at 0.5 and above) holds released notes until the pedal is lifted.
CC 123 and `NoteEvent::AllNotesOff` release all held notes and clear the pedal and Mono stack;
CC 120 silences all voices immediately. Note-on with velocity 0 acts as note-off. Invalid keys,
non-finite events and out-of-range controller, bend and pressure values are ignored or clamped.
`reset` clears voices, filters, envelopes, the Mono stack, pedal state, smoothers and LFO phase
and allocates nothing.

## Panel

The panel is built in Rust with the device SDK (`devices/uni8/src/panel.rs`) as one 1080 by 168
px row using Suhina theme tokens for its flat sections, headings, separators and accent states.
From left to right it has:

- **OSC / MIX:** a live `OscillatorMixScope` display following both main oscillators' wave,
  pulse width, coarse and fine tuning and level, the sub oscillator's wave and level an octave
  down, and noise, then lit waveform selectors for Osc 1, Osc 2 and Sub, and ten ringed dials
  (coarse, fine, pulse width and level for each oscillator, plus sub and noise levels).
- **FILTER / FILTER ENV:** lit Low-pass, Band-pass and High-pass mode buttons, two filter dials
  (Cutoff and Resonance) and four filter-envelope dials; key tracking and envelope depth are in
  the routing table.
- **LFO:** waveform menu, Sync switch, free-running Rate dial and synced-rate menu. The Rate
  dial is dimmed while Sync is on, and the synced-rate menu is shown only while Sync is on.
- **MODULATORS | MIDI:** two page tabs (host-owned page 0 = Modulators, page 1 = MIDI) above a
  routing table of Suhina's own wording and layout. The Modulators page has LFO and Filter env
  source columns and three target rows: Cutoff (LFO and filter-envelope depth), Pitch (LFO
  depth) and Pulse width (LFO depth). The MIDI page has Key, Velocity and Aftertouch columns and
  two target rows: Cutoff (key tracking up to 200%, velocity and aftertouch sensitivity) and
  Volume (velocity and aftertouch sensitivity). Every supported cell is a vertical drag field
  bound to its parameter and shows a percentage; other cells show a dash. The LFO,
  filter-envelope, key-tracking and expression amounts are edited here instead of duplicating
  dials in the other sections.
- **AMP ENV:** the four amplitude-envelope dials in a two-by-two block.
- **VOICE:** voice-mode menu, Legato switch, Unison Spread, Volume, Glide and Bend.
  **Unison Spread is dimmed whenever Voice Mode is Poly or Mono** (`active_when` on Voice Mode =
  Unison, reason "Unison mode only") and remains editable so a value can be prepared; Legato is
  dimmed outside Mono for the same reason.
