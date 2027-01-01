---
description: The built-in Bus Compressor - its stepped dynamics, detector and static curves, Range, soft clip, side-chain key and EQ, oversampling, panel, readouts and the import of a matching Live Set device
read_when: bus compressor, bus-compressor, glue compressor import, glue compressor, stepped ratio attack release, auto release, range limit, soft clip, peak clip, sidechain key, sidechain eq, listen, oversampling
type: spec
status: planned
last_verified: 2027-01-01
covers:
  - devices/bus-compressor/**
  - crates/als/src/devices.rs
---

# Bus Compressor

Suhina's `bus-compressor` (`devices/bus-compressor`): a stereo-linked bus compressor with stepped
Ratio, Attack and Release choices (Release has an Auto position), a Range limit on the reduction,
Makeup, a fixed soft clip, Dry/Wet, 2× oversampling and a side-chain key with Gain, Dry/Wet,
Listen and a six-type EQ. The compact panel is a drawn analog-style face; the expanded strip holds
the side-chain and oversampling controls.

- **Observed with:** the public documentation and the measured renders of Live's Glue Compressor
  in Live 12.4.6 and 12.4.7 (the device note and measurement runs in Suhina's device-specs
  repository, at 44.1 kHz and 48 kHz). No code, preset, sample or interface artwork of the
  counterpart is used.
- **Sources:** the public manual and the measurement notes; the static curves, attack times,
  release times, impulse rounding, noise/sweep responses and Range/soft-clip curves were fitted to
  those observations. The DSP is written from scratch; `StereoOversampler2x` comes from Suhina's
  `dsp` crate.

## Parameters

Values are plain values in their unit (ADR 0004). Ids are stable. The side-chain switch is not a
parameter: as with Suhina's other keyed devices, the host key route and its enable switch decide
whether the detector reads an external key.

| # | Id | Name | Range | Default | Unit, scale |
|---|---|---|---|---|---|
| 0 | `threshold` | Threshold | −40 – 0 dB | 0 dB | decibels, linear |
| 1 | `ratio` | Ratio | 2, 4, 10 | 4 | choice |
| 2 | `attack` | Attack | 0.01, 0.1, 0.3, 1, 3, 10, 30 ms | 1 ms | choice |
| 3 | `release` | Release | 0.1, 0.2, 0.4, 0.6, 0.8, 1.2 s, A | 0.6 s | choice |
| 4 | `range` | Range | 0 – 70 dB | 70 dB | decibels, linear |
| 5 | `makeup` | Makeup | 0 – 20 dB | 0 dB | decibels, linear |
| 6 | `softClip` | Soft Clip | off / on | off | toggle |
| 7 | `mix` | Dry/Wet | 0 – 100 % | 100 % | percent, linear |
| 8 | `oversample` | Oversampling | off / on | off | toggle (sets latency; not automatable) |
| 9 | `sidechainGain` | Side-chain Gain | −70 – +24 dB | 0 dB | decibels, linear (silence at the bottom) |
| 10 | `sidechainMix` | S/C Mix | 0 – 100 % | 100 % | percent, linear (equal-power blend) |
| 11 | `sidechainListen` | Listen | off / on | off | toggle |
| 12 | `sidechainEQ` | S/C EQ | off / on | off | toggle |
| 13 | `sidechainEQType` | S/C EQ Type | Low Shelf, Bell, High Shelf, Low pass, Peak, High pass | High pass | choice |
| 14 | `sidechainEQFrequency` | S/C EQ Frequency | 30 Hz – 15 kHz | 200 Hz | hertz, logarithmic |
| 15 | `sidechainEQQ` | S/C EQ Q | 0.1 – 12 | 0.7071 | none, logarithmic |
| 16 | `sidechainEQGain` | S/C EQ Gain | −15 – +15 dB | 0 dB | decibels, linear |

The side-chain Gain floor is −70 dB and its top is +24 dB here; the imported gain is converted so
that the bottom of the stored gain range becomes this silence and a gain above the top is held at
+24 dB.

Oversampling sets the device's 31-frame delay, so changing it while playing builds a new graph (the
device restarts) and it has no automation lane, as a lane cannot change a built-in device's delay
mid-graph (`plugin-delay-compensation.md` › Graph swaps).

## Behavior

Every continuous control glides over 20 ms; choices take effect at once.

1. **Detector.** The detector reads the louder absolute channel (the maximum of the two sides, or
   of the keyed signal). That rectified value passes through a very short one-pole smoother (8 µs)
   and is scaled by π/2, so a full-scale sine reads 0 dBFS and a single hot sample reads a little
   more than its own level. Stereo linking applies the same gain reduction to both sides. For an
   external key the side-chain signal is `own × √(1 − mix) + key × √mix × Gain` (equal-power when
   `mix` is between the ends); the side-chain EQ filters that combined detector signal, and
   Listen plays the filtered detector signal in place of the output. The EQ uses the `dsp` biquad
   cookbook: Low Shelf and High Shelf, Bell and Peak (the same peak filter), Low pass and High
   pass; the corner frequencies and Q follow the parameter scales above.
2. **Static curve.** The level in decibels is looked up in one of 3 × 7 effective curves (by Ratio
   and Attack; Release A uses the Attack 0.01 ms curve). Each curve is a sum of at most two
   soft-plus ramps in decibels above the threshold, with a knee width that grows as the ratio
   falls (measurements at 3 dB steps and 10 dB/s ramps). Slower Attack settings do not only smooth
   the response: their steady sine reduction is lower, so each Attack choice has its own curve.
   The tables are fitted to the measured staircase and ramp curves (RMS error about 0.03 dB for
   the measured settings).
3. **Range.** Before smoothing, the reduction is softly limited to `Range`:
   `R = Range − softplus((Range − target) / 1 dB)`, floored at zero. Thus Range 0 is no
   compression and a large target approaches Range.
4. **Attack and Release.** The reduction is smoothed in decibels. The attack step is
   `(target − reduction) × (1 − exp(−1/(τ · rate))) × Range/70`, capped at `0.808 dB` per sample at
   44.1 kHz (scaled with the sample period) times `Range/70`; τ is the Attack time constant (see
   below) multiplied by a level factor and a ratio factor. The slew cap rounds a single hot sample
   (the measured impulse response) and a lower Range attacks more slowly. The fixed release
   multiplies the reduction by an exponential decibels decay whose time constants are 80, 117,
   160, 225, 302 and 413 ms for the six Release choices. Release A is a weighted sum of a fast
   follower (42 ms, weight 0.15) and a slow follower (5 s, weight 0.85), both attacking with the
   same Attack step and releasing with their own time constants.
   - The Attack base time constants are 0.149, 0.229, 0.437, 0.995, 2.63, 6.84 and 17.9 ms at
     14 dB above the threshold; the factor by level is `0.8855 + 0.1282·exp(−(level − 13.99)/3.42)`
     and the ratio factors are 1.75 (2:1), 1.00 (4:1) and 0.476 (10:1). This makes a small
     reduction attack more slowly than a deep one and the 10:1 ratio faster.
5. **Gain and Makeup.** The output gain is `10^(−reduction/20) × 10^(Makeup/20)`.
6. **Soft clip.** On, the wet signal goes through a fixed memoryless waveshaper: linear below
   −2 dBFS, then a quadratic decibel knee with slope 3 dB that reaches a −0.5 dBFS ceiling at
   +1 dBFS input and holds there.
7. **Dry/Wet and Oversampling.** Dry/Wet is a linear, phase-aligned mix of the input and the wet
   signal after Makeup and Soft clip (0 % is the exact input). Oversampling on runs the whole wet
   path at twice the sample rate through `StereoOversampler2x` (half-band FIR pair, 31 base-rate
   frames of latency); the dry path is delayed by the same 31 frames so Dry/Wet stays aligned, and
   the device reports 31 frames of latency while Oversampling is on, 0 otherwise. The external
   key passes through its own matching interpolation filter, so it stays aligned with the input
   for the blend and Listen.

### Readouts

`Device::readouts` hands the panel two values (`suhina_device_bus_compressor::readout`):

| Index | Value |
|---|---|
| 0 | gain reduction in dB (zero or positive), rising instantly and falling with a 0.12 s time constant |
| 1 | 1 while the Clip indicator is lit: the signal after Makeup passed 0 dBFS before Soft clip, held for about 0.3 s |

A reset clears both.

## Panel

`devices/bus-compressor/src/panel.rs` draws a 460 × 168 compact face in the theme's colors (text,
panel, control, border and accent from the `[3,1,k]` tokens and the dark display from `[3,0,1]`):

- Left rail: the vertical **Sidechain** label and a chevron; the stacked **Attack**, **Release**
  and **Ratio** stepped dials with their values around each knob.
- Center: a dark arc meter (0–20 dB, needle driven by readout 0), with **Threshold** and **Makeup**
  rotary dials below it and dark value boxes.
- Right: **Clip** LED (lit by readout 1), **Soft** button, **Range** and **Dry/Wet** dials.
- Expanded strip (620 × 150): Side-chain **Gain**, **Dry/Wet**, **Listen**, **EQ**, **EQ Type**,
  **Frequency**, **Gain**, **Q** and **Oversampling**, as SDK dials, buttons and a choice menu.

All controls are `device.setParam` gestures, so dragging a dial is one undo step; Shift gives
precision and double click resets.

## Import

Live's `GlueCompressor` maps to `bus-compressor` in `crates/als/src/devices.rs`. The stored values
are already in Suhina's units except the side-chain Gain, which is a linear volume (silence at
its bottom, converted to −70 dB; otherwise `20 log10(gain)`), and the side-chain EQ Type, which
uses the same index order (0 Low Shelf, 1 Bell, 2 High Shelf, 3 Low pass, 4 Peak, 5 High pass).
`Threshold`, `Range`, `Makeup`, `Attack`, `Ratio`, `Release`, `DryWet`, `PeakClipIn`,
`SideChain/DryWet`, `SideChainEq/*`, `SideChainListen` and `Oversample` map directly. The
external side-chain switch and routing are not imported (Suhina uses its own key routes and key
enable): when `SideChain/OnOff` is true or the routed target is not `AudioIn/None`, the import
warns that the device listens to its own input.

## Decisions

- **Feed-forward measured-curve model, not a circuit model.** The static curves are soft-plus
  tables fitted to measurements, with a short detector smoother and an attack slew cap to match
  the measured impulse rounding and noise/sweep responses. This keeps the code short and
  allocation-free; the cost is that some sub-millisecond timing bins and program-dependent Auto
  release behavior differ from the observations (see Known differences).
- **A peak detector reading the louder channel.** Taking the louder channel after smoothing and
  giving a full-scale sine its peak level keeps a one-channel signal at the same reduction as a
  two-channel tone and makes the sweep response flat; it also keeps the stereo image still.
- **Auto release is a fixed two-stage follower.** A 42 ms fast part and a 5 s slow part reproduce
  the clean post-burst recovery and fit the measured release times without state tables.
- **The side-chain on/off switch is the host key route.** Suhina's key commands and plug-in side
  chain use one mechanism for all keyed devices; a parameter duplicating it would conflict with
  device groups and key automation. The import warns when the stored setting asks for an external
  key.
- **Oversampling uses Suhina's shared 2× block.** It has 31 frames of latency (the reported Live
  device gives 32) and is shared with the other oversampled devices instead of adding a
  device-only filter. Changing it while playing builds a new graph so delay compensation stays
  right and the device restarts; it cannot be automated because a lane cannot change a built-in
  delay in the middle of a graph.

## Known differences from the measured renders

Measured at 44.1 kHz and compared with `tools/harness/compare.py` at its default tolerances
(0.5 dB, 10 % of time, 0.5 ms taps) on the 39 renderable single-probe tracks without an external
key: **26 of 39 within tolerance**. The remainder, and the cases the harness cannot compare
through a Live Set, are:

- **Sub-millisecond attack bins.** The measured attack t63/t90 values are quantized to 1 ms bins;
  the model lands one bin off on a few tracks (for example 0.975 ms against 0.726 ms for a fast
  attack, or 1.474 ms against 1.723 ms for the 0.1 ms attack). Steady reductions, release times
  and impulses are within tolerance.
- **Range at 6 dB and Range timing.** A stored Range of 6 dB behaves in the measurements as a
  4.97 dB limit (the harness's display taper leaves the stored value between values); the device
  applies its own 6 dB Range, so the Range 6 track reads about 1 dB stronger (static, sweep,
  stereo and attack times). Range also slows the attack in the measurements; the model scales
  the attack coefficient by `Range/70` and a slew cap, which matches Range 15 well and leaves
  Range 30/40 attack times one to two bins slower.
- **Noise response.** The short detector smoother brings the noise response of fixed-release
  cases within about 0.5 dB; several tracks are within 0.05–0.4 dB and one threshold -30 right
  channel reads 0.504 dB over. Cases with Release A retain a little more reduction after loud
  material than the fixed two-stage follower matches, up to about 1.5 dB on the noise segment.
- **Auto release after long compression.** The model has no duration-dependent slow release, so
  after the loud staircase the Auto release threshold -10 case still holds about 0.5–1 dB more
  reduction than measured, and its release t63 is shorter (about 100 ms against 265 ms in the
  staircase's wake); its threshold -30 case and the single-burst Auto case pass.
- **Impulse with Oversampling on.** The shared 2× filter reports 31 frames (the Live help center
  reports 32) and reshapes a single-sample impulse to about −3.9 dB against −2.7 dB measured.
  Oversampling removes the aliases of a clipped 10 kHz tone by 20 dB or more in the unit tests;
  the measured live fold levels and the very small residual lines differ in the extended-probe
  comparison.
- **Side-chain keys and the `.als` import.** The external side-chain routing is not imported, so
  the harness's side-chain tracks (8 of the 63 render tracks) render the device on its own input
  and differ by design; the device's keyed behavior (Gain, equal-power Mix, Listen and EQ) is
  covered by the unit tests instead. The extended-probe tracks are not compared by `compare.py`;
  their impulse taps, mid/side levels, ramp curves and short-burst levels otherwise agree within
  about 0.5 dB, with the exceptions above.
