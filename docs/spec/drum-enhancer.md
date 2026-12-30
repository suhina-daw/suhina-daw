---
description: The built-in drum bus processor, Drum Enhancer - its input trim and fixed compressor, three Drive curves, Crunch, Damp, the transient shaper, the Boom resonator, dry/wet and output, how the observed drum bus device imports into it, and how close it comes to its measured renders
read_when: drum enhancer, drum bus, drum buss, drive types, soft medium hard drive, crunch, damp, transients, boom, resonance, sub bass boost, parallel mix, importing DrumBuss, DrumBuss elements
type: spec
status: current
last_verified: 2026-12-29
covers:
  - devices/drum-enhancer/**
  - crates/als/src/devices.rs
---

# Drum Enhancer

Suhina's `drum-enhancer` (`devices/drum-enhancer`): an all-in-one drum bus processor. Each side
passes in order through an input Trim, a fixed optional compressor, the Drive stage (a fixed tone
curve, a Hard-only bass lift and three distortion curves with an amount), Crunch (a band-limited
saturation on the mid and high band), Damp (a first-order low-pass), a transient shaper over
100 Hz, and the low-end section: a resonant branch tuned to Boom Freq, with Boom setting its
height and Decay its Q, summed with the direct signal or soloed by Boom Audition. Dry/Wet blends
the trimmed input with the processed side and Output scales the processed side. It is designed so
that the observed drum bus processor (Live's Drum Buss, manual 29.12) imports into it
([`device-import.md`](device-import.md)).

- **Observed with:** Live 12.4.6 and 12.4.7, 44.1 kHz. The parameters (ranges, defaults, tapers,
  the stored elements) come from the parameter dump and a saved set; the sound from the behaviour
  runs `drumbuss-drive`, `-comp`, `-boom`, `-transients`, `-damp-crunch`, `-mix-output`,
  `-boom-freqs`, `-curves-100hz` and `-alias-stereo` of the Suhina device notes
  (`live-12/audio-effects/29.12-drum-buss.md` in the device-specs repository, with the cases,
  results and candidate runs in `devices/29.12-drum-buss/`).
- **Sources:** the manual of the observed device, section 29.12 (what each control is for); the
  measurements above (how it sounds); the cookbook biquad filters and Linkwitz-Riley crossover
  from `crates/dsp`; Giannoulis, Massberg and Reiss, *Digital Dynamic Range Compressor Design*
  (JAES 2012) for the soft knee. Everything else is this device's own design and is marked as a
  decision below. No preset, sample or text of the counterpart is part of Suhina.

## Parameters

Values are plain values in their unit (ADR 0004). Ids are stable.

| # | Id | Name | Range | Default | Unit, scale |
|---|---|---|---|---|---|
| 0 | `trim` | Trim | silence … 0 dB | 0 dB | decibels, gain |
| 1 | `comp` | Comp | off/on | off | toggle |
| 2 | `driveType` | Drive Type | Soft, Medium, Hard | Soft | choice |
| 3 | `drive` | Drive | 0 – 100 % | 20 % | percent, linear |
| 4 | `crunch` | Crunch | 0 – 100 % | 0 % | percent, linear |
| 5 | `damp` | Damp | 500 Hz – 20 kHz | 9.2 kHz | hertz, logarithmic |
| 6 | `transients` | Transients | −1 – +1 | 0 | none, linear |
| 7 | `boom` | Boom | 0 – 100 % | 0 % | percent, linear |
| 8 | `boomFrequency` | Boom Freq | 30 – 90 Hz | 50 Hz | hertz, logarithmic |
| 9 | `boomDecay` | Boom Decay | 0 – 100 % | 100 % | percent, linear |
| 10 | `boomAudition` | Boom Audition | off/on | off | toggle |
| 11 | `mix` | Dry/Wet | 0 – 100 % | 100 % | percent, linear |
| 12 | `output` | Output | −40 – +3 dB | 0 dB | decibels, linear |

Trim's bottom (−70 dB) is silence, as is a stored input gain of zero on import. The panel is
`devices/drum-enhancer/src/panel.rs`: the compact three-column strip with the dials and Drive Type
buttons, Trim/Decay fields, Comp and Boom Audition toggles, the Bass and Out meters and the
Output and Dry/Wet readouts (see Panel below). Force To Note is not built (Decisions 8).

## Behaviour

Per frame and side, in order (the sides are processed independently; the compressor is not
stereo-linked):

1. **Trim.** The input is multiplied by the trimmed gain after a 20 ms ramp. At −70 dB the gain is
   exactly zero, so no signal enters the processing (a ringing Boom branch still decays).
2. **Comp.** Optional, before the drive stage: a fixed feed-forward compressor on the side's own
   level. Threshold −19 dBFS of a sine's peak, ratio 3.5 : 1 with a 7.5 dB quadratic knee centred
   on it, attack 1.9 ms and release 0.397 s (time constants of the gain reduction in decibels,
   exponential in dB), and +11.1 dB of makeup. There is no detector filter. Switching Comp glides
   its gain in over 20 ms; while off the stage is skipped.
3. **Drive.** Three stages per side: the fixed tone curve, Hard's bass lift, and the waveshaper.
   - **Tone curve.** A 19.7 Hz first-order high-pass and three broad peaking filters (170 Hz
     Q 0.284 +3.25 dB, 628 Hz Q 0.693 −2.74 dB, 4071 Hz Q 0.39 +3.35 dB), fitted to the measured
     small-signal response relative to 1 kHz. It sits before the waveshaper, so the lift compresses
     as Drive rises, as measured.
   - **Drive and Drive Type.** The input is multiplied by a small-signal gain (in dB) then passed
     through `ceiling × tanh(gain/ceiling × x)`, an odd-symmetric curve with no DC or even
     harmonics and the ceiling near 0.8–0.94:

     | Drive Type | Small-signal gain in dB | Ceiling |
     |---|---|---|
     | Soft | piecewise through (0 %, 1.99), (20 %, 3.29), (50 %, 8.91), (100 %, 11.52) | `0.94 − 0.13·√drive` |
     | Medium | `1.99 + 14.97·drive` | same |
     | Hard | `4.71 + 2.66·drive + 6.88·drive²` | same |
     | Hard bass lift | a 80 Hz Q 0.8 bell of `2.07 + 1.35·drive + 8.06·drive²` dB before the curve | |

     Changing Drive Type crossfades from the old curve to the new one over 20 ms, Hard's bass
     lift included; a change arriving during a fade waits for it and crossfades from the finished
     curve. The Hard filter runs on whichever crossfade path is Hard, is retuned every 16 frames
     while Drive or the type glides and once when it settles, and is cleared while no Hard path is
     active.
4. **Crunch.** A high-pass at 100 Hz followed by a low-pass at 8.8 kHz, one critically damped
   (Q 0.5) section each, makes the band. The output is
   `x + c·(A·tanh(G/A · band) − band)`, where `c` is Crunch, `A = 0.95 − 0.10·c` and
   `G = 1 + 2.68·c^0.24`. At small signals the band is lifted by the factor `G`, which gives
   about +6.6 dB (50 %) and +11.3 dB (100 %) over Drive; the observed device's small-signal
   gain is +8.5 and +13.3 dB including its default +2 dB, and its −12 dBFS sweep measures +6.0
   and +9.8 dB. At larger levels the band saturates with odd harmonics only. Frequencies below
   the band pass unchanged, and the single section per edge keeps the band from cancelling the
   direct signal at the edges. The stage is skipped at Crunch 0.
5. **Damp.** A first-order low-pass (6 dB/octave) with its −3 dB corner at Damp (500 Hz–20 kHz,
   prewarped bilinear design). Retuned every 16 frames while it glides and once when settled.
6. **Transients.** A first-order low-pass at 100 Hz splits each side into low and high
   (`high = x − low`, so at Transients 0 the sum is exactly `x`, with no latency). Two envelope
   followers on `|high|` track it: fast (0.5 ms attack, 5 ms release) and slow (25 ms attack, 1.5 s
   release). Their relative difference `d = (fast − slow) / (0.5·(fast + slow))` drives a gain in
   decibels on the high band only:
   - while `d ≥ 0` (an onset), both signs lift it by `√|t|·(5.7 + 2.3·max(t, 0))·d/2` dB;
   - while `d < 0` (a decay), a positive `t` lifts by `|t|·13.2·(−d)/2` dB and a negative `t` cuts
     by `|t|·19.0·(−d)/2` dB.
   The gain is clamped to −22…+12 dB. Steady tones converge to `d = 0` (gain 1), while positive
   values lift the quiet tail after a loud passage and negative values lower it; the slow release
   holds that change over the measured tail. The stage is skipped exactly at Transients 0.
7. **Boom.** The resonator branch is a resonant high-pass at Boom Freq (Q = `Q_decay·Boom`, where
   `Q_decay = 16·(74/16)^Decay`) followed by two low-pass sections at 2.05 times the frequency
   (Q 0.662), scaled so its peak is `Q_decay·Boom³` times the branch input. It is added to the
   direct signal (`x + branch`) and retuned every 16 frames while Boom, Freq or Decay glides. Boom
   Audition crossfades to the branch alone over 20 ms. At Boom 0 the branch is skipped (until
   Boom or Audition has been used, so a ringing tail can finish). The resonant high-pass has the
   measured opposite phase below resonance, so adding it cuts the low end below the tuned
   frequency as measured.
8. **Output and Dry/Wet.** Output scales the processed side before the mix; the dry side is the
   trimmed input. Dry/Wet is a linear crossfade, `dry + (wet·Output − dry)·mix`, so at Dry/Wet 0
   the output is the trimmed input exactly and Output has no effect on it. Both ramp over 20 ms.

All continuous controls glide over 20 ms. There is no oversampling and no latency, so the output
starts on the same frame as the input, as in the measured renders.

## Panel

`devices/drum-enhancer/src/panel.rs` lays out a 352 × 168 canvas in the arrangement of the
observed device's strip: Drive with the three stacked Drive Type buttons, Trim and Comp at the
left; Crunch, Damp and Transients in the middle; Boom, Freq, Decay and Boom Audition in the third
column; and a dark meter panel at the right with a Bass meter, stereo Out meters, Output and
Dry/Wet. The knobs and buttons are SDK drawing controls with drag, set and toggle gestures, so
they keep keyboard operation, typed values, undo and automation. Their colors are the active
theme's palette tokens: text, panel, control and border for the surfaces and labels, and the
theme accent for active Drive Type and toggle buttons, knob arcs and pointers, framed fields,
meter bars and the Output and Dry/Wet readouts. The knobs use the same 2.35–7.05 radian travel
as the SDK's Dial widget, with the frequency knobs logarithmic. The Trim and Output fields show two decimals and a `dB` unit; percentages show one
decimal where the observed panel does (Crunch, Boom and the Bass meter value) and otherwise
whole percent. The panel hides all thirteen parameters from the generated list.

### Readouts

`Device::readouts` hands the panel three values, each 0 to 1, peak-held with a 0.145 s fall
(about 60 dB per second):

| Index | Value |
|---|---|
| 0 | the Boom resonator branch's peak, mapped from −60 to +6 dBFS; 0 while Boom has not been used |
| 1, 2 | the output's peak left and right, the same mapping |

The Bass meter bar and its percentage read index 0; the two Out bars read 1 and 2. Reset and a
change of sample rate clear them. The mapping and ballistics are ours: the observed Bass Meter's
scale was not measured (the note's Measurement plan 9).

## Import

The observed drum bus processor is the element `DrumBuss`; every value is
`<Element>/Manual@Value` ([`als-format.md`](als-format.md) › Devices). `crates/als/src/devices.rs`
maps it:

| Element | Stored | Suhina |
|---|---|---|
| `On` | true/false | the device's on/off |
| `InputTrim` | linear gain, 1 = 0 dB | `trim` in dB, clamped to −70…0 (0 or negative = −70) |
| `EnableCompression` | true/false | `comp` |
| `DriveType` | 0 Soft, 1 Medium, 2 Hard | `driveType` |
| `DriveAmount` | 0 … 1 | `drive` |
| `CrunchAmount` | 0 … 1 | `crunch` |
| `DampingFrequency` | hertz | `damp` |
| `TransientShaping` | −1 … 1 | `transients` |
| `BoomAmount` | 0 … 1 | `boom` |
| `BoomFrequency` | hertz | `boomFrequency` |
| `BoomDecay` | 0 … 1 | `boomDecay` |
| `BoomAudition` | true/false | `boomAudition` |
| `DryWet` | 0 … 1 | `mix` |
| `OutputGain` | linear gain, 1 = 0 dB | `output` in dB, clamped to −40…+3 (0 or negative = −40) |

A stored DriveType outside 0–2 is left at the default with a warning. Trim and Output stored above
their top clamp to it. Live's Force To Note is a button, not a stored parameter, and has no
counterpart.

## Decisions

Each entry: what was chosen, what it costs, why.

1. **No oversampling and no latency.** The observed device adds no latency and its measured
   aliasing at extreme settings is the base-rate nonlinearity's (a third harmonic folding back
   15–31 dB under the fundamental on 10 and 15 kHz sines). Running the curves at the sample rate
   keeps the same zero latency and dry alignment, at the cost of comparable aliasing at extreme
   Drive and Crunch settings; oversampling would add latency the original does not have and break
   the zero-latency promise. Cost: no extra CPU for filters; bright signals at extreme settings
   alias like the measured device.
2. **One odd-symmetric tanh curve per Drive Type, fitted to the measured gains.** The small-signal
   curves and ceilings above match the measured small-signal gains to 0.02 dB and the static
   gain curves to about 0.2–0.5 dB up to 0 dBFS in the middle of the range; the measured THD
   order (Soft gentlest, Medium hardest at 100 % drive) and the absence of even harmonics come out
   of the odd symmetry. Cost: one `tanh` per side in the drive stage. Alternative turned down: a
   per-type lookup table of the measured transfer curves (would match the last 0.2 dB of THD at
   0 dBFS but adds interpolation and memory and loses smoothness at intermediate levels).
3. **The fixed tone curve is in front of the curve.** Fitting the measured small-signal response
   as a separate filter before Drive explains why the measured response flattens as Drive rises
   (the lifts compress). Cost: three biquads and a one-pole high-pass per side. Candidate run: a
   measured response at Drive 0 with Transients and Crunch varied to confirm where the original
   applies it (the note marks this open).
4. **Hard's bass lift grows with Drive pre-curve.** A broad low bell before the curve reproduces
   the measured +4.8 dB small-signal lift at Drive 0 and +11.5 dB at 100 %, and its compressing
   away at high Drive as the sweep shows. Cost: one biquad per side retuned while Drive glides.
5. **The compressor's constants are fitted through the drive stage.** The compressor alone is
   threshold about −20 dBFS, ratio 3.5 : 1 and +11.1 dB makeup; with our drive curve the
   measured combined static curve fits to 0.12 dB with threshold −19 dBFS and a 7.5 dB knee. Cost:
   one detector and a per-side reduction follower. The detector is peak, matching the measured
   triangle/peak level readings; stereo linking is not used because the measured left/right gains
   differ (the original's detector is per channel).
6. **Crunch is a band-limited tanh replacing the band.** A 100 Hz–8.8 kHz band with one
   critically damped biquad section per edge, shaped by a tanh with amount-dependent gain and
   ceiling, reproduces the small-signal +8.5/+13.3 dB (including the default +2 dB), the −12 dBFS
   sweep's +6.0/+9.8 dB mid-band lift, the low roll-off below 63 Hz and high roll-off above
   8 kHz, and the odd harmonics. Two Butterworth sections per edge turned the band's phase by
   180 degrees at the edges and cut an 8 dB hole at 107 Hz when added to the direct signal, so
   each edge is one section whose phase never turns that far while it still has level. Cost: two
   biquads per side while Crunch is above zero; skipped at 0. The alternative, an additive
   parallel waveshaper, was about 1 dB off the static curve; an all-pass Linkwitz-Riley split
   would colour the direct path at Crunch 0 and at Dry/Wet below 100 %.
7. **Boom is a resonant high-pass with two low-passes, not a plain band-pass.** The measured
   branch is steep on both sides (±24 dB/octave) and cuts the low end below resonance by
   cancellation, unlike a 2nd-order band-pass (6 dB/octave). The cascade reproduces the measured
   Q (16, 33 and 74 at Decay 0, 50 and 100 %), the peak `Q·Boom³` height (about +33 dB at Boom
   100 % and +17 dB at 50 %), and the steep skirts near the tuned frequency, with `Q` set by
   Decay and Boom narrowing the peak. Cost: three biquads per side while Boom is in use; skipped
   at Boom 0. Alternative turned down: a single 2nd-order band-pass with Q = Decay Q and gain
   Q·Boom³ (simpler, but its shallow skirts lifted the 100–500 Hz range and did not cut below
   resonance as measured).
8. **The panel is drawn in Rust and the Bass Meter reads the Boom branch; Force To Note waits.**
   Force To Note is a button, not a parameter in the dump, and changes no stored value, so it is
   not built (the GO+ button of the observed strip has no counterpart). The panel's own layout,
   colors and meters are SDK drawing controls and readouts (Panel above); the Bass meter shows
   the resonator branch's peak, which is audible when Boom Audition is off and reads zero when
   Boom has not been used. Cost: the canvas's drawings and the three peak meters per frame. A
   note-name display for Boom Freq can be added later without changing parameters.
9. **The transient shaper is a fast/slow envelope differential designer.** The note describes
   the original as a gain driven by the difference of a fast and a slow envelope, with the law
   against step size and the low-level static behaviour still open. This device implements that
   structure with its own envelope times and gain law: steady tones are untouched at every level,
   both signs lift an onset, positive holds up a loud-to-quiet tail and negative cuts it. Cost:
   two followers and a low-pass split per side while Transients is non-zero; skipped at 0.
   The measured staircase below −30 dBFS (large low-level deviations) is not reproduced; see
   Known differences.
10. **Decay only moves the resonator.** The manual says Decay also shapes the direct low end at
    Boom 0 %, but the measured runs only read Decay at Boom 100 % (where it sets Q 16/33/74).
    Our Boom 0 default is exactly the measured neutral response, and Decay's effect on the direct
    signal is left unbuilt; candidate run: the note's Measurement plan 8 at Boom 0.
11. **Dry/Wet 0 returns the input, not an all-pass of it.** The measured dry path has the same
    magnitude but a small all-pass/delay colouring at 0 % (impulse tap 0.76); ours is a bare
    wire at 0 % so the device stays zero-latency and the dry mix aligns to the sample. Cost:
    the 0 % impulse peak differs from the original's by 2.4 dB while the magnitude response is
    flat as measured.

## Known differences

- **Transients** matches the measured signs and times of the bursts and leaves steady tones
  alone, but its staircase behaviour at low levels and exact envelope law differ (the note's
  Measurement plan 6 left both open). The original's static staircase below −30 dBFS shows
  gains from +14 dB to −17 dB at ±100 %; ours leaves steady tones unchanged below −30 dBFS and
  moves gain only during level changes. The original's release tail is held up longer; ours uses
  a 1.5 s slow release to hold the tail.
- **Drive curves** are tanh fits, not measured lookup tables: the static gain curves match to
  about 0.2–0.5 dB in the measured range, but the last few dB near a 0 dBFS input (output peak
  and high THD at full Drive) and the Hard bass boost shape between the measured points are
  approximations. Medium at 100 % drive is the most saturated and differs most in THD.
- **Boom** has the measured centre frequency, Q versus Decay, peak height versus Boom, steep
  skirts and low-end cancellation, but its exact magnitude in the transition bands and the
  Audition branch's far-away level are approximations (the measured filter's sweep response is
  affected by its own long ring; our noise-scale tests match the slope within about 2–3 dB).
- **Force To Note** is not built; Boom Freq is always free in hertz. The panel follows the
  observed strip's arrangement in Suhina's theme palette and accent color rather than copying its
  artwork or colors, and its **Bass Meter** scale and ballistics are our own (the resonator
  branch's peak over −60 to +6 dBFS); the observed meter's calibration was not measured.
- **Decay at Boom 0 %** does not shape the direct low end (only the resonator's Q is modelled).
- **Trim's control travel** follows Suhina's `Scale::Gain` law (silence at −70 dB at the bottom,
  0 dB at the top, and about −35 dB at mid-travel), rather than the observed device's own
  non-linear dB taper (about −20 dB at mid-travel). The stored dB values and range are the same,
  so presets and import keep their values.
- **Drive Type changes** crossfade over 20 ms; the original's switching behaviour was not
  measured (candidate run: the note's edge cases). All other changes ramp over 20 ms.
- **The Transients parameter's unit** is plain (`-1` to `1`, shown as `0.00`), matching the
  observed API display and the strip's readout; the note mentions the panel might show percent,
  which was not measured.
- **Sample rates** above 44.1 kHz were not measured against the original; the filters are
  designed at the running rate (bilinear prewarp on Damp, cookbook biquads elsewhere), so they
  behave at the same frequencies and times at every rate. No latency or oversampling is added at
  any rate.

## Cost

One instance at its defaults: about 0.30 % of one core at 48 kHz (60 s of stereo rendered in
0.182 s, release build, Apple M-series), inside the 1 % budget. All features on at once (Comp,
Medium Drive 80 %, Crunch 50 %, Transients 50 %, Boom 80 %, Hard) render 60 s in about 0.78 s
(1.3 % of a core), still cheap for a bus; the default skips Comp, Crunch, Transients, Boom and
the Hard filter, and caches the tone/drive/resonance coefficients when their controls rest.

## Tests

`devices/drum-enhancer/src/tests.rs`: the device contract (`device_api::conformance`); default and
minimum Drive small-signal gains; Drive Type gains, odd symmetry, Hard's bass lift and its
crossfade when switching Drive Type; the fixed compressor's makeup, compression, Trim-before-comp
and per-side detection; Crunch's mid-band lift, band edges without holes and odd harmonics; Damp's
−3 dB corner and first-order slope; the transient shaper's onset lift, steady loud part, and
positive/negative tail; Boom's frequency, peak and Audition, and Decay's ring time; Dry/Wet
linearity, Output on the wet side only and Trim silence; Damp and Boom Freq reaching their targets
after a glide; Drive Type changes during a fade following in turn without a jump.
`devices/drum-enhancer/src/panel_tests.rs` tests the panel's layout (every parameter placed, no
active controls overlapping, no caption layer covered by a control drawing, and percent readouts
bound for typed values); `tests.rs` checks the Bass and Out meter readouts.
`crates/als/src/devices_tests.rs` tests the import: every stored value in our units, silent and
clamped gains, and an unknown Drive Type noted and left out.
