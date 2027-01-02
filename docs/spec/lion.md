---
description: The built-in Lion multi-stage saturation and coloring effect - its parameters, routings, twelve shapers, nine filters, tone and color compensation, feedback, modulation matrix, compressor and output, how Live's Roar imports into it, and how close it comes
read_when: lion, roar, multi-stage saturation, shaper, soft sine, digital clip, bit crusher, diode clipper, tube preamp, rectifier, polynomial, fractal, tri fold, noise injection, shards, tone tilt, color compensation, multimode filter, dispersion, feedback delay, modulation matrix, importing Roar, presets
type: spec
status: current
last_verified: 2027-01-02
covers:
  - devices/lion/**
  - presets/lion/**
  - crates/als/src/devices.rs
  - crates/dsp/src/noise.rs
  - crates/dsp/src/biquad.rs
---

# Lion

Suhina's `lion` (`devices/lion`): a stereo multi-stage distortion and coloring effect with an
input drive, a tilt tone control, three shaper-and-filter stages in seven routings, a mirrored
tone compensation, a feedback loop, two LFOs, an envelope follower, a noise source with a
36 by 4 modulation matrix, a soft-knee compressor, output gain with a hard clipper and a
dry/wet mix. It is designed so that Live's Roar imports into it parameter for parameter
([`device-import.md`](device-import.md)).

- **Observed with:** Live 12.4.6 and 12.4.7, 44.1 kHz. The controls, their ranges, defaults and
  stored elements are taken from Live's parameter dump and a saved set; the sound from the
  behaviour runs in the device-specs repository (`live-12/audio-effects/29.33-roar.md`,
  `devices/29.33-roar/`), analysed as measurements, not code.
- **Sources:** the published Live 12 Reference Manual and public descriptions (what the
  controls are for) and the measurements above (how they respond). The shaper formulas, tone
  model, filter forms, loop, modulation sources and compressor below are our own design.

## Parameters

Values are plain values in their unit (ADR 0004). Ids are stable. Defaults are Live's freshly
loaded preset values. There are 236 parameters: 92 controls and 144 matrix cells.

### Input, stages, feedback, global and sidechain

| Id | Name | Range | Default | Unit, scale |
|---|---|---|---|---|
| `drive` | Drive | −24 – +24 dB | 0 dB | dB, linear |
| `toneAmount` | Tone Amount | −100 – +100 % | 0 % | percent, linear |
| `toneFrequency` | Tone Frequency | 80 Hz – 2 kHz | 180 Hz | Hz, log |
| `color` | Color Compensation | off/on | off | toggle |
| `blend` | Blend | 0 – 100 % | 50 % | percent, linear |
| `lowCrossover` | Low/Mid Crossover | 20 Hz – 5 kHz | 200 Hz | Hz, log |
| `highCrossover` | Mid/High Crossover | 200 Hz – 18 kHz | 2 kHz | Hz, log |
| `routing` | Routing | Single, Serial, Parallel, Multi Band, Mid Side, Feedback, Delay | Multi Band | choice |
| `stageNOn` (N = 1–3) | Stage On | off/on | on | toggle |
| `stageNShaperOn` | Shaper On | off/on | on | toggle |
| `stageNShaperType` | Shaper Type | Soft Sine, Digital Clip, Bit Crusher, Diode Clipper, Tube Preamp, Half Wave Rectifier, Full Wave Rectifier, Polynomial, Fractal, Tri Fold, Noise Injection, Shards | Soft Sine | choice |
| `stageNShaperAmount` | Shaper Amount | 0 – 100 % | 0 % | percent, linear |
| `stageNShaperBias` | Shaper Bias | −1 – +1 | 0 | plain number, linear |
| `stageNShaperLevel` | Shaper Level | −24 – +24 dB | 0 dB | dB, linear |
| `stageNFilterOn` | Filter On | off/on | on | toggle |
| `stageNFilterType` | Filter Type | LP, BP, HP, Notch, Peak, Morph, Comb, Resampling, Dispersion | LP | choice |
| `stageNFilterFrequency` | Filter Frequency | 20 Hz – 20 kHz | 16 kHz | Hz, log |
| `stageNFilterResonance` | Filter Resonance | 0 – 1 | 0.1 | plain, linear |
| `stageNFilterMorph` | Filter Morph | 0 – 1 | 0 | plain, linear |
| `stageNFilterPeak` | Filter Peak Gain | −12 – +12 dB | 0 dB | dB, linear |
| `stageNFilterPre` | Filter Pre | off/on | off | toggle |
| `feedbackAmount` | Feedback Amount | 0 – 100 % | 0 % | percent, linear |
| `feedbackTimeMode` | Feedback Time Mode | Time, Synced, Triplet, Dotted, Note | Time | choice |
| `feedbackTime` | Feedback Time | 1 – 500 ms | 18.2 ms | seconds, log |
| `feedbackSynced` | Feedback Synced Rate | 1/128 – 1 | 1/16 | choice |
| `feedbackNote` | Feedback Note | MIDI 12 – 84 | 33 | key |
| `feedbackFrequency` | Feedback Frequency | 50 Hz – 18 kHz | 1 kHz | Hz, log |
| `feedbackWidth` | Feedback Width | 0.5 – 9 | 8 | octaves, linear |
| `feedbackInvert` | Feedback Invert | off/on | off | toggle |
| `feedbackGate` | Feedback Gate | off/on | on | toggle |
| `compAmount` | Compression Amount | 0 – 100 % | 25 % | percent, linear |
| `compHighPass` | Compressor Sidechain High-Pass | off/on | on | toggle |
| `output` | Output | −48 – +12 dB | 0 dB | dB, linear |
| `mix` | Dry/Wet | 0 – 100 % | 100 % | percent, linear |
| `hiQuality` | High Quality | off/on | off | toggle |
| `globalModAmount` | Global Modulation Amount | 0 – 200 % | 100 % | percent, linear |
| `sidechainOn` | External Sidechain | off/on | off | toggle |
| `sidechainGain` | Sidechain Gain | −60 – +24 dB | 0 dB | dB, linear |
| `sidechainMix` | Sidechain Mix | 0 – 100 % | 100 % | percent, linear |

### Modulation sources and matrix

Two LFOs each have `Rate Mode` (Free, Synced, Triplet, Dotted, Sixteenth; default Synced),
`Rate` (0.01–10 Hz, default 1 Hz), `Synced Rate` (10 choices 1/64–8, default 1), `Sixteenth`
(1–64, default 8), `Wave` (Sine, Triangle, Square, Ramp Up, Ramp Down; default Triangle),
`Morph` (−1–1, default 0) and `Smooth` (0–1, default 5 %). The envelope follower has Attack
(0–100 ms, default 1 ms), Release (10 ms–3 s, default 100 ms), Envelope Hold (default on),
Threshold (−70–0 dB, default −70 dB standing for −∞), Gain (0–36 dB, default 0 dB), Frequency
(50 Hz–18 kHz, default 1 kHz) and Width (0.5–9, default 8). Noise has Rate Mode (default
Synced), Rate, Synced Rate (default 1/4), Sixteenth (default 4), Type (Simplex, Wander,
Sample & Hold, Brown; default Simplex) and Smooth (default 5 %). Their ids follow the same
camelCase pattern (`lfo1Rate`, `envAttack`, `noiseType`).

The 144 `mod{Target}{Source}` parameters are one cell per target and source. A
cell runs from −1 to +1 (full normalized range per unit) and is bipolar. Targets are Input,
Tone Amount, Tone Frequency, Blend, Dry/Wet, each stage's Amount, Bias, Level (`Trim`),
Frequency, Resonance, Morph and Peak Gain, Feedback Amount, Bandwidth, Frequency and Time,
LFO 1/2 Morph and Rate, Noise Rate and Output. Sources are LFO 1, LFO 2, Env and Noise (in that
order in the `mod…` id).

## Behaviour

Per frame, in stereo:

```text
input + feedback_return ─► Drive ─► drive limiter ─► Tone ─► routing of stages 1..3
  (routing dependent)                                           │
  ┌─────────────────────────────────────────────────────────────┘
  ▼
Color Compensation ─► Compressor ─► Output Gain ─► hard clip ─► DC blocker ─► Dry/Wet ─► out
                      │
                      └─► feedback loop (band-pass, delay, invert, gate, amount) ─► back to the input
```

- **Drive and tone.** Drive is a gain. A stereo-linked level limiter follows it: above 0 dBFS
  the level is shaped by `2.96·ln(1 + 0.185·level)` dB, which matches the measured compression
  of driven peaks while leaving quiet signals linear. Tone is two cookbook shelves at one corner
  whose frequency is `50.3·sqrt(Hz)` and whose slope rises with the log of the frequency:
  low shelf `−12·amount` dB and high shelf `+12·amount` dB. For positive amounts from 8 % upward
  a first-order high-pass at `200·amount` Hz adds the measured low cut that deepens to DC; below
  8 % the high-pass and its fitted compensating shelf are both left off, so Color Compensation
  stays flat. Color Compensation runs the shelves' exact inverse (two `Emphasis` pairs) and the
  fitted low-shelf approximation of the high-pass inverse after the stages; with it on the
  measured response is flat.
- **Stages.** A stage is filter-before-shaper and/or shaper-then-filter as `Filter Pre` chooses,
  followed by the shaper level. The shaper level applies whenever the stage is on, whether or not
  the shaper is. `Stage On` bypasses a stage except in Multi Band, where its band
  is silent as measured. The filters are state-variable filters (LP, BP, HP, Notch, Peak and
  Morph with its LP/BP/HP/Notch cycle), with Q `0.5 + 1.93·resonance`; band-pass and the BP point
  of Morph carry the Q peak measured for the Band Pass type. Peak is a bell of `Peak Gain` dB.
  Comb is a feed-forward comb at `sr/(2·frequency)` with delayed coefficient
  `g = 1.09·resonance` and output `(x + g·delayed)/(1 + g)`; Resampling is a
  zero-order sample-and-hold at `filterFrequency`; Dispersion is a chain of four second-order
  all-pass sections around the frequency with Q rising with resonance.
- **Shaper curves.** Twelve bounded curves our own formulas approximate the measured shapes:
  Soft Sine a sine plateau scaled by `1/(1 + amount)`, Digital Clip a clamp at a similar
  level, Bit Crusher a mid-riser quantizer with a μ-law compander and 2–7 steps per polarity
  (4–14 levels, with exact zero silent), Diode Clipper
  a smooth symmetric tanh, Tube Preamp an asymmetric tanh, Half and Full Wave Rectifier a
  tanh rectifier, Polynomial a bounded cubic, Fractal a sum of three folded harmonics, Tri Fold
  a triangle wavefolder, Noise Injection a Soft Sine with level-proportional stereo noise and
  Shards a time-varying stereo triangle folder. Amount raises the gain into the curve by 32 dB
  per unit above the measured 50 % point; Bias offsets the raw curve domain by 2.08 per unit,
  and a 20 Hz DC blocker follows every shaper. Shapers run at four times the rate when High
  Quality is on; otherwise they run at the project rate. With High Quality, Shards' time and
  Noise Injection's frame index advance at that four-times rate as well.
- **Routings.** Single uses stage 1. Serial is `blend·s1 + (1−blend)·s2(s1)`; Parallel is the
  same blend of `s1(x)` and `s2(x)`. Multi Band splits with two 24 dB/octave Linkwitz-Riley
  crossovers, phase-aligns the low band through an all-pass at the high crossover, and sums the
  three bands. Mid Side processes `(L+R)/2` and `(L−R)/2` with stages 1 and 2 and decodes with
  the same blend weights, so a mono input comes out at `blend` times the processed mid (halved
  at the default 50% Blend). Feedback puts stage 1 on the input and stage 2 on the returned
  feedback signal and blends them. Delay feeds `stage1 → delay → stage2` and returns stage 2's
  output to the delay scaled by Feedback Amount.
- **Feedback loop.** For Single, Serial, Parallel, Multi Band and Mid Side, the loop takes the
  compressor's output through its band-pass (Frequency, Width in octaves), reads the delay at the
  chosen Time, Synced division, Triplet or Dotted division, or the period of the Note
  (A4 = 440 Hz), optionally inverts it, scales by Feedback Amount and the gate, and adds it at
  the input before Drive. Feedback routes that same band-passed, delayed return into stage 2
  instead of adding it at the input before Drive; Delay uses its own path described above. The tap
  subtracts the active shaper latency of the loop (the routing's shaper latency for these
  routings, stage 2's for Feedback and Delay), so High Quality keeps the chosen time and repeat
  spacing to the nearest frame; the oversampler's fractional group delay remains in each loop pass
  (see Known differences). The delay time glides over 20 ms when the mode, Synced division, Note
  or tempo changes, so the read tap does not jump. A tap shorter than two frames reads linearly
  down to the one-frame minimum, and a delay shorter than the loop latency plus one frame keeps
  that minimum. The gate holds for input and decays with a 2 s time constant; with it off the loop
  keeps circulating, and it opens again with a 10 ms time constant.
- **Switches and smoothing.** Continuous controls ramp over 20 ms. A change of a discrete switch
  (stage, shaper or filter type or enable, Filter Pre, routing, High Quality, Color or feedback
  polarity) fades the wet path out over 10 ms, applies at silence and fades it back in; the dry
  path is not faded. Applying a stage, filter, shaper or routing switch clears the affected stage
  filters, comb buffers, resampler holds and shapers, and a routing change also clears the
  route-specific crossover, feedback-band, delay and alignment history, so re-enabling a stage or
  routing does not replay audio from before it was switched away.
- **Compressor and output.** A stereo-linked soft-knee compressor after Color Compensation has
  threshold `−0.9 − 21.76·amount` dB, gain-reduction slope 0.695 (output slope 0.305, about
  3.3:1) and a 0.2 dB knee, an 11 ms attack and 30 ms release, and an optional 80 Hz high-pass
  in its detector; at Amount 0 it is bypassed. Output
  Gain is followed by a hard clip at ±1, a 5 Hz output DC blocker and the linear Dry/Wet mix
  against the unprocessed input.
- **Modulation.** Sources are the two LFOs (sine, triangle, square, ramp up = 0..1 unipolar,
  ramp down, with morph and one-pole smoothing whose time constant is `0.154·smooth/rate`
  seconds), the envelope follower (band-pass on the input or external key, power envelope with
  attack/release, threshold and gain) and the noise source. The matrix sums `cell·source` for
  each target, multiplies by Global Modulation Amount, and adds the result to the target
  parameter's normalized value before clamping. Values and cells are smoothed on an 8-frame
  control grid, so block size does not change the result. Tempo-synced sources follow the song's
  beat position while the transport plays and carry on at the tempo-locked rate when it is
  stopped. A rate modulation cell multiplies a synced source's rate by `1000^offset` (with the
  bipolar offset clamped to ±1/3, giving 10× faster or slower, so the hidden free Rate setting
  does not limit its depth) and adds a phase offset integrated over time, so it changes the
  synced source's speed smoothly in both directions without jumping its phase.
- **Sidechain.** `process_keyed` feeds the envelope follower from the key when External Sidechain
  is on: the key is scaled by Sidechain Gain, then mixed with the internal input by Sidechain
  Mix. A missing key (no key, or switched off) leaves the internal input in full. Choosing a key
  with `device.setKey` turns External Sidechain on as a parameter edit
  ([`sidechain.md`](sidechain.md) › Commands).

## Panel

Lion has a custom Rust panel (`devices/lion/src/panel.rs`): a compact canvas and an expanded
canvas (`suhina_device_registry::panel("lion")`). The compact panel keeps the
main controls in one wide row: a narrow left rail with the external-sidechain
power toggle; an input card with Drive, Tone and Color Compensation, Tone
Frequency, the Routing menu, and the Low and High crossovers; the center card with stage tabs;
a modulation strip; the feedback card; and the global compression, output and dry/wet column. The
H, M and L routing marks and the crossover fields appear only for Multi Band. All parameter ids
are hidden from the generated list and bound across the two canvases; the compact panel binds the
primary controls and every stage control shown there.

The stage tabs and `#page` select the view, shared by both canvases and kept with the project:
pages 0 to 2 are the stages, page 3 is modulation, and pages 4 to 6 are the three pages of the
modulation matrix. Stage tab names follow the routing: Low, Mid and High for Multi Band; Mid and
Side for Mid Side; Stage 1 and Stage 2 for Serial, Parallel, Feedback and Delay; and Stage 1 for
Single. A page left on a stage the routing does not use, or a saved page above 6, shows Stage 1.
On a stage page the center card shows Amount, Bias and Frequency knobs, Pre and Stage toggles, a
shaper display plotting
the selected shaper's curve from its type, amount and bias, a filter display plotting the
selected frequency response from its frequency, resonance, type, morph and peak gain, the shaper
and filter enable squares, the shaper and filter type menus, and the level and resonance fields.
The shaper display has a curve for each shaper type, with Noise Injection sharing Soft Sine's.
The expanded panel adds the stage's Filter Morph and Filter Peak Gain fields, Blend in the input
card, and High Quality in the output column.
The feedback card switches its time field between Feedback Time, Feedback Synced Rate and
Feedback Note for the selected Feedback Time Mode.

The modulation strip's page button opens the expanded panel on page 3 from the compact panel and
opens page 3 directly from the expanded panel. Page 3 lays out both LFOs, the envelope follower
and the noise source with their rate modes (free rate, synced division or sixteenths), and the
external sidechain toggle, sidechain gain and mix and Global Modulation Amount. Pages 4 to 6 each
show 12 of the 36 matrix targets and four bipolar source cells per target, with Mod and 1 to 3
page buttons. Each matrix cell shows its bipolar amount as a percentage and typing `50` sets
`0.5`. When the compact panel is left on a modulation or matrix page it shows a short hint
and an **Open editor** button that opens the expanded panel.

The controls are the SDK's own tab and page buttons for theme-styled navigation and theme-aware
custom drawings for the knobs, fields, menus, toggles and displays, using the theme's text,
control, border, display and device-series color tokens. Shaper and filter curves are
`Draw::Plot` expressions; no image assets are used.

## Import

Live's Roar (`Roar`) maps to `lion`. Automatable elements store a `Manual` value and an
`AutomationTarget` for their lane. Plain elements store `Value` directly.

| Live element | Lion parameter / conversion |
|---|---|
| `Input_InputGain`, `StageN_Shaper_Trim`, `StageN_Filter_PeakGain`, `Output_OutputGain` | linear gain to dB, clamped to the parameter's range |
| `Input_ToneAmount`, `Input_ToneFrequency`, `Input_LowMidCrossover`, `Input_MidHighCrossover`, `Input_ColorOn` | direct; `ToneAmount` is stored in −1..1 |
| `Input_Blend` | `1 − stored`: Live stores 0 for 100 / 0 (stage 1 alone) and 1 for 0 / 100; Lion's blend weights stage 1 as its own value |
| `Input_RoutingMode` (plain value) | `routing`, 0..6, default 3; unknown warns |
| `StageN_On`, `StageN_Shaper_On`, `StageN_Filter_On`, `StageN_Filter_PreOn` | toggles |
| `StageN_Shaper_Type` 0..11, `StageN_Filter_Type` 0..8 | choices, same order |
| `StageN_Shaper_Amount`, `StageN_Shaper_Bias`, `StageN_Filter_Resonance`, `StageN_Filter_Morph`, `StageN_Filter_Frequency` | direct, clamped |
| `Feedback_FeedbackAmount`, `_Time` (seconds), `_Note`, `_Frequency`, `_Bandwidth`, `_Invert`, `_GateOn`, `_TimeMode` | direct / choice |
| `Feedback_FeedbackSyncedRate` −7..0 | index `round(v + 7)` in 0..7 (1/128..1) |
| `Output_CompressionAmount`, `Output_CompressorHighpassFilterOn`, `Output_DryWet` | direct / toggle |
| `AudioSideChain/RoutedInput/Volume`, `AudioSideChain/DryWet` | `sidechainGain` (linear gain to dB, clamped −60–+24 dB), `sidechainMix` (direct, clamped 0–1) |
| `GlobalModulationAmount`, `ModulationSources_LfoN_*`, `ModulationSources_Envelope_*`, `ModulationSources_Noise_*` | direct; synced rates −6..3 → index `round(v + 6)` in 0..9; `Envelope_Threshold` 0..1 maps to `40·log10(v)` dB (−inf → −70 dB); `Envelope_Amount` linear gain to dB clamped to 0–36 dB (zero or less → 0 dB) |
| `HiQuality` (plain flag) | `hiQuality` |
| `ModulationMatrix_<Target>_<Source>` (plain value, nonzero) | `mod<Target><Source>`, clamped −1..1; `ModulationMatrix_Blend_*` cell signs are turned around with Blend |

The [calibration set](als-corpus.md#lion-calibration-set) saved in Live 12.4.7 has all seven
routing values. It sweeps stage 3's shaper (0..11), its filter (0..8) and the feedback time
mode (0..4) with `EnumEvent`s. The synced feedback rate uses `FloatEvent`s from −7 to 0
even though Lion takes a choice. The two Feedback Note lanes also use `FloatEvent`s.
One goes from 12 to 84 in a single rising segment, the other visits 12 through 17 on
successive points. In Note mode, keep the MIDI numbers as stored. With middle C at C3,
12 is C−1, 53 is F2 and 84 is C5. The first and last are the limits, six octaves apart.
The device's user name is free text and has no bearing on the range.
The set establishes the stored indices but does not label each choice or measure its sound.

For Lion's whole-number controls (Feedback Note and the three Sixteenths controls), round
the manual value and keep the lane's points in range with any fractional part intact.
This follows [whole-number automation](automation.md#lanes-and-points), so splitting a ramp
at a fractional value leaves the same ramp. The calibration set itself has integral points.

`AudioSideChain/OnOff` on produces a warning and is not mapped (its DryWet and RoutedInput Volume
still map to `sidechainMix` and `sidechainGain`); `Feedback_FeedbackNoteSource` nonzero warns that
MIDI feedback pitch is not imported. View-state elements and
`SteppedDiscreteParameterModulation` are ignored. The audio sidechain in Suhina is only reachable
through `process_keyed`, not from a Live Set's routing.

## Decisions

1. **Tone model.** Two shelves with a frequency- and slope-dependent corner plus a positive-only
   high-pass, fitted from the measured responses; it matches them to about 0.15 dB and Color
   Compensation cancels it with exact `Emphasis` inverses and a fitted shelf. A true inverse of
   the high-pass would be an unstable integrator, so the shelf approximation is used.
2. **Shaper quality.** The twelve curves are own bounded formulas matched to the measured
   small-signal gains, saturation levels and harmonic character, not fitted tables. High Quality
   runs the shapers through the 4× IIR half-band oversampler; the default path stays at the
   project rate, as measured. This keeps the common instance cheap and clean enough; exact curves
   would need much larger models.
3. **Filter blocks.** `dsp`'s state-variable filters give LP/BP/HP/Notch/Peak/Morph with
   modulation-safe sweeps; new cookbook slope shelves and all-pass coefficients were added to
   `crates/dsp/src/biquad.rs`, and `crates/dsp/src/noise.rs` holds the seeded noise sources.
4. **Compressor and drive limiter.** The compressor is a feed-forward stereo-linked soft-knee
   compressor with linear-in-dB gain reduction; the drive limiter approximates the measured
   smooth compression of driven peaks while leaving quiet signals and the dry signal alone.
5. **Routing.** Serial, Parallel, Multi Band and Mid Side follow the measured laws; Feedback
   and Delay are wired as described from the manual and observations, since their loop tap points
   were not measured.
6. **Matrix.** The full 36 by 4 grid is exposed as parameters so imports and automation carry
   it; the cells and sources are evaluated on an 8-frame control grid rather than per audio
   sample to keep the instance light.
7. **Sidechain.** The external key feeds the envelope follower (as Roar's manual describes), not
   the compressor detector, through `process_keyed`; no MIDI feedback pitch is implemented.

## Known differences

- Shaper curves and Bias are close approximations, not the original transfer curves; exact
  curves and stateful diode/tube details are not reproduced.
- The measured non-proportional Tone Frequency pivot is represented by the fitted square-root
  corner/slope law.
- Dispersion uses four all-pass sections (the original count is unknown) and Resampling is a
  simple sample-and-hold; their measured impulse trains differ in detail.
- Feedback and Delay loop tap points and the exact loop filter gain were only partly observed.
- Synced feedback and delay times are capped at 8 s, reached at very low tempos; the panel keeps
  showing the selected note value.
- The envelope follower's Hold is a simple hold for the attack time before release, Threshold and
  Gain are approximations, and LFO Morph is a smooth wave-shaping formula rather than the
  original curve.
- Toggling High Quality resets the shaper oversamplers.
- High Quality compensates the oversampler's three-frame integer latency; the exact group delay is
  about 3.29 frames at low frequencies and grows toward Nyquist, so wet and dry can differ by a
  fraction of a frame when High Quality is on. The same fractional delay remains in each
  feedback/delay loop pass, so repeated echoes and short tuned Note delays can drift slightly
  from the chosen time (about 0.29 frames per oversampled loop shaper at low frequencies).
- MIDI feedback pitch and external sidechain routing from a Live Set are not imported; the
  side-chain controls act only through `process_keyed`.

## Stock presets

Twenty starting points ship in `presets/lion/` (CC0, ADR 0014), added with
`device.add {stock}` and listed under the browser's stock presets:

- **Gentle Glue** (Single): light Soft Sine saturation, tilt tone, Color Compensation and gentle
  compression for a mix or bus.
- **Tube Warmth** (Single): Tube Preamp with a little bias and a pre-shaper high-pass for warm
  drive.
- **Parallel Crunch** (Parallel): Digital Clip and Diode Clipper in parallel, with a tight
  low-end filter on the second stage.
- **Three-Band Lift** (Multi Band): three shapers across the low, mid and high bands for a
  frequency-weighted lift, with a light tilt and Color Compensation.
- **Wide Air** (Mid Side): Soft Sine on the mid and filtered Diode Clipper on the side for a
  wider stereo image.
- **Echo Throw** (Delay): stage 1 into a synced delay and a filtered Tube Preamp stage 2 for
  repeats that darken as they decay.
- **Resonant Loop** (Feedback): a Morph-filtered feedback loop with stage-2 frequency and morph
  moved by the synced LFO.
- **Crushed Circuit** (Serial): Bit Crusher followed by a Resampling filter and Digital Clip.
- **Moving Filter** (Single): a Morph filter whose frequency and morph sweep under a synced LFO.
- **Static Storm** (Serial): Noise Injection and Shards through a moving Morph filter, with noise
  modulating the first stage's amount.
- **Octave Spark** (Single): Full Wave Rectifier into a post-shaper Peak boost, with a light tilt
  and Color Compensation, for an octave-up fuzz lead.
- **Megaphone** (Single): Half Wave Rectifier into a resonant band-pass for a narrow midrange
  fuzz.
- **Polynomial Bass** (Parallel): a Polynomial branch with a light low-pass blended with a
  low-passed Soft Sine body, and a gentle low tilt, for warm bass growl.
- **Fractal Chimes** (Parallel): a Fractal shaper through a comb filter blended with a
  low-passed Soft Sine branch for metallic shimmer.
- **Folded Lead** (Single): a Tri Fold wavefolder through a Dispersion all-pass chain, mixed
  mostly wet, for a bright waved lead.
- **Pluck Bloom** (Single): an envelope follower moves a pre-shaper band-pass's frequency and
  the stage's shaper amount so each pluck opens as it sounds.
- **Hollow Sweep** (Parallel): synced LFO 2 sweeps two Notch filters in opposite directions
  across Soft Sine branches for a hollow, phaser-like movement.
- **Tuned Chamber** (Feedback): a feedback loop tuned with the Note time mode to MIDI note 45,
  with a band-pass in the loop and a low-passed Soft Sine stage 2 for a pitched metallic
  resonance.
- **Pulse Gate** (Single): a synced square LFO 1 moves Dry/Wet between dry and driven and
  adds a ±3 dB output pulse each sixteenth note for a chopped, rhythmic drive.
- **Solid Center** (Mid Side): Polynomial on the mid and a high-passed Soft Sine side branch,
  weighted toward the mid, to focus low end to the center and tighten the sides.

Each preset names every parameter and has a golden render (`preset-<name>.f32` in
`devices/lion/tests/golden`).

## Tests

`devices/lion/src/tests.rs` checks the device contract (`conformance_test!`), silence, the clean
bypass path, Drive and shapers, every shaper type, Bias, Tone and Color Compensation including
small Tone Amounts, all filter types, Filter Pre, Serial/Parallel/Mid Side/Multi Band, the
compressor, side-chain key, the feedback and Delay loops at their chosen time with High Quality on
and off, the sub-two-frame read helpers, the modulation matrix with LFO, Envelope, Global
amount and synced rate targets, song-locked sync phase and continuity under rate modulation and
slow synced smoothing, every routing's stability, High Quality aliasing and latency alignment,
block-size invariance, reset, sample-rate consistency and parameter-change smoothing. It also
covers clearing stage and routing history on switches, gliding synced, tempo, mode and note
feedback delay choices, opening the feedback gate smoothly, ending an Envelope Hold countdown when
Hold is turned off, the Bit Crusher's step symmetry, Color Compensation's running inverse filters
and the keyed sidechain's fallback to internal detection. `devices/lion/src/golden_tests.rs`
renders the six golden scenarios (defaults, Single Soft Sine, filter Morph, feedback, modulation
and live parameter changes) and the twenty stock presets against `devices/lion/tests/golden/`. The
crate's conformance is also run by `crates/device-registry`. Import tests are in
`crates/als/src/devices_tests.rs`, `crates/als/tests/automation.rs` and the optional
`crates/als/tests/corpus.rs`.

## Cost

No per-instance heap allocation happens while processing. Each instance allocates its state at
construction (feedback delay up to 8 s, six 35 ms comb buffers, the oversamplers and the short
latency-alignment lines); the default settings run the shapers at the project rate with the
8-frame control grid. High Quality adds 4× shaping for the active shapers. The device reports a
constant 6-frame latency regardless of High Quality (the worst case is two oversampled shapers in
series) and compensates the integer shaper latency, delaying dry and wet and aligning unequal
routing branches to it; the dry path itself stays at the fixed reported latency. The 4×
oversampler's exact low-frequency group delay is about 3.29 frames per shaper and grows near
Nyquist, so the High Quality wet path can differ from dry by a fraction of a frame. Feedback and
Delay taps subtract the loop's integer shaper latency; the oversampler's fractional group delay
remains in each loop pass (see Known differences). On one cloud core at 48 kHz in a release build,
the defaults took 2.0 % of a core and High Quality 3.8 %, against 0.44 % for Saturator on the same
core; this is above the 1 % budget the other specs use.
