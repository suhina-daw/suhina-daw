---
description: The built-in utility effect - its parameters, its signal path, the Gain knob's law (even in dB over its top three quarters, then down to silence), how its gain glides along the knob when it jumps, and how Live's Utility compares
read_when: utility, gain, gain knob, gain taper, balance, width, mid/side, mono, bass mono, phase invert, channel select, DC filter, mute, Scale::Gain, gain smoothing, Glide, importing Live's Utility, StereoGain
type: spec
status: current
last_verified: 2026-12-30
covers:
  - devices/utility/**
  - crates/device-api/src/lib.rs
  - crates/dsp/src/smooth.rs
---

# Utility

Suhina's `utility` (`devices/utility`): gain, balance, stereo width or mid/side, mono and bass
mono, phase inversion, channel selection, a DC filter and mute, in one effect. Live's Utility
(`StereoGain`) imports into it parameter for parameter ([`als-format.md`](als-format.md#utility-stereogain)).

- **Observed with:** Live 12.4.6: the parameter dump, saved sets, renders of the probe signal and
  renders of automated Gain (`live-12/audio-effects/29.40-utility.md` and
  `live-12/automation.md`, with `measurements/29.40-utility/` and `measurements/automation/`, in
  the device-specs repository).
- **Sources:** Live 12 Reference Manual, 29.40 Utility (what each control is for); the
  measurements above (what it does). Everything else is this device's own design.

## Parameters

Values are plain values in their unit (ADR 0004). Ids are stable.

| # | Id | Name | Range | Default | Unit, kind |
|---|---|---|---|---|---|
| 0 | `gain` | Gain | -70 (silence) – +35 | 0 | dB, the gain law below |
| 1 | `balance` | Balance | -1 – 1 | 0 | balance |
| 2 | `width` | Width | 0 – 4 | 1 | percent (a fraction) |
| 3 | `midSide` | Mid/Side | -1 – 1 | 0 | -1 only the mid, 1 only the side |
| 4 | `mono` | Mono | off/on | off | toggle |
| 5 | `bassMono` | Bass Mono | off/on | off | toggle |
| 6 | `bassMonoFrequency` | Bass Mono Frequency | 50 – 500 | 120 | Hz, logarithmic |
| 7 | `invertLeft` | Invert Left | off/on | off | toggle |
| 8 | `invertRight` | Invert Right | off/on | off | toggle |
| 9 | `channel` | Channel | Stereo, Left, Right, Swap | Stereo | choice |
| 10 | `dcFilter` | DC Filter | off/on | off | toggle |
| 11 | `mute` | Mute | off/on | off | toggle |
| 12 | `bassMonoListen` | Bass Mono Listen | off/on | off | toggle |

## Panel

The compact panel shows all thirteen parameters at once. The top row selects the channels,
inverts polarity for each side, switches the DC filter and mutes the output. Balance, Mid/Side
and Mono sit between Width and Gain. Gain points straight up at 0 dB. The bottom row groups
Bass Mono and Listen with a logarithmic crossover slider and its frequency readout.
The sliders use the active theme's text and accent colors.

Click a slider or its number to focus it without changing the value. Type a number and press
Enter to apply it or Escape to cancel. Balance takes −100 to 100 and the crossover takes Hz.
Mid/Side shows and accepts −100% (mid only) to 100% (side only). Typing `50` sets the stored
value to 0.5. Both `-51.5` and `-51,5` set it to −0.515.

Drag anywhere on a slider to move from its current value, or drag its number vertically.
On a focused slider, Left and Down decrease the value and Right and Up increase it.
Double-click to reset. A normal drag snaps to C for Balance, 0% for Mid/Side, 120 Hz for the
crossover, 100% for Width and 0 dB for Gain. Keep dragging to go past the default, or hold
Shift to make a fine adjustment beside it.

The arrow keys step from the displayed value. Choose each step in **Settings › Keys › Arrow key steps**.
Balance, Width and Bass Mono frequency use **Whole numbers**. Mid/Side uses **Decimals**.
The number field and slider use the same step. A drag still uses the full precision of the parameter.

| Control | Arrow | Shift and arrow |
|---|---|---|
| Balance | 5 | 1 |
| Width | 5 percentage points | 1 percentage point |
| Bass Mono frequency | 5 Hz | 1 Hz |
| Mid/Side | 1 percentage point | 0.1 percentage points |

Track pan shares the whole-number settings. Its scale runs from 50L to 50R, so one press of
Right from center shows 5R on both track pan and Balance, even though their stored values differ.

The controller's default knob order starts with Width and Gain, followed by Balance, Mid/Side
and Bass Mono Frequency.

These examples show Bass Mono on, with Balance and Mid/Side moved away from center.
[Studio](../design/reference/utility-suhina-studio.png) ·
[Light](../design/reference/utility-suhina-light.png) ·
[High Contrast](../design/reference/utility-high-contrast.png)

## Signal path

DC filter, then one 2×2 matrix that does channel selection, phase inversion, width, mid/side and
mono at once, then bass mono (Bass Mono Listen plays only the band below the frequency, as bass
mono leaves it), then the gain, then balance and mute. With every parameter at its default the
output equals the input exactly.

## The Gain knob

Gain's knob (`Scale::Gain` in `suhina-device-api`) has Live's law, measured from automation: with
the knob's travel p from 0 to 1,

- **from a quarter of the travel to the top**, Gain = 70 p - 35 dB: even in decibels, 0 dB in the
  middle, +35 dB at the top, -17.5 dB at a quarter;
- **below a quarter**, the gain is a power of the travel, g = g(¼) · (4p)^n with
  n = 70 · ¼ · ln 10 / 20 ≈ 2.015, the power at which the slope in decibels does not break
  (-29.6 dB at an eighth);
- **at the bottom**, silence, which the parameter holds as its minimum, -70 dB. Anything at or
  below -70 dB is silence (`suhina_dsp::gain::db_to_gain_or_silence`).

An automation lane of Gain moves evenly along this knob, as every lane moves along its control
([`automation.md`](automation.md#lanes-and-points)): half-way from -60 dB to 0 dB is -16.7 dB,
not -30 dB.

## Smoothing

Every control except the gain ramps in a straight line over 20 ms (`RAMP_SECONDS`), toggles too,
so automating any of them does not click.

The gain **glides along its knob**: the knob's position goes through two one-pole low-passes in
a row with a 0.66 ms time constant (`GAIN_GLIDE_SECONDS`, `suhina_dsp::Glide`), and the gain is
the law above at the glided position. A jump becomes an S-shaped move in knob position whose
middle 80 % takes 2.2 ms, the same as Live's ramp, whatever the size of the jump; a lane's steady
motion is followed 1.3 ms behind. While the knob rests, the gain is worked out once.

## Decisions

- **The glide follows the jump; Live's ramp is centred on it.** Live's Gain ramp is a fixed
  4.4 ms S that starts half its length before the point (it reads the automation ahead). A
  device only sees a change when it arrives, so Suhina's glide starts at the jump and is half-way
  1.1 ms after it. Chosen over reading the automation ahead in the host for every device: one
  shared block, no lookahead, the same sound for a knob turned by hand. The cost: an automated
  jump lands about 1.1 ms later than Live's.
- **A critically damped glide over a restarted S-ramp.** A fixed-length S restarted at every new
  target (automation sends one every 64 frames) would stall at each restart and zipper; two
  one-poles in a row never restart and have no corner at a jump. They approach the target
  without a fixed end (99.9 % after 6.1 ms) and land on it once within a millionth.
- **The other controls keep their 20 ms straight ramp.** Their smoothing in Live is not measured.

## Known differences

- **The jump lands later**, as above.
- **Mute and balance** ramp over 20 ms; Live's times are not measured.
