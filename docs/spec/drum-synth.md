---
description: The built-in Drum Synth instrument - one-shot Kick, Snare, Hi-hat, Clap, Tom and Cymbal voices, their parameters and units, per-voice settings, choke groups, panel, DSP blocks and tests
read_when: Drum Synth, drum synth, synthesized drum, kick, snare, hi-hat, clap, tom, cymbal, choke group, one-shot drum voice
type: spec
status: current
last_verified: 2026-12-31
covers:
  - devices/drum-synth/**
  - crates/dsp/src/drum/**
---

# Drum Synth

Drum Synth (`devices/drum-synth`, `suhina-device-drum-synth`) is Suhina's built-in one-shot
synthesized drum instrument. One instance is one drum: the **Voice** choice picks **Kick**,
**Snare**, **Hi-hat**, **Clap**, **Tom** or **Cymbal**, and the panel shows that voice's
parameters. A hit sounds on any MIDI note at the note's velocity, one voice plays at a time, and
a new note restarts it. It is an original clean-room design from standard synthesis building
blocks (a swept sine oscillator, filtered white noise, an inharmonic square-oscillator bank and
exponential decay and burst envelopes); it is not an emulation of another product's device, and no
files, presets or measurements of another product are used.

## Sound and behaviour

- **One voice, one shot.** A note-on (velocity above 0, key 0 … 127, finite velocity) starts the
  chosen voice. A second note-on on any key stops the previous hit and starts the new one from
  its first sample; the MIDI key does not transpose the voice. Velocity from 0 to 1 scales the
  hit's amplitude linearly, and values above 1 are limited to 1. A note-off is ignored: the voice
  decays to silence on its own. Velocity 0, non-finite velocities and keys over 127 are ignored.
- **All notes off** (`AllNotesOff`, or controller 120 or 123) fades a sounding hit out over 2 ms
  and then stops it. `reset` clears the voice immediately, and a following note plays from a
  fresh state.
- **Decay** means an exponential fall of 60 dB from the trigger level in the decay time; the
  voice stops at -100 dB. The longest voice (Cymbal, 8 s decay) needs about 13.3 s to reach that
  floor, though it is inaudible long before. Each voice's silence ends its processing.
- **Deterministic.** Noise and oscillator phases start from fixed values on each hit, so the
  same note with the same parameters makes the same sound every time, and a hit is identical
  whichever key started it. The output is centered mono, the same sample on both sides.
- **Parameters.** Every voice keeps its own settings when another voice is chosen. **Volume** is
  shared by all voices: -70 dB (the bottom of the knob, exactly silence) to +6 dB, default 0 dB,
  gliding linearly over 5 ms so a fader move does not click. A parameter change lands on the
  next frame; **Bursts** is read when a hit starts and applies to the next hit. The voice,
  repeated note, and parameter changes are independent of the host's
  block size: all filtering, envelopes and sweeps advance per sample; filter and envelope
  coefficients are updated from the parameter values at the start of each block without
  clearing the sounding state. All voices run at every supported sample rate (8 kHz to 384 kHz)
  with times in seconds and frequencies in hertz.
- **Changing Voice** stops a hit of the old voice; the next note plays the new one.

## Parameters

Ids are stable (projects store values by id). Ranges, defaults and units are plain device units;
a continuous parameter marked logarithmic has a logarithmic knob travel.

| Id | Name | Group | Range | Default | Unit, scale |
|---|---|---|---|---|---|
| `voice` | Voice | | Kick, Snare, Hi-hat, Clap, Tom, Cymbal | Kick | choice |
| `volume` | Volume | | −70 dB (silence) … +6 dB | 0 dB | decibels, linear |
| `kick_pitch` | Pitch | Kick | 30 … 120 Hz | 55 Hz | hertz, logarithmic |
| `kick_sweep` | Pitch Sweep | Kick | 0 … 4 oct | 2 | octaves, linear |
| `kick_sweep_time` | Sweep Time | Kick | 1 … 200 ms | 40 ms | seconds, logarithmic |
| `kick_decay` | Decay | Kick | 20 ms … 2 s | 400 ms | seconds, logarithmic |
| `kick_click` | Click | Kick | 0 … 100 % | 30 % | percent, linear |
| `kick_drive` | Drive | Kick | 0 … 100 % | 20 % | percent, linear |
| `kick_tone` | Tone | Kick | 200 Hz … 20 kHz | 4 kHz | hertz, logarithmic |
| `snare_tune` | Tune | Snare | 100 … 400 Hz | 180 Hz | hertz, logarithmic |
| `snare_body_decay` | Body Decay | Snare | 10 … 500 ms | 120 ms | seconds, logarithmic |
| `snare_noise_level` | Noise Level | Snare | 0 … 100 % | 80 % | percent, linear |
| `snare_noise_decay` | Noise Decay | Snare | 10 ms … 1 s | 180 ms | seconds, logarithmic |
| `snare_noise_color` | Noise Color | Snare | 1 … 12 kHz | 3.5 kHz | hertz, logarithmic |
| `snare_balance` | Tone Balance | Snare | 0 … 100 % | 50 % | percent, linear |
| `hihat_tune` | Tune | Hi-hat | −24 … +24 st | 0 st | semitones, linear |
| `hihat_decay` | Decay | Hi-hat | 5 ms … 2 s | 80 ms | seconds, logarithmic |
| `hihat_bandpass` | Band-pass | Hi-hat | 3 … 16 kHz | 8 kHz | hertz, logarithmic |
| `hihat_highpass` | High-pass | Hi-hat | 1 … 12 kHz | 5 kHz | hertz, logarithmic |
| `hihat_noise` | Noise Mix | Hi-hat | 0 … 100 % | 40 % | percent, linear |
| `hihat_choke` | Choke Group | Hi-hat | Off, 1, 2, 3, 4 | Off | choice |
| `clap_bursts` | Bursts | Clap | 1 … 6 | 3 | none, integer |
| `clap_spacing` | Burst Spacing | Clap | 2 … 30 ms | 10 ms | seconds, logarithmic |
| `clap_tail` | Tail Decay | Clap | 20 ms … 1 s | 250 ms | seconds, logarithmic |
| `clap_bandpass` | Band-pass | Clap | 500 Hz … 5 kHz | 1.2 kHz | hertz, logarithmic |
| `clap_width` | Band-pass Width | Clap | 0.2 … 3 oct | 1 oct | octaves, linear |
| `tom_pitch` | Pitch | Tom | 50 … 400 Hz | 120 Hz | hertz, logarithmic |
| `tom_bend` | Pitch Bend | Tom | 0 … 2 oct | 0.7 | octaves, linear |
| `tom_bend_time` | Bend Time | Tom | 5 … 500 ms | 80 ms | seconds, logarithmic |
| `tom_decay` | Decay | Tom | 30 ms … 2 s | 500 ms | seconds, logarithmic |
| `tom_skin` | Skin Noise | Tom | 0 … 100 % | 25 % | percent, linear |
| `cymbal_tune` | Tune | Cymbal | −24 … +24 st | 0 st | semitones, linear |
| `cymbal_decay` | Decay | Cymbal | 100 ms … 8 s | 2.5 s | seconds, logarithmic |
| `cymbal_brightness` | Brightness | Cymbal | 1 … 12 kHz | 4 kHz | hertz, logarithmic |
| `cymbal_ring` | Ring Mod | Cymbal | 0 … 100 % | 40 % | percent, linear |
| `cymbal_noise` | Noise Mix | Cymbal | 0 … 100 % | 40 % | percent, linear |

All parameter values are clamped to their ranges: a non-finite value becomes the parameter's
default, a choice or integer is rounded, and an out-of-range value takes the nearest end.

## Voices

All frequency filters are 12 dB/octave state-variable sections from `dsp::svf` (`Q` 1/√2 when
not stated), the envelopes are `dsp::drum::DecayEnvelope` and `dsp::drum::BurstEnvelope`, white
noise is `dsp::drum::Noise`, the swept sine is `dsp::drum::SweepOsc` and the square bank is
`dsp::drum::MetalBank`. Envelope stages and gains use the parameter's value at that frame.

- **Kick.** A sine oscillator starts at `Pitch × 2^Pitch Sweep` and falls exponentially to
  `Pitch` over `Sweep Time`, multiplied by the Kick decay envelope. The **Click** transient is
  white noise through a 1.5 kHz high-pass with a 2.5 ms decay, added at the Click level. The sum
  goes through **Drive**: with `g = 1 + 8 × Drive`, `saturated = tanh(g·x) / tanh(g)` and
  `driven = x + Drive × (saturated − x)`, so Drive 0 is the dry hit and Drive 100 % is fully
  saturated; then through the **Tone** low-pass at `Tone`.
- **Snare.** A sine at `Tune` with the **Body Decay** envelope is the body. White noise through
  a band-pass at **Noise Color** (Q 0.8) with the **Noise Decay** envelope is the noise. The
  output is `body × (1 − Tone Balance) + noise × Tone Balance × Noise Level × 1.6`. Body and
  noise decay independently; the voice sounds while either is active.
- **Hi-hat.** Six band-limited square oscillators at the inharmonic ratios
  `1.0, 1.47, 2.09, 2.56, 3.17, 3.87` times `300 Hz × 2^(Tune/12)` are summed and scaled by 1/6.
  The **Noise Mix** crossfades that metallic bank with white noise
  (`bank × (1 − mix) + noise × mix`). The mix goes through the **Band-pass** filter (Q 0.8),
  then the **High-pass** filter, then the **Decay** envelope. The Choke Group does not change
  the timbre; see [Choke groups](#choke-groups).
- **Clap.** White noise goes through a band-pass at **Band-pass** whose Q follows the
  **Band-pass Width** `w` octaves: with `r = 2^w`, `Q = √r / (r − 1)` (a wider band has a lower
  Q). The **Burst Envelope** produces **Bursts** attacks at times `0, spacing, 2·spacing, …`,
  each resetting to full level and decaying 60 dB over one spacing; after the last burst the
  tail decays 60 dB over **Tail Decay**. Changing **Burst Spacing** while a hit sounds
  reschedules the remaining bursts against the new spacing from the last burst. The filtered
  noise is multiplied by the envelope and scaled by 1.8.
- **Tom.** A sine oscillator starts at `Pitch × 2^Pitch Bend` and falls exponentially to `Pitch`
  over `Bend Time`, multiplied by the **Decay** envelope. **Skin Noise** is white noise through
  a band-pass at `4 × Pitch` (limited to 200 Hz … 8 kHz, Q 0.8), added at `Skin Noise × 1.6`
  with the same envelope.
- **Cymbal.** The same six-oscillator bank at `260 Hz × 2^(Tune/12)` is multiplied by a ring
  modulator sine at `1.71` times the bank's base frequency, blended by **Ring Mod**:
  `dry × ((1 − Ring Mod) + Ring Mod × sin)`. **Noise Mix** crossfades the ring-modulated bank
  with white noise, then the **Brightness** high-pass and the **Decay** envelope shape it.

## Choke groups

The Hi-hat voice has a **Choke Group** choice: Off (0) or groups 1 to 4. Only a Hi-hat reports a
choke group; every other voice and all other devices report none.

- Within one Drum Synth instance a new note always restarts the single voice, so a hit cuts its
  own tail whether or not it is in a choke group.
- Across instances, a device group (including a **drum kit**) uses the group an instrument
  declares: a branch or pad with its own choke group (1 … 16, `pad.setChoke`) keeps that group,
  and when it is off the instrument's choke group applies. A note-on that plays a pad or branch
  in a group 1 … 16 sends an `AllNotesOff` at the same frame to every branch of that group
  before the note-on. Thus a closed Hi-hat on one Drum Synth stops an open Hi-hat on another
  Drum Synth in the same drum kit or device group whose Hi-hat Choke Group matches (for example
  both 1), while two hi-hats in groups 1 and 2 do not cut each other. Through a nested
  instrument group (a layered pad's `Layers` group), the first branch that declares a choke
  group supplies the pad's group. This is the same routing a drum kit pad's own choke group
  uses ([drum kit](drum-kit.md) › Routing and active pads).
- Choke groups work within a device group or drum kit. Separate tracks or separate groups do not
  choke each other; put the hats that must cut one another on pads of one drum kit (or branches of
  one group). A nested drum kit keeps its pads' choke groups to itself and declares none to the
  group that contains it, so wrapping a kit in a device group leaves its sound unchanged.
  `Device::choke_group` is the device API hook the group reads; it reads the live
  device value at the start of each block, so changing Voice or Choke Group, by a parameter edit
  or an automation lane, moves the device's group from the next block on.

## Panel

The compact panel (`devices/drum-synth/src/panel.rs`), 732 × 124 px, is built from
`suhina_device_sdk` controls and theme-aware drawings:

- Six **Voice** buttons across the top (`UiGesture::Set` on `voice`), drawn on for the current
  voice.
- The shared **Volume** dial at the left.
- The envelope display: a graphic with a device-display background, grid lines and the selected
  voice's decay as an exponential curve drawn by `Draw::Plot`. The horizontal axis is logarithmic
  in time across the decay parameter's full range, so the curve passes the -60 dB floor at the
  knob's position. Snare draws two curves (body decay in series 1, noise decay in series 2); Clap
  draws its tail decay; every other voice draws its decay.
- Up to seven dials for the selected voice, using the parameter's name, unit, format and
  logarithmic travel; the Hi-hat's sixth slot holds its **Choke Group** menu.
- Controls of the other voices stay in the layout behind `visible_when` (`voice == index`), so
  every parameter has one control and switching Voice shows that voice's stored settings. All
  parameters are in `hidden_parameters`, so the generated list under the canvas shows none of
  them twice.

The panel has no live readouts.

## DSP blocks

The shared blocks are in `crates/dsp/src/drum/` (`dsp::drum`) and are used by this device only
for now; each is reusable by other devices:

- `SweepOsc`: a sine oscillator with an exponential one-shot pitch fall from `base × 2^octaves`
  to `base` over a sweep time, or a plain sine at the base pitch with no sweep.
- `Noise`: deterministic xorshift white noise in `[-1, 1)`, reseedable and never stuck at zero.
- `MetalBank`: six band-limited square oscillators at `INHARMONIC_RATIOS`, summed and scaled,
  with a sine ring modulator at `RING_RATIO` blended by depth.
- `DecayEnvelope`: a retriggerable exponential decay reaching -60 dB in the configured time and
  stopping at -100 dB.
- `BurstEnvelope`: a configured number of retriggering attacks spaced by a burst time (each
  decaying 60 dB over that spacing), followed by an exponential tail.

Filtering uses the existing `dsp::svf::Svf`, and oscillator primitives use the existing
`dsp::oscillator` PolyBLEP code. All blocks are allocation-free, lock-free, panic-free and
finite for any non-finite input; their unit tests cover hostile input, ranges, phase reset and
envelope timing.

## Tests and golden renders

- `devices/drum-synth/src/tests.rs`: the device conformance checks
  (`suhina_device_api::conformance_test!`), every voice plays and decays to silence, note restart
  and key independence, velocity scaling and clamping, note-off ignored, all-notes-off and
  controller 123 fade, choke group reporting and clamping, changing voice and per-voice settings,
  volume in decibels with its gliding and silence bottom, every timbre parameter (all but the
  Hi-hat's Choke Group) changes the sound and stays bounded, decay lengths, tuned pitch (Kick,
  Tom, Snare, sweeps), Kick click/drive/tone, Cymbal brightness and ring modulation, Hi-hat
  noise mix, Clap bursts, tail and a mid-hit spacing change in both directions, extreme and
  malformed parameter values while a hit sounds, controller 120 and 123 fade, and every voice at
  every supported sample rate.
- `devices/drum-synth/src/panel.rs`: the layout validates against the device's parameters, every
  control stays inside the canvas, each voice's visible controls are disjoint and bind exactly
  its parameters plus Voice and Volume, and the envelope curves are finite, monotone and inside
  their plot range.
- `devices/drum-synth/src/golden_tests.rs` and `devices/drum-synth/tests/golden/`: three golden
  renders per voice (defaults, and two contrasting settings), compared within 1e-5; every
  scenario owns one `.f32` file.
- `crates/engine/src/group_tests.rs`: two Drum Synth hi-hats on different pads of one drum kit
  cut each other when their Hi-hat Choke Group matches, and leave each other alone in different
  groups; wrapping a drum kit in an instrument group keeps its pads' choke groups inside and
  leaves its sound unchanged.

## Import

Live's Max for Live drum synths map one to one to Drum Synth with **Voice** set to the matching
voice: DS Kick → Kick, DS Snare → Snare, DS HH → Hi-hat, DS Clap → Clap, DS Tom → Tom and
DS Cymbal → Cymbal ([device import](device-import.md)). Drum Synth's parameters keep their own
names and ranges, and the mapping converts units where they differ. The sound is Suhina's own
design, so an imported set is compared with a bounced reference within a tolerance decided in
the mapping, not sample for sample.

**Not yet:** the import waits for corpus series 8 to record how a Live Set refers to a Max for
Live device and stores its parameter values ([`als-corpus.md`](als-corpus.md#series-8-max-devices)),
and for the Drum Rack import (#101) because these devices usually sit on a drum kit's pads.
Until then DS devices and the rest of the Max for Live family come in as placeholders
with their type, name and on/off state; keeping their parameters is planned
([device import](device-import.md)). Recording the mapping and an import test are follow-up
[#2020](https://github.com/suhina-daw/suhina-daw/issues/2020).

## Sources

Suhina's own design, from textbook drum synthesis and the standard synthesis methods in this
repository (ADR 0004 built-in devices, `dsp` state-variable filters, band-limited oscillators and
exponential envelopes); issue #1301 combines the proposals in #962–#967. No other product's
binaries, presets, recordings or interface are used.
