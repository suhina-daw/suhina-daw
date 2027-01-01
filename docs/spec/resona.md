---
description: Resona, the built-in physical-modelling resonator effect - its models (Beam, Marimba, String, Membrane, Plate, Pipe and Tube), tuning, damping, excitation and output stages, LFO, MIDI note tracking, panel and tests
read_when: Resona, resonator effect, physical modelling, modal bank, waveguide, Corpus effect, resonant body, Tube, Pipe, Marimba, Membrane, Plate
type: spec
status: current
last_verified: 2027-01-01
covers:
  - devices/resona/**
  - crates/dsp/src/resonator.rs
  - crates/dsp/src/peak_limiter.rs
---

# Resona

Suhina's `resona` (`devices/resona`): a stereo physical-modelling resonator effect. Whatever
audio goes in drives a tuned resonator on each side — a damped modal bank for **Beam**,
**Marimba**, **String**, **Membrane** and **Plate**, or a fractional-delay waveguide for **Pipe**
and **Tube** — and the ring joins the dry signal through an optional band-pass, Gain, Bleed and a
limiter. It was designed from the measurements of the reference resonator effect in the device
notes (`device-specs/29.10-corpus`), with our own DSP and look; no code or assets come from it.

## Parameters

Values are plain values in their unit (ADR 0004). Ids are stable.

| # | Id | Name | Range | Default | Unit, scale |
|---|---|---|---|---|---|
| 0 | `type` | Resonance Type | Beam, Marimba, String, Membrane, Plate, Pipe, Tube | Beam | choice |
| 1 | `quality` | Resonator Quality | Eco, Low, Med, High | Med | choice |
| 2 | `decay` | Decay | 50 ms – 35 s | 1.32 s | seconds, logarithmic |
| 3 | `material` | Material | −100 – +100 % | 0 % | percent, linear |
| 4 | `radius` | Radius | 0 – 100 % | 50 % | percent, linear |
| 5 | `brightness` | Bright | −100 – +100 % | 0 % | percent, linear |
| 6 | `inharmonics` | Inharm | −100 – +100 % | 0 % | percent, linear |
| 7 | `opening` | Opening | 0 – 100 % | 100 % | percent, linear |
| 8 | `ratio` | Ratio | 0 – 100 % | 50 % | percent, linear |
| 9 | `hit` | Hit | 0 – 100 % | 50 % | percent, linear |
| 10 | `posL` | Pos. L | 0 – 100 % | 10 % | percent, linear |
| 11 | `posR` | Pos. R | 0 – 100 % | 90 % | percent, linear |
| 12 | `tune` | Tune | 16.35 – 4186 Hz | 261.63 Hz | hertz, logarithmic |
| 13 | `transpose` | Transpose | −48 – +48 st | 0 | semitones, whole |
| 14 | `fine` | Fine | −50 – +50 ct | 0 | cents, whole |
| 15 | `spread` | Spread | −100 – +100 % | 0 % | percent, linear |
| 16 | `lfoAmount` | LFO Amount | 0 – 100 % | 0 % | percent, linear |
| 17 | `lfoOn` | LFO On/Off | off/on | off | toggle |
| 18 | `lfoRate` | LFO Rate | 0.01 – 10 Hz | 0.32 Hz | hertz, logarithmic |
| 19 | `lfoSync` | LFO Sync | Free/Sync | Free | toggle |
| 20 | `lfoSyncRate` | LFO Sync Rate | 22 note lengths, 8 bars to 1/64 | 2 bars | choice |
| 21 | `lfoShape` | LFO Shape | Sine, Square, Triangle, SawUp, SawDown, Sample & Hold, Random Ramp | Sine | choice |
| 22 | `lfoMode` | LFO Stereo Mode | Phase, Spin | Phase | choice |
| 23 | `lfoSpin` | Spin | 0 – 50 % | 0 % | percent, linear |
| 24 | `lfoPhase` | Phase | 0 – 360° | 180° | degrees, linear |
| 25 | `lfoOffset` | Offset | 0 – 360° | 0° | degrees, linear |
| 26 | `filterOn` | Filter On/Off | off/on | off | toggle |
| 27 | `filterFreq` | Freq | 50 Hz – 18 kHz | 1 kHz | hertz, logarithmic |
| 28 | `filterWidth` | Bdwidth | 0.5 – 9 | 4 | plain number, linear |
| 29 | `midiFrequency` | MIDI Frequency | off/on | off | toggle |
| 30 | `midiMode` | MIDI Mode | Last, Low | Last | choice |
| 31 | `pitchBendRange` | PB Range | 0 – 24 st | +5 st | semitones, whole |
| 32 | `noteOff` | Note Off | off/on | off | toggle |
| 33 | `offDecay` | Off Decay | 0 – 100 % | 0 % | percent, linear |
| 34 | `gain` | Gain | −15 – +15 dB | 0 dB | decibels, linear |
| 35 | `bleed` | Bleed | 0 – 100 % | 0 % | percent, linear |
| 36 | `mix` | Dry/Wet | 0 – 100 % | 50 % | percent, linear |
| 37 | `width` | Width | 0 – 100 % | 100 % | percent, linear |

Tune's range is C0 to C8 as in the reference. `transpose` and `fine` apply while MIDI Frequency is
on (the reference ignores them otherwise); `spread` always detunes the two resonators by ±100
cents at ±100 %. Material is replaced by Radius for Pipe and Tube; Ratio, Bright, Inharm, Hit and
Pos. L/R are not used by Pipe and Tube; Opening belongs to Pipe.

## Signal flow

```text
in --[wet gain]--+--> resonator L ---Pos. L--+
                 +--> resonator R ---Pos. R--+--> Width --> Bleed + in --> band-pass --> Gain --+
in ------------------------------------------------------------------------------------- dry ------+--> sum --> limiter --> out
```

Dry/Wet scales the excitation and the dry path, not the ring: both gains are `mix^(1/4)` and
`(1-mix)^(1/4)` (about 0.84 at 50 %, matching the reference's −1.5 dB), so lowering Dry/Wet
during a ring stops new input but never cuts the ring. Width is the measured mid/side law:
`L' = (1+w)/2·L + (1-w)/2·R`, and the mirror for the right. Bleed adds the unprocessed input to
the resonated signal before the filter and is disabled for Pipe and Tube. Gain scales the wet
signal; the limiter holds the final output (dry included) under 0 dBFS.

### Resonator models

- **Beam** is a free-free bar: partials at the free-free bar ratios 1, 2.7565, 5.4039, 8.9330,
  13.344, … (from `dsp::bar`), with comb weights `sin(nπx)` at Hit and Pos. L/R.
- **Marimba** is an undercut bar with the measured ratios 1, 3.96, 10.67, 19.17, 37.27, …
- **String** has integer harmonic ratios 1, 2, 3, … with the same comb weights; 0 % Hit or Pos.
  sits at the centre and keeps the odd harmonics.
- **Membrane** is a rectangular membrane with sides in the ratio `20^Ratio` (1:1 at 0 %, 20:1 at
  100 %); modes are `√(m² + (n/R)²)` for m, n ≥ 1 normalized by the lowest, and Plate is the same
  rectangle without the square root. Hit and listening weights are the 2-D sine shapes.
- **Inharm** applies `ratio^(1 + v³)` (v = ±1 gives squared ratios at +100 % and a collapse
  toward the fundamental at −100 %), matching the measured ±50 % and +100 % points closely.
- **Bright** tilts mode amplitudes by ±6 dB per octave of frequency.
- **Pipe** and **Tube** are fractional-delay waveguides with cubic Hermite (four-point)
  interpolation readout, a first-order dispersion all-pass, a 6th-order Butterworth output
  low-pass and a DC-blocking high-pass. Pipe is open at both ends
  when Opening is 100 %; toward 0 % a second waveguide at −1 loop sign fades in, giving the
  closed pipe's odd harmonics an octave below. Tube is closed at one end (odd harmonics).
  Radius sets the end correction (a fixed extra delay, so flatness grows with Tune), the T60 and
  the output low-pass corner, giving the reference's dark default (second harmonic about −21 dB,
  third about −40 dB) and brighter ends. At Radius 50 %, C4 sounds 251 Hz (Pipe) and 241 Hz
  (Tube).
- **Quality** keeps 4 modes (Eco), 12 (Low and Med, Low with its upper modes softened) or 16
  (High); modes whose frequency reaches 0.48 of the sample rate fall silent.

### Damping and decay

The fundamental T60 is `0.86 × Decay` at Material 0, matching the measured 0.85–0.86 ratio.
Material tilts the damping against frequency in octaves above the fundamental: negative Material
damps high partials steeply (wood, rubber), positive Material damps the lows and lets the highs
ring (metal, glass). Pipe and Tube scale T60 with Radius by the measured curves (default 0.85 and
0.46 times Decay for Pipe and Tube at Decay 0.8 gives the observed 0.68 and 0.37 s rings).

### LFO and MIDI

Two LFOs modulate the two sides' pitch. Amount is ±1200 cents at 100 % (12 cents per percent), so
50 % gives ±600 cents. Rate is free in Hz or synced to the song's tempo; Phase offsets the right
LFO only; Spin multiplies the right LFO's rate by `1 + Spin` in free mode; Offset shifts both
synced LFOs. Sample & Hold and Random Ramp ignore Phase and Spin. Pitch changes glide with a 3 ms
time constant, and the free-running phases are kept across blocks so block size never changes the
sound. Note Off is tracked through the shared `Device::event` interface: when Frequency is on and
a Note Off arrives with Note Off enabled, released notes are damped up to 35× at 100 % Off Decay.

### Output stage

The band-pass is a pair of 2nd-order Butterworth filters at `freq / 2^(width/2)` and
`freq × 2^(width/2)`. The output limiter is a stereo-linked look-ahead peak limiter with a hard
ceiling at 0 dBFS; its 1 ms look-ahead is the device's reported latency. Signals under the
ceiling pass through delayed and unchanged.

## Decisions and known differences

- **Own DSP.** Every ratio, damping law and excitation weight is our own code, built from
  published acoustics and the observations in the device notes. The reference's Tune being sharp
  by 9–35 cents at values other than the default is treated as a measurement quirk of that device
  and not reproduced: Tune is exact.
- **Waveguide output shaping.** The loop filter is inside the waveguide as an output low-pass
  after the half-loop tap, so harmonic spacing stays exact and the loop remains stable; the
  reference's low-radius dispersion is approximated with a first-order all-pass.
- **Quality counts.** High is 16 modes here rather than the 12 listed within 12 kHz in the
  reference measurement; modes above 12 kHz are simply not counted by that measurement.
- **Limiter.** The limiter adds 1 ms of look-ahead latency (about 48 frames at 48 kHz) and is
  reported through `Device::latency`; the reference adds none. Dry and wet are delayed together,
  so their balance is unchanged.
- **Bleed** is implemented as the manual describes (mixing input into the resonated signal
  before the filter); the reference measurements found no audible effect from it.
- **MIDI routing.** MIDI note events reach the device through the shared `Device::event` API; no
  audio-sidechain routing is needed. Pitch bend uses PB Range in semitones.

## Panel

The compact panel is a 448 × 140 strip with the Type and Quality menus and seven dials (Tune,
Decay, Material/Radius, Dry/Wet, Width, Gain, Spread). The expanded panel is 669 × 217,
laid out after the reference control surface: a MIDI Input strip that opens the MIDI page; an
inset display block carrying the Type and Quality menus, the Width, Pos. L and Pos. R values, an
isometric resonator with a moving Decay/Material (or Decay/Radius) marker, and the Decay and
Material/Radius readouts; the model knobs (Bright, Inharm, Ratio/Opening, Hit) below it; the
tuning column with Tune, the single-line note and cents readout, Fine and a Spread bar; the LFO
section (checkbox, Amount, Shape waveform menu, Rate with Hz/Sync buttons and synced-rate or
free-rate control, the Phase/Spin/Offset knob, and the phase/spin mode buttons); the band-pass
section (checkbox, Freq and Bdwidth); and the output column with Bleed, Gain with limiter LED
and Dry/Wet. The MIDI page holds Frequency, Mode, Transpose, PB Range, Fine, Note Off and Off
Decay. Flat sections, dividers, knobs, checkboxes, buttons, menus, sliders and illustrations
are SDK custom drawings in the theme's palette tokens and accent color; the page buttons are
the SDK's own button widget. A pitch readout publishes the nearest key and cents through
`Device::readouts` (indices 1 and 2; index 0 is limiter gain reduction; index 3 is 1 while
the device publishes live readouts, so the panel can tell a missing readout from a real key 0).

## Tests

`devices/resona/src/tests.rs` covers conformance (block sizes, rates, reset and latency),
stability under impulse and noise bursts for every type at extreme parameters, bounded hostile
input, click-free model switches, Tune and modal ratios, Pipe/Tube tuning, Radius and Opening,
Decay scaling and Material damping, MIDI note pitch/Transpose/Fine/PitchBend/Last/Low, Off
Decay, LFO amount/phase/spin, the band-pass response, parameter smoothing, the stereo Width
law and the panel readouts. `crates/dsp` tests cover the driven modal bank, waveguide and
look-ahead limiter on their own. `reverb`-style golden renders are not kept for Resona; its
renders are covered by its tests and the registry conformance checks.
