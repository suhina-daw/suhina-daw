---
description: The built-in parametric EQ of up to 24 bands - its parameters, the band slots, the band types and their responses (tilts included), the cuts' slopes and the 48 dB cuts' Q, Adaptive Q, Scale, each band's stereo placement, projects saved with two curves, the panel's band column, display, band list and expanded strip, the output spectrum's analyser, how Live's EQ Eight imports into it, and how close it comes to Live's renders
read_when: eq, equaliser, equalizer, parametric eq, 24 bands, cut slope, band slots, placement, mid/side, tilt, bell, shelf, notch, cut, adaptive q, svf, EQ Eight import, Eq8, eq panel, band column, band list, expanded strip, analyser
type: spec
status: current
last_verified: 2026-12-21
covers:
  - devices/eq/**
  - crates/dsp/src/svf.rs
  - crates/ui/src/detail/eq_curve.rs
  - crates/model/src/eq_slots.rs
  - crates/dsp/src/band_dynamics.rs
  - crates/dsp/src/spectral_dynamics.rs
  - crates/engine/src/spectrum.rs
---

# EQ

Suhina's `eq` (`devices/eq`): a parametric equaliser of up to 24 bands. The device has 24 band
slots; a slot in use is a band: a low cut or high cut (12 or 48 dB/octave), a low or high shelf, a
bell, a notch, a tilt shelf or a flat tilt, with its own frequency, gain and Q and its own stereo
placement (Stereo, Left, Right, Mid or Side), and it can be switched off without leaving its slot.
It is designed so that Live's EQ Eight imports into it parameter for parameter
([`device-import.md`](device-import.md)): its curve A lands on bands 1–8, its curve B on bands
9–16, and its mode on those bands' placements.

- **Observed with:** Live 12.4.6, 44.1 kHz. The parameters (ranges, defaults, steps, stored
  elements) come from the parameter dump and a saved set; the sound from four behaviour runs,
  `eq-eight-types`, `eq-eight-bell-q`, `eq-eight-cut-q` and `eq-eight-adaptive-q` (38 cases),
  rendered in Live and analysed by the measurement harness of the Suhina device notes
  (`live-12/audio-effects/29.15-eq-eight.md` in the device-specs repository, which lists the
  runs not made yet in `measurements/29.15-eq-eight/runs.py`).
- **Sources:** Live 12 Reference Manual, 29.15 EQ Eight (what each control is for); the
  measurements above (how it sounds); the Audio EQ Cookbook (R. Bristow-Johnson) for the
  responses and A. Simper's technical papers on the linear trapezoidal state-variable filter
  (Cytomic, 2013) for the structure. Everything else is this device's own design and is marked
  as a decision below.

## Parameters

Values are plain values in their unit (ADR 0004). Ids are stable. Every band slot has twenty-two
parameters, ids `a<n><Field>` for band n = 1 … 24 (group "Band n"), indices `(n − 1) × 22 + field`.
Bands 1–8 keep the ids the EQ always had, so a project, its automation and an import address them
unchanged.

| Field | Id (band 1) | Name | Range | Unit, scale |
|---|---|---|---|---|
| 0 | `a1On` | Band 1 On | off/on | toggle |
| 1 | `a1Type` | Band 1 Type | Low Cut, Low Shelf, Bell, Notch, High Shelf, High Cut, Tilt Shelf, Flat Tilt | choice |
| 2 | `a1Frequency` | Band 1 Frequency | 10 Hz – 22 kHz | hertz, logarithmic |
| 3 | `a1Gain` | Band 1 Gain | −30 – +30 dB | decibels, linear |
| 4 | `a1Q` | Band 1 Q | 0.1 – 18, default 0.71 (1/√2) | none, logarithmic |
| 5 | `a1InUse` | Band 1 In Use | off/on | toggle |
| 6 | `a1Place` | Band 1 Placement | Stereo, Left, Right, Mid, Side | choice |
| 7 | `a1Mode` | Band 1 Mode | Static, Dynamic, Spectral | choice |
| 8 | `a1Range` | Band 1 Range | −30 – +30 dB, default −6 | decibels, linear |
| 9 | `a1Threshold` | Band 1 Threshold | −60 – 0 dB, default −24 | decibels, linear |
| 10 | `a1Attack` | Band 1 Attack | 0.5 ms – 200 ms, default 10 ms | seconds, logarithmic |
| 11 | `a1Release` | Band 1 Release | 10 ms – 2 s, default 120 ms | seconds, logarithmic |
| 12 | `a1Detail` | Band 1 Detail | 0 – 100 %, default 50 % | percent, linear |
| 13 | `a1Trigger` | Band 1 Trigger | Band, Key | choice |
| 14 | `a1Slope` | Band 1 Slope | 6, 12, 18, 24, 30, 36, 48, 72, 96 dB/oct, default 12 | choice |
| 15 | `a1AutoThreshold` | Band 1 Auto Threshold | off/on, default off | toggle |
| 16 | `a1AutoTimes` | Band 1 Auto Attack/Release | off/on, default off | toggle |
| 17 | `a1Detector` | Band 1 Detector | Band, Free | choice |
| 18 | `a1DetectLow` | Band 1 Detector Low | 10 Hz – 22 kHz, default 20 Hz | hertz, logarithmic |
| 19 | `a1DetectHigh` | Band 1 Detector High | 10 Hz – 22 kHz, default 20 kHz | hertz, logarithmic |
| 20 | `a1Tilt` | Band 1 Tilt | off/on, default on | toggle |
| 21 | `a1Soft` | Band 1 Soft | off/on, default off | toggle |

A cut's steepness is its Slope: the Low Cut and the High Cut are one type each, as steep as their
band's Slope (*Cut slopes* under Behaviour). Projects, presets and imports from before the slopes
held four cut types of fixed steepness (*Projects saved before the cut slopes*). Then:

| # | Id | Name | Range | Default | Unit, scale |
|---|---|---|---|---|---|
| 528 | `output` | Output | −12 – +12 dB | 0 dB | decibels, linear |
| 529 | `scale` | Scale | −200 – +200 % | 100 % | percent, linear |
| 530 | `adaptiveQ` | Adaptive Q | off/on | on | toggle |
| 531 | `audition` | Audition | 0 – 24 | 0 | whole number |
| 532 | `auditionLevel` | Audition Level | −30 – +12 dB | 0 dB | decibels, linear |
| 533 | `spectralWay` | Spectral Way | Low Latency, Look-ahead, Linear Phase | Linear Phase | choice |
| 534 | `spectralResolution` | Spectral Resolution | 1024, 2048, 4096, 8192 | 2048 | choice |
| 535 | `auditionKind` | Audition Kind | Range, Detector, Delta | Range | choice |

`audition`, `auditionLevel` and `auditionKind` are never stored: `device.setParam` refuses them, a
project and an import never hold them (a project or preset file that does is read without them),
and only `device.audition` sets them, through the engine
(*Audition* below). `spectralWay` and `spectralResolution` are stored like any value but have no lane: they
set the delay, which the engine reads when it builds, so setting either builds the graph anew
and an automation lane of them is refused (*Dynamic and Spectral bands* › The ways).

The gain's range is twice EQ Eight's ±15 dB, so a band can boost or cut as far as the panel's
widest range shows; everything EQ Eight stores is inside it. Gain 0 dB, Q 0.71 and Stereo
everywhere, Adaptive Q on as the parameter's default, which a project saved without the value
keeps; a new EQ (`device.add`) starts with it off, so a band's width is the Q it shows at every
gain. Bands 1–8 are in use in a new EQ, with EQ Eight's defaults (its factory
preset, its curve A); bands 9–16 are not in use and hold EQ Eight's curve B defaults, so a project
saved with two curves renders the same once curve B lands there; bands 17–24 are not in use, on,
Bell, 1 kHz:

| Band | On, type, frequency | Band | On, type, frequency |
|---|---|---|---|
| 1 | on, Low Shelf, 30 Hz | 9 | off, Low Cut (12 dB), 40 Hz |
| 2 | on, Bell, 200 Hz | 10 | off, Low Shelf, 200 Hz |
| 3 | on, Bell, 1 kHz | 11 | on, Bell, 100 Hz |
| 4 | on, High Shelf, 5 kHz | 12 | on, Bell, 500 Hz |
| 5 | off, Bell, 100 Hz | 13 | on, Bell, 2 kHz |
| 6 | off, Bell, 10 kHz | 14 | on, Bell, 10 kHz |
| 7 | off, Bell, 5 kHz | 15 | off, High Shelf, 5 kHz |
| 8 | off, High Cut (12 dB), 18 kHz | 16 | off, High Cut (12 dB), 18 kHz |

### Projects saved with two curves

Before the slots the EQ had eight bands in two curves, A (`a1…`–`a8…`) and B (`b1…`–`b8…`), and a
`mode` (Stereo, Left/Right, Mid/Side). Such a device's values move onto the slots when the project
is read (`suhina_model::eq_device_to_slots`, called by `crates/project-file`), and an EQ Eight
import goes the same way (`eq_two_curves_to_slots`):

- curve A stays bands 1–8; `b<n><Field>` becomes `a<n+8><Field>`, its automation lanes with it;
- Left/Right places bands 1–8 Left and 9–16 Right, Mid/Side places them Mid and Side, and in
  both bands 9–16 are in use; in Stereo bands 9–16 keep curve B's values but stay unused;
- `mode` is removed, and an automation lane of it becomes 24 lanes, of the bands' placements and
  In Use flags, so the routing still changes on time (`mode_lanes` in `crates/model/src/eq_slots.rs`;
  the mode was a plain value in EQ Eight, so an import never has one).

The legacy ids tell such a device apart, so no format version marks it; an EQ saved with slots
has none of them and is left as it is. The golden renders `left-right` and `mid-side` are the
renders of the two-curve EQ, unchanged.

### Projects saved before the cut slopes

Before the slopes the types were Low Cut 48, Low Cut 12, Low Shelf, Bell, Notch, High Shelf, High
Cut 12, High Cut 48, Tilt Shelf and Flat Tilt (EQ Eight's own order for the first eight). A project
of version 18 or older (`crates/project-file`), a preset of version 1 (`crates/device-registry`)
and an EQ Eight import (`crates/als`) move them onto the types as they are now with
`suhina_model::eq_legacy_type`: Low Cut 48 is a Low Cut with Slope 48 dB/octave, Low Cut 12 one
with 12, High Cut 12 and 48 likewise, and the other types their own. A lane of a band's type
(`eq_device_legacy_types`) takes the types its points are now; where its cuts' steepness differs
from the band's Slope, the Slope follows them: it is set to theirs when they are all one steepness
and the band is no cut by itself, else a lane of the Slope with the same points goes beside it.
Bands 8, 9 and 16, 12 dB cuts by default, need nothing: the default Slope is 12 dB/octave. The
golden renders are the same with the new types.

## Behaviour

Per frame: the bands placed Stereo, Left or Right run first, in band order, on the left and right
(a Stereo band on both, a Left or Right band on its side); then, only while a Mid or Side band is
heard, the signal is encoded, mid `(L + R) / 2` and side `(L − R) / 2`, the Mid and Side bands run
in band order on their part, and it is decoded again (`L = M + S`, `R = M − S`); Output is a gain
at the end. Running the left/right bands before the mid/side ones is this device's decision: it
keeps a project saved in Stereo, Left/Right or Mid/Side sounding exactly as before, and skipping
the encoding while no mid or side band runs keeps the left/right path free of its rounding. A slot
not in use and a band that is off cost nothing; a Static band of a type with gain and no gain is
skipped too (a Dynamic or Spectral band runs, since its gain can move).

- **Responses.** Every band is a state-variable filter integrated with the trapezoidal rule
  (`dsp::Svf`), mixed to give exactly the cookbook response of its type at its frequency, gain
  and Q: the 12 dB cuts are the cookbook low-pass and high-pass (Q at the corner, 1/√2 a
  Butterworth), the shelves are half way in decibels at the frequency (their Q is mapped before it
  reaches the cookbook formula, see *Shelf Q* below), the bell's Q sets the
  width between its half-gain points and its centre is the set gain at every Q, the notch is
  `(p² + 1) / (p² + p/Q + 1)`. The bilinear transform bends the responses near Nyquist as the
  cookbook ones bend; a frequency above 0.49 of the sample rate is held there.
- **Shelf Q.** A shelf is the cookbook shelf, but the Q control does not enter it directly: the
  measured shelves (12 dB at 1 kHz, Q 0.1 to 18, and the same at 100 Hz, 10 kHz, ±12 dB, +3 dB and
  +15 dB) match a cookbook shelf whose Q is `0.1687 + 0.4281 · ln(1 + Q / 0.281)`, the same for
  low and high shelves and at every gain and frequency tried (1/√2 maps to 1/√2, Q 2 to 1.06,
  Q 6 to 1.50, Q 18 to 1.96). The cookbook shelf with the Q itself overshoots by up to 11 dB at
  Q 6. The constants are a fit to the 14 measured Qs (largest error 0.004 in Q); between them it
  is an interpolation.
- **48 dB cuts.** A cut of Slope 48 dB/octave is four sections at the frequency with the Qs of an
  8th-order Butterworth filter (0.510, 0.601, 0.900, 2.563), each multiplied by
  `1 + 0.263 · ln(Q / 0.7071)` (at least 0.1): a Butterworth at the default Q, and a resonant
  corner as Q rises. The other slopes follow the same law (*Cut slopes*).
- **Tilts** (a decision of this device's own, built from the same shelves). A **Tilt Shelf** is a
  low shelf of −gain/2 and a high shelf of +gain/2 at the band's frequency, with the shelves' Q
  mapping: the spectrum tips around the frequency by the whole gain. A **Flat Tilt** is two low
  shelves of −gain/4 at 3.75 and 1.25 octaves below the frequency and two high shelves of +gain/4
  at 1.25 and 3.75 octaves above, Q 0.4: −gain/2 far below, +gain/2 far above, and an even slope of
  about the same dB per octave over the ten octaves between. Its Q does nothing.
- **Cut slopes.** A Low or High Cut is as steep as its band's Slope, 6 dB/octave for each order of
  the filter, from a first-order filter (6) to a sixteenth-order one (96): a high-pass or low-pass
  section of 12 dB for each pair of orders and, for an odd order, a 6 dB section, which is an SVF
  section whose two poles coincide (Q ½) with one cancelled by its mix
  (`SvfCoefficients::highpass_first_order`, `lowpass_first_order`). A 12 dB cut is one section at
  the band's Q, as it always was. A steeper one is a Butterworth filter of its order (section `k`'s
  Q `1 / (2 cos θ)`, θ = `(2k − 1)π / 2n` for an even order, `kπ / n` for an odd one; the 8th order's
  four as measured), each section's Q grown by `1 + 0.263 · ln(Q / 0.71)` as the 48 dB cut's always
  were, so the band's Q sharpens or softens a corner of every slope alike. The 12 and 48 dB/octave
  cuts are the cuts the EQ always had, sample for sample. A band runs up to eight sections.
- **Scale** multiplies the gain of the types with gain (0 % flat, negative inverts); cuts and
  notches have no gain.
- **Adaptive Q** multiplies a bell's Q by `1.12^(|gain| − 6)` (gain after Scale): narrower above
  6 dB of boost or cut, wider below, the same for a cut as for a boost. Shelves are not touched.
- **Changes while playing.** Frequency (in octaves), gain (in dB), Q (as its logarithm), Scale
  and Output glide over 20 ms, and a band's filters are retuned every 16 frames while they move.
  Switching a band on or off, taking its slot into use or out of it, or changing its type or
  placement fades the band in or out over 10 ms (a type or placement change fades out, swaps,
  fades in). The filters' state carries through every retune, so a sweep does not click.
- **Latency:** none, unless a band in use is Spectral (*Dynamic and Spectral bands* › Latency).

### Dynamic and Spectral bands

A band's Mode is Static (the EQ as it always was), Dynamic or Spectral. Dynamic applies to the
types with gain (the shelves, the bell and the two tilts), Spectral to the bell and the shelves; a
band of another type runs Static whatever its Mode says. A project without these parameters loads
them at their defaults, Static, so it sounds as it did; an import sets none. The dynamics are one
block of `crates/dsp` (`band_dynamics::BandDynamics`, AGENTS.md rule 8):

- **The detector** hears the sound coming into the band, or with Trigger on Key the device's key
  (its sidechain, `docs/spec/sidechain.md`; the EQ is a keyed built-in, `KEYED_BUILTINS`), on the
  band's placement (both sides of a Stereo band, linked: the louder decides; a Mid or Side band
  hears the key's mid or side). A keyed band of an EQ with no key connected hears its own sound;
  a frame the key does not cover is silence, as the compressor reads it. Through its filter: a band pass at a bell's frequency and Q, a low pass under a
  low shelf's frequency, a high pass over a high shelf's, a broad band pass (Q 0.3) for a tilt.
  With Detector on Free it hears a range of its own instead: a high pass at Detector Low and a low
  pass at Detector High (12 dB/octave each, Q 0.71; a range given the wrong way round is read the
  right way round), so a band can move with what happens elsewhere in the sound (a bell at 300 Hz
  turned down while 4 – 9 kHz is loud).
- **The follower** follows its level in dB with the band's Attack and Release (the compressor's
  `AttackRelease`). With Auto Attack/Release on, the times follow the band instead: the attack is
  two periods of the band's frequency, held to 0.5 – 50 ms (2 ms at 1 kHz, 20 ms at 100 Hz), so a
  low band does not follow its own waveform; the release is fifteen times that, at least 20 ms,
  and up to four times as long while the band keeps over its threshold (the share of time it was
  over, averaged over 0.5 s, stretches it), so a short sound lets go quickly and a held one does
  not pump. The times are worked out again every 64 frames.
- **The gain change** is none below the threshold's knee, the whole Range 12 dB over the
  threshold, and a 6 dB soft knee around it: `Range · clamp(over / 12, 0, 1)`, `over` softened in
  the knee. Negative Range turns the band down as it gets louder, positive turns it up.
- **Auto Threshold** puts the threshold over the band's own level instead of the Threshold value:
  the detector's mean square averaged over 1 s, read as the level a sine of that mean square peaks
  at, less 3 dB (the band's RMS level), and never under −60 dB (so silence moves nothing). What
  rises over the band's usual level moves it, at any playing level: a sound's onset, or a louder
  passage, is turned down hard while the average catches up, and a steady sound, its peaks 3 dB
  over its RMS, a quarter of the Range once it has. Off at first, so a
  band keeps the threshold it shows; the panel shows "Auto" in place of the threshold while it is
  on.
- **Dynamic:** the band's gain is its set gain plus the gain change, and its filter is retuned
  every 16 frames while the change moves by more than 0.01 dB. A Dynamic band with no gain of its
  own still runs, since its gain can move.
- **Spectral** (`crates/dsp/src/spectral_dynamics.rs`): the band's own filter runs as it is, and
  its dynamics act per frequency in a short-time Fourier transform run after the filters — a
  2048-frame window, an eighth-frame hop (256 frames) — so only the
  frequencies inside the band that stand out move: a resonance is turned down (or up, with a
  positive range) and the rest of the band is left alone. What stands out is decided against the
  material around it, not a fixed level, so the threshold follows the sound. For each transform:
  - *Level.* Each bin's level, of the band's placement or of the key, its power averaged over
    60 ms at 1 kHz (scaled with frequency as the times are, so about 190 ms at 100 Hz and 19 ms at
    10 kHz): partials that beat against each other (a chord of detuned saws) rise and fall by
    several dB within a few hops, and read from one transform alone their cuts jumped with every
    beat. In the filter ways (below), whose cuts come as late as the analysis is, the level rises
    at once and only falls over that time: beats read as the level of their peaks, and a resonance
    that starts is not held back by the average. Bins more than 40 dB below the frame's loudest
    (averaged) count as being at that floor,
    so silence between tones never makes a quiet tone stand out.
  - *Reference.* The mean power (in dB) of a neighbourhood on each side of the bin, a mean of
    the powers rather than of the dB, so the dips between close tones (a dense mix, a rich
    harmonic series) do not pull it down and make every tone over them stand out; the bin and
    the two next to it on each side (a tone's main lobe) left out. The reference is the mean of
    the two sides, but held no more than 12 dB below the louder side (a cliff in the spectrum),
    so a steep slope never reads as a peak. At a spectrum's edge the one side there is decides.
  - *Threshold* is the band's own level, not a bin's: the power of the bins of its placement (or
    of the key), each weighed by how much of it the band holds (or, with a free detector, by how
    much of it the free range hears: a 2nd-order high pass's power at Detector Low times a
    2nd-order low pass's at Detector High), read as a sine of that amplitude reads, so it is the
    level a Dynamic band's detector reads. With Tilt on (at first) each bin's power is weighted
    3 dB per octave around 1 kHz, so the highs trigger a little more. The band's bins move while
    that level passes the Threshold (with Auto Threshold, the band's own level averaged over 1 s
    plus 3 dB: its bins open fully 3 dB over the threshold, so at a Dynamic band's RMS level a
    steady band would lose nearly its whole Range), opening over a 6 dB knee around it (a smooth step); under it
    nothing moves, and at −60 dB the band is nearly always open. A single bin of a mix lies tens
    of dB under the band's level, so a threshold on each bin would leave a mix's band untouched.
    A Soft band has no threshold: it is open while its own level is over −90 dB.
  - *Cut.* Hard (Soft off, at first): a bin moves as a Dynamic band would, by how far it is over
    the Threshold (the whole Range 12 dB over it, in the Dynamic bands' 6 dB soft knee), its level
    being the band's raised by how much the bin rises over its reference; and only as much as it
    stands out: not at all under 6 dB over its reference, in full from 12 dB, a smooth step
    between. So with the band far over a low Threshold a resonance takes the whole Range, and the
    bins that do not stand out (a noisy spectrum's own ripple, a few dB over the mean now and then)
    stay. This is how spectral dynamics usually behave: the band is many narrow areas, each moving
    by how far it is over the threshold, up to the range, and the selectivity decides which areas
    count. Soft: how far a bin stands out alone decides, the whole Range times that same step, at
    any level, so the band behaves the same played loud or quiet (the panel shows "Soft" in place
    of the threshold); with Tilt on, the step a bin must rise to stand out is lowered by half the
    tilt's weight there (1.5 dB an octave above 1 kHz, raised as much below it). Soft is off at
    first, so a band saved before it keeps its sound.
  - *Detail* sets the selectivity. The neighbourhood is 4.5 · 2^(−d / 12.3) octaves wide in all
    and a cut spreads over 2^(−d / 2.3) octaves, d being Detail on a 0 – 10 scale: 4.5 and one
    octave at 0 % (broad humps move, wide cuts), 2.6 and a twentieth of one at 100 % (narrow
    resonances, narrow notches).
  - *Spread.* A bin's cut is the power mean (power 8, near the deepest) of the cuts the bins
    within that spread ask for, at most the Range, times how much of the bin belongs to the band
    (a band pass's power for a bell, a 4th-order low or high pass's for a shelf).
  - *Time.* Each bin follows its cut with the band's Attack and Release, set at 1 kHz and scaled
    by (1 kHz / f)^0.5 (held below 40 Hz): about three times as fast at 10 kHz, three times as
    slow at 100 Hz, so the highs follow quickly and the lows do not pump. With Auto Attack/Release
    the times at 1 kHz are 5 ms and 80 ms, the release up to four times as long while the band
    keeps asking for a cut of more than 1 dB somewhere (the share of time it did, averaged over
    0.5 s).
  - *Smoothing.* The gains are smoothed (1, 2, 1) / 4 across bins, so a notch has no hard edges.

  Every band decides from the input as it came in; the left/right bands are applied, then the
  mid/side ones. Scale multiplies the range. A transform's spectra are kept, and its bands are
  analysed one at a time over the hop that follows, evenly apart (the first a frame after the
  transform), so no audio buffer carries every band's analysis at once; a band's new cut is applied
  from the next transform on, a hop (256 frames, about 5 ms, at 2048) after what it answers. The
  levels stay powers (a sine's squared amplitude) until a bin's rise over its reference, worked out
  only for the bins the band's shape holds at least a hundredth of; each bin's attack and release
  step is kept with the band and worked out again only when its times change (the automatic
  release's stretch in eighths), and its gains as factors, so the transform's own buffer only
  multiplies.
- **The ways** (`spectralWay`, one for the whole EQ, since a device has one delay) make the cuts
  from that analysis, at a resolution (`spectralResolution`, the transform's length: 1024, 2048,
  4096 or 8192 frames; a longer one resolves narrower resonances and adds more delay; the hop is
  an eighth of it):
  - **Linear Phase** (at first) applies each bin's gain in the transform, after the filters, and
    overlap-adds the result (a square-root Hann window, analysis and synthesis): no phase change, and the transform's length of delay (2048 frames,
    about 43 ms at 48 kHz, at first). A band saved before the ways keeps this sound.
  - **Look-ahead** and **Low Latency** run the transform on the EQ's input as it comes, never
    transform back, and so analyse through a window that leans to the newest frames: a Hann's
    rising half over the first seven eighths of the transform and its falling half over the last
    eighth (the hop), as low-delay analysis windows do (speech coders' linear prediction has long
    used one). A sound that starts reads in the spectrum at half its level about a third of the
    transform after it starts (the window's half-sum point, 655 frames at 2048), where through a
    square-root Hann it takes half of it; the main lobe is as wide, the far side lobes about 30 dB
    down instead of 45. A band's own level is turned into a sine's by the window's own energy, so
    it reads the same in every way. They fit each band's cut, every hop, with up to eight bells (`spectral_dynamics::Bell`): the deepest
    point left of the cut, its centre between its bins from a parabola, its Q from the width
    between its half-depth points (held to 0.3 – 40), its shape (a band pass's power in dB) taken
    out of what is left, again until what is left is under 0.2 dB. Each new bell takes the slot of
    the old one nearest in frequency, so a bell that moves a little keeps its filter; a slot that
    falls silent stops, and one that starts sounding starts from silence. The device runs a
    Spectral band's bells as state-variable bells (minimum phase) after the band's own filter, on
    its placement. **Look-ahead** runs the whole EQ on the input delayed by the window's half-sum
    point, so the cuts are in place when what they answer arrives (655 frames, about 14 ms, at
    2048; 327, 1311 and 2623 at the other resolutions); **Low Latency** runs it on the input as it
    comes: no delay, the cuts that much late, and the attack's time more. Over a steady bed, a
    resonance 15 dB over it is cut by 3 dB 384 frames (8 ms) after it starts and by 6 dB after
    640 (13 ms) at 2048, where through the square-root Hann and a level that rises over its
    average it took 1152 and 1408 (24 and 29 ms). A Dynamic band hears its key as it comes in either way, so in the Look-ahead
    way a keyed band moves ahead of the sound it moves by the look-ahead.

  Linear Phase is the first one, not Look-ahead, though resonance suppressors usually start
  there: it applies the analysis exactly, where the bells approximate it with eight a band, and a
  band saved before the ways keeps its sound. The transform is made when the device is built
  (`Device::built`, off the audio thread), at its resolution and way, and only while a band may
  be Spectral: an EQ without one allocates none. The method is the common one of spectral dynamics
  and resonance suppression (an STFT, a reference from the neighbouring spectrum, a relative
  threshold, cuts spread across frequency, frequency-dependent timing). Eight of the values above
  are the open-source resonance-suppressor's tuning constants, rounded, and sit in snippet tags
  with its notice (`src/dsp/Suppressor.h`, `Tuning`, at
  `db2fc4ac0de1e363938c1317f57282760985800d`, https://github.com/saltyeg/resonance-suppressor,
  AGPL-3.0-only, its text in `crates/dsp/LICENSE-AGPL-3.0.txt`):

  | Value here | Its constant |
  |---|---|
  | The neighborhood's 4.5 octaves, halved every 12.3 Detail steps | `refOctBase` 4.509, `refOctSlope` 12.27 |
  | The spread's octave, halved every 2.3 Detail steps | `cutOctBase` 1.005, `cutOctSlope` 2.301 |
  | The power mean's power, 8 | `cutPower` 7.997 |
  | The 40 dB floor | `floorRange` 38.52 |
  | The 12 dB cliff | `cliffTolerance` 11.28 |
  | The time exponent, 0.5 | `freqExp` 0.545 |

  That project fitted its constants to renders of a commercial product (its README and
  `tools/fit.py`): measurements of a product's audio output, which CONTRIBUTING.md › Clean-room
  allows, not material from its code. Its reference, cliff, spread, power mean, frequency scaling
  and (1, 2, 1) / 4 smoothing of the gains are followed in idea; the stand-out step, the 6 dB
  knee, the threshold on the band's own level, the 3 dB-per-octave weighting and the left-out lobe
  are this block's own. The copy the first version of this text cited,
  https://github.com/Locbac/resonance-suppressor, is a fork of that repository. A spectral compressor's per-bin follower is
  described in van der Helm's Spectral Compressor (`src/processor.cpp` at
  `6ea9563de6bbc4477ef166c30b9b8de1ac40072b`,
  https://github.com/robbert-vdh/spectral-compressor) and a threshold curve with the peaks left
  out of its baseline in Applied Sciences 15 (6), 3038 (2025).
- **Latency.** While a band in use is Spectral the EQ's output is late by its way's delay — the
  transform's length (Linear Phase), its window's half-sum point (Look-ahead) or nothing (Low
  Latency) — and the EQ
  reports it (`Device::latency`) so the chain compensates it; an EQ with no Spectral band adds
  none. The engine reads a delay when it builds, so a band's Mode, In Use or Type change on an EQ,
  and a change of its way or resolution, takes a new graph (`crates/session`, `set_param`). An
  automation lane sets a value in the playing graph without a new one, so the EQ is built with the
  transform, and reports its delay, when a lane of a band's Mode, In Use or Type can make it
  Spectral: some value of its In Use (now or on the lane) on, with some value of its Mode and Type
  that makes it Spectral (`Device::reachable`, told each lane's values when the device is built).
  A band a lane moves to Spectral is then heard so, and the chain was compensated for it from the
  start (#1747).
- **Automation.** An EQ's lanes count toward the chain's 256 device lanes (`crates/engine`); a
  two-curve project's mode lane becomes 24 of them.
- **The live gain change** of every band (a Dynamic band's, or a Spectral band's deepest cut) goes
  to the panel as the device's readouts (ADR 0032, 128 readouts since its amendment), one per band
  in band order; after them, the first Spectral band's live cut at 100 frequencies spread over
  10 Hz – 22 kHz (`SPECTRAL_READOUTS`).
- **The live response.** Every Spectral band's cut now, at every frequency, goes to the panel as
  the device's live response (`Device::live_response`, up to `MAX_LIVE_RESPONSE` values): the
  bands' cuts summed by placement, 256 points spread over 10 Hz – 22 kHz for each of Stereo,
  Left, Right, Mid and Side (`LIVE_RESPONSE_POINTS`), each point the deepest gain of the bins
  between it and its neighbours, so a narrow notch between two points still shows. The engine
  asks a watched device for it after each block, on the row the panel's analyser claims
  (`crates/engine/src/spectrum.rs`, a table of atomics beside the rings: no allocation, and only
  while a panel watches), and the panel adds each part to the curves of the placements that hear
  it, gliding to each new response over 60 ms rather than jumping to every hop's, and asking
  for frames for the glide only while what is left of it would move the curve by half a pixel
  or more. A device inside a group is watched as one on the top level is (by its path's key,
  below), so its panel moves with what plays too.

### Audition

While a band is held to listen (the panel's listen button, or its dot while the Audition switch
is on), the EQ plays that band alone. What it plays is `auditionKind`, which `device.audition`'s
optional `listen` sets (`range`, `detector` or `delta`, kept until another is given; the arrow at the
right of a listen button opens its menu, "Listen to", panel state for all its bands, and the listen buttons carry
"D" or "Δ" while it is not the range):

- **Range** (at first): only the range that band works on, without its boost or cut: a band pass at
a bell's or notch's frequency and Q, at a shelf's or tilt's frequency with Q 0.71; for a low cut
what it removes (a low pass at its frequency), for a high cut a high pass. It runs on the band's
placement (a Left band's range on the left only, a Mid band's on the mid, and so on), fades in and
out over 10 ms, and follows the band while it is dragged.
- **Detector**: what a Dynamic or Spectral band's detector hears — the sound (or, for a keyed
  band with a key connected, the key) through its detector's filter: a band pass at a bell's
  frequency and Q, a low pass under a low shelf's frequency, a high pass over a high shelf's, a
  broad band pass for a tilt, or a free range's high pass and low pass.
- **Delta**: what a Dynamic or Spectral band removes (or adds, for a positive range): a Dynamic
  band's filter at its set gain less the one its moving gain gives, beside it on the same sound; a
  Spectral band's own filter less it with its bells (the filter ways), or in the Linear Phase way
  each bin of what came in times one less the band's gain there, overlap-added beside the output
  in its own transform, so the output and the delta of the one band make the input again.
- A Static band has no detector and removes nothing: it plays its range whatever is asked.

Whatever it plays comes as late as the EQ's output and on the band's placement. It plays at a listening level, 0 dB at
first: `device.audition`'s optional `level` (−30 to +12 dB, kept until another is given) sets it,
gliding, and a vertical drag on a listen button gives it (a tenth of a dB a point, up louder,
shown at the top of the range heard). While a band is heard alone the other bands' dots and the
curves dim to a third of their strength. While a band in use is Spectral, the range
is read from the input as late as the EQ's delay makes the output (the transform's length in the
Linear Phase way, the window's half-sum point in the Look-ahead way), so the band heard alone stays in time with
the other tracks. `device.audition` (track, device, band 1–24 or 0) sends
the band to the playing engine as the device's `audition` parameter without touching the project:
nothing is saved or undone, and a new graph plays the whole EQ again. An EQ inside a device group
is reached as a message to the device inside it (`MIXER_NESTED`: its group's number, its branch,
its place there and the parameter), so it is heard alone as one on the track's own chain is. Without a player nothing is heard, and the panel
sends nothing. A panel that stops being drawn while a band is held (the track changes by a key)
lets the band go: the window sends band 0 that frame.

## Import

Live's EQ Eight is the element `Eq8` ([`als-format.md`](als-format.md) › Devices).
`crates/als/src/devices.rs` maps it:

| Element | Stored | Suhina |
|---|---|---|
| `On` | true/false | the device's on/off |
| `GlobalGain/Manual` | dB | `output` |
| `Scale/Manual` | a fraction, 1 = 100 % | `scale` |
| `AdaptiveQ/Manual` | true/false | `adaptiveQ` |
| `Mode@Value` (plain, on the device) | 0 Stereo, 1 L/R, 2 M/S | the placements of bands 1–16 (*Projects saved with two curves*) |
| `Bands.n/ParameterA/…`, `Bands.n/ParameterB/…` (n = 0 … 7) | | band n + 1, band n + 9 |
| `…/IsOn/Manual` | true/false | `…On` |
| `…/Mode/Manual` | 0 … 7: Low Cut 48, Low Cut 12, Low Shelf, Bell, Notch, High Shelf, High Cut 12, High Cut 48 | `…Type`, and a cut's `…Slope` (12 or 48 dB/octave): `eq_legacy_type` |
| `…/Freq/Manual`, `…/Gain/Manual`, `…/Q/Manual` | Hz, dB, Q | `…Frequency`, `…Gain`, `…Q` |

An envelope on a band's `Mode` becomes a lane of its Type, and of its Slope where the cuts differ in
steepness ([als-format.md](als-format.md) › Automation › Suhina).

A type or mode outside its list is left at the default with a warning. `Precision` other than 0
(Live's oversampling option) is noted with a warning and not used (Decisions 3). The Edit
switch, Audition, the analyser's settings and `SelectedBand` are about the panel and are not
read; `AdaptiveQFactor` (1.12) and `AdaptiveQAffectsShelves` (false) are the constants above.

## The panel

The EQ's panel (ADR 0021 › Amendment: device panels for built-in devices) is a canvas 560 × 168 px
(`devices/eq/src/panel.rs`) and an expanded strip. Everything that follows the bands is one
host-drawn widget (`Widget::EqCurve`, `crates/ui/src/detail/eq_curve.rs`) that lays itself out
from the rectangle it is given; the globals are the SDK's own controls. The panel follows its room:
where the detail area is taller than a compact panel (a clip's devices, the area dragged taller),
the panel takes the area's height and the widget's column, display, band list and meter run down
to its bottom, while the globals keep their places and sizes (`device_canvas::follows_room`). The parameters stay the
device's: an edit of one value is one `device.setParam` command, the same one a generated list
writes, and an edit of several in one frame (a group of bands dragged, a band drawn in) one
`device.setParams`; the edits of one gesture (a drag, a new band) are one undo step. The command's `device` is the
device's full address — the index on the track, or its path through device groups ("2/1/0") — so
an EQ inside a group is edited where it is; the panel's widget ids and its state are keyed to that
path too, so two devices never share either.

Measurements in canvas px, `[x, y, w, h]`:

- **The band column** `[2, 2, 92, 164]`, in rows (positions relative to it): the selected band's
  number in its colour `[2, 2, 22, 18]` (a click switches the band on or off — the number is its
  power button —, a right click lists the bands in use to pick another), on/off beside it
  `[26, 2, 20, 18]`, previous and next
  `[50, 2, 19, 18]`, `[71, 2, 19, 18]`; the shape menu `[2, 22, 88, 18]` (the type's glyph and
  name, a cut's with its slope, "Low Cut 48"; the menu lists the types and, for a cut, its nine
  slopes under them); the placement menu `[2, 42, 38, 18]` (its name in its colour), listen `[42, 42, 26, 18]`
  (the listen mode's switch, and at its right an arrow that opens "Listen to": the band's range,
  what its detector hears, what it removes, the last two for a Dynamic or Spectral band) and delete
  `[70, 42, 20, 18]`; the mode's menu `[2, 62, 64, 16]`
  (the mode written out, Static, Dynamic or Spectral, in the band's colour; the menu lists the
  three, a mode the type cannot take dimmed, then, for a Dynamic or Spectral band only, under
  "Dynamics": "Detector hears the sidechain", "Auto threshold", "Auto attack and release", "Free
  detector range" and, for a Spectral band, "Tilt" and "Soft", each a switch of its parameter; picking Dynamic or Spectral
  shows the dynamics' dials) and the dials' switch `[68, 62, 22, 16]` (between the main dials and
  the dynamics' dials, for a Dynamic or Spectral band; while the dynamics take more rows than the
  column has, it steps through their pages first); then three dials (more in a taller panel, one
  for each 28 points), cells
  `[2, 80 + 28·i, 88, 27]`, each a dial at the left with its caption and value beside it (9.5 pt):
  Frequency, Gain and Q (for a cut, Slope in the Gain's place: stepped from one slope to the next,
  the arrows a slope a press, a slope typed in dB/octave landing on the nearest one), or with the
  dynamics shown Range, Threshold, Detail (a Spectral band), Attack and Release, then a free
  detector's Low and High, as many as fit, page by page. A threshold the band does not use reads
  "Auto" (Auto Threshold) or "Soft" (a Soft Spectral band), an attack or release "Auto", dimmed;
  a free range's Low and High are dimmed while the detector follows the band. The card's Gain and the
  band list's Gain cell are a cut's Slope the same way. Every dial drags like every value in a panel (Shift for precision, for what is moved while it
  is held, so pressing it in the middle of a drag never makes the value jump; double-click
  resets); a click makes it the active value (#707's `value_keys`): the arrows step it, and a
  typed value is set with Enter — a frequency also as a note ("A4", "D#5 +13", "Bb3") or in "k"
  notation ("6k3" is 6.3 kHz), attack and release in ms, Detail in percent — and Escape or a click
  elsewhere lets it go. A dial whose band is off, the Gain of a type without gain, or a dynamics
  dial of a Static band is dimmed. With no band selected the column stays and reads "No band
  selected", so the display keeps its width.
- **The display** `[98, 2, 384, 164]`: frequency 10 Hz – 22 kHz logarithmically, gain ± the
  display's range (3, 6, 12, 15 or 30 dB, or one typed from 1 to 30 dB; 15 at first), a dB line
  at every multiple of the smallest of 0.5, 1, 2, 3, 6 and 10 dB that makes at most four on each
  side and at the range's ends, the decades and the lines between them, labels at 50 … 10k. The
  range button on its top right steps to the next range of the list; a right click on it lists
  them and takes a typed one. A gain dragged or set past the range widens it. The curves:
  - the main curve, the stereo bands' summed response, the one strong line, in the accent colour;
  - for each placement with a band that is heard, the curve that side hears (the stereo bands and
    its own), thin and faint under the main curve, in the placement's colour: Left blue, Right
    pink, Mid yellow, Side violet; the selected band's placement's curve is a little stronger;
  - the selected band's own response, filled faintly from 0 dB.

  Every curve is the device's own filter sections (`band_sections`, `spectral_parts`) evaluated
  at 48 kHz: the drawing is the device's maths, never a second copy of it. Each heard band's
  response is computed once a frame and the curves are its sums, so more curves cost little. The
  curves are drawn only inside the curve's area: a curve past the display's range leaves it
  rather than lying along its edge.
- **A Dynamic or Spectral band's reach.** Whether or not sound plays, a faint curve in orange
  (violet for Spectral) shows the band's side with the whole range applied — a Dynamic band at its
  gain plus its range, a Spectral band with every part moved by its range — and the area between
  it and the curve is filled.
- **Dots.** One numbered dot per band in use, in the band's own colour (hues spread around the wheel
  slot by slot, `band_color`), at its frequency and gain
  (after Scale) — for the cuts and the notch on the 0 dB line; a band that is off has a dashed
  ring. The selected bands' dots are filled and ringed in one colour of the theme's,
  `eq-band[selected]`'s `accent-color` (by default the selection's, `--selection`), the band's
  number in the ink that reads on it; a selected band that is off keeps its dim fill with a dashed
  ring of that colour. The dots are drawn bands that are off first, then those that are on, the selected band
  last, and the dot on top takes a click: of two dots in one place (a new EQ's bands 4 and 7 both
  sit at 5 kHz and 0 dB) a click picks the band that is heard, or selected. Dragging moves the frequency, and the gain where the type has one (Shift for precision, from where it is pressed), the
  dot staying under the pointer whatever Scale is (the drag's dB are divided by Scale, as are a
  double-click's gain and a drawn curve's, and the display widens for the gain as drawn);
  dragging a band that is off turns it on. A click or a drag start selects the band; Alt+click
  switches it on or off; a double-click selects it and readies its Frequency on its card for
  typing (what is typed next goes there, Enter sets it); the wheel over it sets its Q (12 % a notch, 3 % with Shift; on a cut it steps the slope, and Shift with it sets the Q; the notches
  are counted from the wheel's own events, not from smoothed scrolling, and a step that changes
  nothing is not an edit);
  a right click opens its shape menu; Alt and the wheel set its dynamic range (0.5 dB a step),
  making a Static band Dynamic. Hovering or dragging a dot shows the band's card over it, 124 × 64,
  or where that would cover another band's dot (or there is no room) under it, to its right or to
  its left, the first of those that covers no dot: an on/off switch lit in the band's colour, the frequency, the
  nearest note and cents, the gain (the type's name for a type without gain), a shape button that
  opens the shape menu, Q and the placement, a listen button that plays the band alone while it is
  held (dragged sideways, it moves the band's frequency as a drag of its dot does, the card
  following, one undo step; up or down, the level the band is heard at),
  and delete. The card's frequency, gain (for a type with gain) and Q take typing as every value
  does: a click makes one the active value, the arrows step it, Enter sets what is typed (a
  frequency also as a note or in "k" notation), and Tab sets it and goes on to the next, Frequency →
  Gain → Q and round again (Shift+Tab back). The card stays while the pointer is on it, a menu it
  opened is open, its listen button is dragged or one of its values takes typing, so its buttons
  can be reached. Only with a dot on every side does it cover one,
  until the pointer leaves. A Dynamic or
  Spectral band's reach and handle are drawn in the band's colour.
- **Several bands.** A click on a dot selects that band alone; Shift with the click selects the
  bands in use from the selected band's frequency to the clicked one's, both included (the clicked
  band becomes the selected one); Ctrl (Cmd) with the click
  adds it to the selection or takes it out. A drag on the background draws a box, and the bands
  whose dots it holds become the selection (with Ctrl or Shift they join it); the drag is the
  display's, so it never carries the device away as a drag on its panel does. Dragging a selected
  dot moves every selected band by the same octaves and decibels (one undo step), and Delete
  removes them together. The column, the floating panel and the list follow the band clicked
  last.
- **Draw mode.** The pencil switch on the display makes a drag on its background draw a curve
  instead of a box, and the pointer over the display is the piano roll's pencil; outside draw mode a
  drag that begins with Alt held draws one stroke the same way. Every position
  the pointer passes is kept, not one a frame, and the path is smoothed (each point moves half as
  far from the one before, the ends kept where the pointer was); it is drawn in a column a pixel,
  each holding the gain the stroke last passed through it, so the line runs where the pointer went
  and moving back within a stroke redraws what it crosses. On release those columns are gathered
  into 128 across the display (each the mean of its pixels the stroke reached), and each stretch of the curve more than 1 dB from 0 dB (one sign) becomes a band in a free
  slot, finished where the curve comes back to 0 dB: in the middle a bell at the stretch's peak,
  its Q from the width between its half-gain points; from the curve's start near the left edge (the
  first 15 %) a low shelf at its half-gain point, or a 48 dB low cut once it falls past −18 dB; the
  same at the right edge a high shelf or cut. The stroke replaces what it covers (from its first
  column to its last, out to the display's edge where it starts or ends in the outer 15 %): the
  Static bands on Stereo there give their slots to the new bands, in frequency order, so a curve
  drawn again over the same bands keeps their numbers and colours; those left over are freed, so a
  flat stroke clears what it crosses. Dynamic and Spectral bands, and bands on another placement,
  stay. Further bands take free slots, and with none left they are not made. Shift held as the
  stroke ends adds its bands and replaces nothing. The whole stroke is one undo step, and the bands
  it made are selected. A press let go within 6 points of where it was pressed (a click) draws
  nothing and frees nothing, so a double-click makes the one band it makes outside draw mode. It is
  meant for a fast rough start, tuned afterwards.
- **The curve moves.** While sound plays through a Dynamic or Spectral band, the curves (the main
  one and its placement's) draw the bands as they are at that moment, from the device's readouts,
  in place of their set responses: one curve that moves, not a second one over it. A Dynamic band
  at its gain plus its change;
  the first Spectral band that runs with its live cut at every frequency (the readouts after the
  bands'); another Spectral band with its deepest cut across the frequencies it weighs.
- **The range handle.** A small arrow where a Dynamic or Spectral band's range ends (no line to
  it; where the range ends under the dot, just outside it in the range's direction, so a drag on
  the dot still moves the band) is a handle: dragged up or down it sets the range (at the display's dB per point when the drag
  began, divided by Scale), one undo step.
- **Making and deleting bands.** A double-click on the display's background makes a band there,
  in the first slot not in use, its shape by the place: at the far left (the first 6 %) a Low Cut
  and at the far right (the last 6 %) a High Cut, both of Slope 48 dB/octave; in the next 9 % in
  from either end a low or
  a high shelf at the pointer's gain; in the lowest 15 % of the curve's area (a deep cut) a notch;
  elsewhere a bell at the pointer's gain; on, Q 0.71, Stereo; the new band is selected. With all
  24 slots in use nothing is made. The pointer over the background shows a ring where the band
  would go and that band's curve, faint, dashed while bands are selected (a click then clears them
  rather than making one). The column's delete button, or Delete while the EQ is the
  selected device and has a band selected (the band goes, not the EQ), frees the selected band's
  slot (its In Use goes off; the other bands keep their numbers, so automation stays with its
  band), and the selection moves to the next band. Selecting a band, however it is selected (its
  dot, the column, the band list, a new band), picks its EQ as the selected device, as a click on
  its panel does. Delete has one route, the window's: the panel does not read the key itself, so
  with another device picked and the pointer over the EQ, Delete takes that device alone (#1747).
  Once Delete has taken the last selected band, the next Delete does nothing until the EQ is
  picked again (a click on its panel or a band), so a key pressed once too often does not take the
  EQ. A click on the background clears the selection.
- **The edit keys.** While the EQ has the keys (it is the one picked device, the window's last
  press landed in its display or band column, in the chain or expanded, and it has a band
  selected or its expanded panel is open),
  every edit key acts on its bands, or on nothing when it has none to act on, as the piano roll's
  act on its notes: Delete removes the selected bands, Ctrl+C copies them, Ctrl+X copies and
  removes them, Ctrl+D copies them into the free slots, Ctrl+V pastes the copied bands and Ctrl+A
  selects every band in use; rename, split, consolidate, group and the take keys do nothing. None
  reaches the EQ itself, the clip the detail area shows or the view behind it. A press anywhere
  else, its panel's header in the chain say, gives them back: with the expanded panel open, a pick
  of the EQ in the chain and Ctrl+X cuts the EQ. The mute key 0
  still turns the EQ off.
- **Switches on the display.** At its bottom left (in the strip at its top left), every 20 px: the
  piano keys (the frequency axis drawn as a keyboard along the display's bottom; while it shows, a
  dragged dot lands on the nearest note, the other selected bands keeping their distance from it,
  and the key under the pointer is lit in the accent with its name over it), the analyser (on
  at first; a right click opens its settings, a popup over the display in the compact panel and a
  column at the display's right in the strip), draw mode, listen (while it is on, grabbing a band —
  its dot or one of its dials — plays that band alone until it is let go; the column's and the
  floating panel's listen buttons switch the same mode), then the settings (a gear). While a band is heard alone, the range it works on is shaded in its
  placement's colour.
- **The settings page.** The gear covers the display with a page of settings: the strip's floating
  panel Centered (the default) or Follows band, panel state like the switches; and the Spectral
  bands' way (Low Latency, Look-ahead, Linear Phase) and resolution (1024 – 8192 points), the
  device's own parameters, each choice a `device.setParam` and an undo step. The analyser's
  settings are its own (a right click on its switch). Done goes back.
- **The placement menu** lists Stereo, Left, Right, Mid and Side in their colours, then Split into
  L/R and Split into M/S: the band takes Left (or Mid) and a copy of it in the first free slot
  takes Right (or Side), one undo step. With every slot in use the splits are dimmed.
- **The globals' column** at x 486, 60 wide: Adapt. Q `[486, 4, 60, 18]`, Scale's caption
  `[486, 28, 60, 14]` over its value `[486, 42, 60, 20]`, Output's `[486, 66, 60, 14]` over
  `[486, 80, 60, 20]`.
- **The range ring.** A Dynamic or Spectral band's Gain dial (the column's and the floating
  panel's) carries a ring 3 points outside it, from the dial's position at the band's gain to its
  position at the gain plus the Range, in the band's colour at half strength, and while the band
  moves a thicker bar on the ring from the gain to the gain plus the change happening now (the
  readouts'), so the dial shows how far the band may go and how far it has gone.
- **The output meter** `[550, 2, 8, 164]`: the peak of the device's output over the newest tenth
  of the analyser's ring, from −48 dB to 0 dB, green, yellow above −9.6 dB, red above −1.9 dB.
- **The expanded strip.** The header's expand button opens the expanded panel, which for the EQ is
  a strip over the device row (`strip: true`, canvas 1200 × 160), as Multiband's: it opens as tall
  as its canvas scaled to its width, its header drags its height up to the whole main area, and a
  double-click on the header fits it again. The widget lays itself out from the strip's own
  rectangle: the display over the whole strip (4 px in, with the output meter at its right edge),
  the frequency labels from 20 Hz to 20k, the dB labels at the right, and a readout of the
  frequency, note and gain under the pointer. From 340 pt tall the strip keeps a 100 px lane under
  the curve for the selected band's **floating panel** (428 × 84, in the middle of the display; it
  follows its band only when the settings say so): the number (on/off) and listen over the shape
  and placement menus `[8, 8 … 77]`, the Frequency, Gain and Q dials `[108, 176, 250]` (dial on
  top, caption and value under it), the mode's menu `[318, 8, 74, 21]` and the dynamics' switch
  ("Dynamics", "Dynamics · SC" while the detector hears the sidechain) `[318, 32, 74, 21]`, then
  delete, previous and next. With the dynamics shown it is wider by 50 px for each of their dials
  and 14 around them: Range, Threshold, Detail (a Spectral band), Attack and Release, then a free
  detector's Low and High. The widget tells the strip from the compact panel by the layer it is
  drawn in (the strip's is the foreground).
- **The band list.** While the strip is open, the compact panel shows a list of the bands in use
  in place of the column and the display, `[2, 2, 480, 164]`, with a header row and rows of 20
  (seven visible; the wheel scrolls). Columns, `[x, w]`: # `[0, 32]`, Shape `[34, 132]`, Freq
  `[166, 84]`, Gain `[250, 72]`, Q `[322, 54]`, Stereo `[376, 52]`, Mode `[428, 52]`. A click on a
  row selects its band; its number switches it on or off; Shape and Stereo open their menus;
  Mode steps to the next mode the type takes; Freq, Gain and Q drag vertically, reset with a
  double-click and take typing as every value does (a click, the digits, Enter; a frequency also
  as a note or in "k" notation).
- **Panel state.** The selected bands, the display's range, the switches, the analyser's settings,
  whether the dynamics are open and the list's scroll are panel state, kept per device while the app runs and shared by the compact
  panel and the strip: they are not parameters, they are not saved in a project, and undo does not
  take them back.
- **Scale and Output** take typing as every value of a device's panel does, in the unit they show:
  50 typed into Scale is 50 %, −6 into Output −6 dB (`device_canvas`, `typed_in_shown_unit`: a
  percentage or a balance is typed in hundredths, seconds shown as milliseconds in milliseconds).
- **Stock presets.** Eight starting points ship in `presets/eq/` (CC0, ADR 0014), added with
  `device.add {stock}` and listed under the browser's stock presets: Vocal Clean-Up, Kick Punch,
  Bass Room, Mid-Side Widening, Gentle Master Tilt, Telephone, De-Esser (a Dynamic bell at 6.5 kHz,
  Q 2, −8 dB over −30 dB, automatic times) and Resonance Tamer (a wide Soft Spectral bell at
  2.5 kHz, −6 dB, Detail 70 %, automatic times). Each names every parameter, the
  bands it does not use out of use, and each of these eight has a golden render
  (`preset-<name>.f32` in `devices/eq/tests/golden`), which a new preset does not need.

### Mouse and keys

The panel's whole map, on the display, a dot, a value and the keyboard; on macOS Ctrl is Cmd and
Alt is Option. A double-click is counted by the panel: two clicks on the same thing within egui's
double-click time and distance, whatever was clicked just before, and a third starts afresh.

| Where | What | Does |
|---|---|---|
| Display | hover | a ring where a double-click would make a band and that band's curve, faint (dashed while bands are selected) |
| Display | double-click | a new band in the first free slot, its shape by the place (*Making and deleting bands*) |
| Display | Alt+double-click | the same band Dynamic, its dynamics shown (a cut or a notch stays Static) |
| Display | Alt+Shift+double-click | the same band Spectral (a bell or a shelf; anything else stays Static) |
| Display | click | clears the selection |
| Display | drag | a box: the bands whose dots it holds become the selection (Ctrl or Shift: they join it) |
| Display | drag in draw mode, or a drag begun with Alt | a stroke: bands that follow it (*Draw mode*) |
| Display | right-click | a menu: Paste the copied bands into the free slots (they are selected), Copy all bands |
| Dot | click | selects the band alone |
| Dot | Shift+click | selects the bands from the selected band's frequency to this one's |
| Dot | Ctrl+click | adds the band to the selection or takes it out |
| Dot | Alt+click | switches the band on or off |
| Dot | Ctrl+Alt+click | steps its shape to the next type |
| Dot | Alt+Shift+click | steps a cut's slope to the next, round to the gentlest after the steepest |
| Dot | double-click | readies its Frequency on its card for typing |
| Dot | drag | moves the frequency and gain of every selected band (Shift: a quarter as far, for what is moved while it is held) |
| Dot | Alt+drag | the same along one axis: the frequency or the gain, whichever it went furthest along |
| Dot | Ctrl+drag (Ctrl as it begins) | sets Q, every selected band's by the same factor: up narrows, an octave of Q every 60 points |
| Dot | wheel | Q, 12 % a notch (3 % with Shift); on a cut, its slope a notch (Shift: its Q) |
| Dot | Ctrl+wheel | gain, 0.5 dB a notch (0.1 dB with Shift) |
| Dot | Alt+wheel | the dynamic range, 0.5 dB a notch, making a Static band Dynamic |
| Dot | right-click | the band's menu: shapes (a cut's slopes under them), placements, Split into L/R and M/S, modes, Copy (the selected bands when it is one of them), Delete |
| Card, column, list | click on a value | it takes the keys: the arrows step it (Shift a tenth as far), digits and Enter set it (a frequency also as a note or "6k3"), Escape lets it go |
| Card | Tab, Shift+Tab | sets what is typed and goes on to the next value, Frequency → Gain (a cut's Slope) → Q |
| Column, list | drag a value | sets it (Shift for precision); a double-click resets it |
| Listen button | hold | plays the band alone; dragged sideways, it moves the band's frequency; up or down, the level it is heard at |
| Keys | Delete, Backspace | removes the selected bands while the EQ has the keys |
| Keys | Ctrl+C, Ctrl+X, Ctrl+D, Ctrl+V, Ctrl+A | copy, cut, duplicate and paste bands, and select every band, while the EQ has the keys |
| Keys | Ctrl+Z | undoes, as everywhere |

### The analyser

While sound plays through the device, the display also draws the spectrum of what the device's
**output** is at that moment — the sound as the EQ shaped it — as a filled grey area behind the
response curve, on the same frequency axis and across the display's height, so the area and the
curve tell one story: where the curve pulls the sound down, the area follows. With nothing
playing it holds the last spectrum; a bypassed EQ runs in no chain and draws no area. Its settings
add the device's **input** (what went in, in the theme's accent behind the output's gray, so a
cut shows as the input standing over the output in a hue of its own) and another EQ's output as an **external** outline, with the
bands where both outputs are strong marked.

- **The tap.** The chain pass on the audio thread mixes a watched device's output block to mono
  (left and right halved) and appends it to a ring of 8192 samples in the meter monitor
  (`crates/engine/src/spectrum.rs`), after the device has run and before the next one — on every
  path that runs the chain's devices, a bus's or a return's included: their chains never run the
  stages plug-ins share, and their watched devices' output is captured all the same. The rings
  are fixed tables of atomics, like the meters': the audio thread only stores, never allocates,
  locks or waits, and a device whose row nobody watches costs nothing. The watch rows are keyed
  by the device's index in the chain; a panel claims row `device index mod 16` while it is
  drawn, and reads the ring only while the watch still names its device (a claim outlives its
  panel until the next graph swap, so at most that row's mixdown goes on). When a row changes
  owner, it starts from nothing: the new owner's ring holds no sample and no count of the
  previous owner's, whose panel-claims and in-flight blocks cannot publish under the new
  owner's name (each block publishes under the watch generation its snapshot took, and a
  generation that is no longer current resets the count). When two chains of the same track
  play at once (clips in more than one column), whichever wrote last shows.
- **The input and the external tap.** While the input spectrum shows, the panel asks for the
  device's input too (`Spectrum::hear_input`), and the chain pass appends the device's input block
  to the row's input ring before the device runs, the same mixdown into a second table of atomics;
  a row's new owner starts without it, so only a panel that shows the input costs the second
  mixdown. The external spectrum has a row of its own past the panels' sixteen
  (`spectrum::EXTERNAL_ROW`), which watches the external EQ by its track and index as a panel's row
  does; the chain pass appends a device's output to its own row and to the external row when that
  watches it. The row watches one device at a time, so one panel shows its external spectrum: the
  one whose settings chose an EQ last, or, once that panel is not drawn or lets its EQ go, the
  next that has one (the others dim the EQ's name in their settings). A watch names
  a device by a key of its path (`spectrum::device_key`): a top-level device by its index, one
  inside a device group's branches by its whole path hashed into the keys from 2³¹ up, never by
  its branch-local index, which would name a top-level device's row. A group's branch appends
  each watched device of its own, input, output and live response, as the chain pass does, so a
  grouped EQ's analyser shows as a top-level one's.
- **The bands.** The UI reads the ring's newest samples, as many as the resolution (8192 at
  first), applies a Hann window of that length and an FFT (rustfft, already in the tree; a plan
  and a window kept for each length), and folds the spectrum into 256 bands spaced logarithmically over
  10 Hz – 22 kHz, taking each band's loudest bin; a band narrower than a bin (the low end) takes
  the level between the two bins around its center, so the low end glides instead of repeating one
  bin as steps. The level is the sine's amplitude against full scale in dB. The
  line is drawn on the display's own vertical scale — full scale at the top edge, −60 dB at
  the bottom — not the gain grid: normal material sits far below a ±15 dB grid, so on the grid
  the line falls below the display and never shows (live monitoring at a normal level drew no
  line at all before the scale had its own range). The spectrum is drawn as a filled grey area,
  the theme's grey at less than half strength, from its boundary down to the display's bottom,
  behind the curve and the grid's labels. Each frame's fresh reading is the last 8192 samples
  (about 170 ms), drawn as a smooth curve through the bands' centers (Catmull-Rom), with at
  most one point to a pixel column (the highest in each, so the peaks stay: the thousand points
  the curve is worked out at would cost a compact panel's frame three times the triangles for
  nothing that shows); each band's shown level rises to it over about 20 ms and falls after it over
  about 1.2 s — the DSP crate's attack/release follower, the compressor's own block, driven
  once a frame — so the area flows with the music instead of flickering window to window. No
  peak hold. While the engine appends to the ring the panel asks for the next frame (the
  meters' repaints alone would hold steady with a steady level and freeze the area); when the
  engine stops, the area holds the last shown levels. The monitor a panel reads is its own
  session's: the frame carries the active session's meter monitor, and none while that session
  has no player, so a panel never reads the previous session's engine as its own.
- **Settings.** The arrow beside the analyser switch (a click), or a right click on the switch,
  opens its settings: in the compact panel a popup over the display (260 wide; a click outside
  closes it), in the strip a column 260 px wide at the display's right, 6 px in from it and under
  the range button (another click on the arrow, or right click, closes it). In a strip too low for
  its rows they go on in columns side by side, as many rows to a column as fit, so none runs past
  the display. Panel state like the rest, rows of buttons with the chosen one lit:
  - **Spectrum:** Output (on at first) and Input, each a switch; both off draws no area.
  - **Range:** the level at the display's bottom, 60, 90 or 120 dB below full scale (60 at first).
  - **Resolution:** the transform's length, 1024, 2048, 4096 or 8192 points (8192 at first). A
    shorter one follows faster and resolves less: at 1024 points a bin is about 47 Hz at 48 kHz,
    wider than a band from about 1.5 kHz down, and a tone there reads up to about 2 dB low (the
    window's scalloping between two bins).
  - **Fall:** Fast 0.3 s, Medium 1.2 s, Slow 3 s.
  - **Tilt:** 0, 3 or 4.5 dB per octave around 1 kHz (0 at first; a mix's falling top then reads
    flatter).
  - **Freeze:** On holds the spectrum still as it was when it came on, until it is switched off; held down, On
    holds the analyser for as long as it is, and a press longer than a click leaves the setting.
  - **External:** None (at first) or another EQ on a chain's top level, named "Track · Device",
    stepped with the arrows, or picked from the list a click on the name opens (the
    settings stay open while it is); an EQ inside a group is not offered. Its output is drawn as an outline in the theme's text colour. Where both it and this
    EQ's output are strong — each band within 18 dB of its own spectrum's loudest band and above
    the display's bottom — the area under the lower of the two is marked as a heat map: in the
    theme's warning ink where the clash is mild, turning to its error ink as the weaker of the two
    nears its own loudest band. An EQ that leaves the project is let go. The app lists the EQs once for each change to
    the project (`publish_externals`).

  The hover readout (the frequency, with its note while the piano keys show) is the display's
  own. Dragging the spectrum's peaks to make bands is not there yet.

## Decisions

Each entry: what was chosen, what it costs, why.

1. **A state-variable filter with cookbook mixes, not direct-form biquads.** The measured
   responses are the cookbook ones to 0.003 dB, and the SVF gives exactly those (the tests compare
   them to 1e-6 dB) while keeping a meaningful state when its coefficients change, so automation of
   frequency, gain or Q does not bump. Cost: about the same arithmetic as a biquad.
2. **The 48 dB cuts' Q multiplies all four Butterworth section Qs by `1 + 0.263 · ln(Q/0.7071)`.**
   Fitted from two measured Qs (2 and 6, both to 0.02 dB in the note); the factor at Q 18 and
   below 0.71 is an extrapolation. Candidate run: the 48 dB cuts at Q 0.1, 0.4, 12 and 18.
3. **No oversampling option.** Live's (off by default) lessens the bending near Nyquist; it was
   not measured and adds latency. An imported set that had it on keeps the default response with
   a warning. Candidate run: Measurement plan 7 of the note.
4. **Adaptive Q is `1.12^(|gain| − 6)` on bells only, from the gain after Scale.** Fitted to three
   measured gains (3, 6 and 12 dB, cuts as boosts); the shelves were measured untouched. Whether
   Scale acts before Adaptive Q, and the notch, were not measured.
5. **Mid/Side is `(L ± R) / 2` and `M ± S`.** A flat curve passes the sound unchanged; the
   original's normalisation was not measured (candidate run: Measurement plan 5).
6. **Type, placement and on/off changes fade; frequency, gain and Q glide over 20 ms.** Not
   measured (they need automation during a render). A bell whose Q falls fast swells a little
   while its resonance empties (half again the level for 20 ms from Q 6 to 0.3), with no step.
7. **The curve display is the device's own maths, drawn at 48 kHz; the analyser reads the
   device's output.** The display sums the same filter
   sections the device runs (`band_sections`), so what the panel shows is what the device
   renders and there is no second response implementation to drift from. Cost: about 6 000
   magnitude evaluations per curve per frame, on the UI thread, at the display's 256 points.
   The drawn bend near Nyquist is 48 kHz's wherever the project runs; only a corner above
   20 kHz could differ at another rate. The analyser draws the device's output at first, not its
   input: the line then shows what the EQ made of the sound, the same story the curve tells, and a
   boost or cut shows on the line the moment the dot moves. The input — what is being equalised —
   shows the problem rather than the effect, so it is a setting, drawn behind the output. The tap is the meters'
   pattern: the mono mixdown and the ring stores are the audio thread's whole cost, only while
   a panel watches, and the FFT runs on the UI thread. Audition is its own section above: it
   works on an EQ with a player, on a track's own chain or inside a device group.

## Known differences

`compare.py` (the harness's comparison, default tolerances 0.5 dB, 10 %, 0.5 ms) on the 32 cases
of the four runs, rendered through the device at 44.1 kHz from the probe signal with each case's
stored values: **30 of 32** within tolerance. The two others are the notches at 1 kHz (Q 0.71 and
6): the steady 1 kHz tone's AM and FM depth, read from what is left of a tone the notch removes
(about −70 dB in both renders); not audible, left as is.

Two further runs measure the shelves' Q (Q 0.1 to 18; gains +3, +12, +15 and −12 dB; 100 Hz, 1 kHz
and 10 kHz; low and high). With the shelf Q mapping above the 37 cases agree with the
measured responses to within 0.25 dB (the cookbook Q itself was up to 11 dB off). The mapping is
a fit, so a Q between the measured ones is interpolated.

## Cost

Measured with the `cost` test, release build, at 48 kHz, on an AMD Ryzen 5 5600X under Windows 11
(a desktop with other programs running, so the very worst buffer is the system's as much as the
EQ's: the 99.9th percentile is given beside it). Run `cargo test --release -p suhina-device-eq cost
-- --ignored --nocapture` to measure it again.

| What runs | Mean, of one core | 64-frame buffers (1333 µs): 99.9 % within | The worst |
|---|---|---|---|
| The defaults (four bands on, none with gain), 256-frame buffers | 0.5 % | | |
| 24 bands of 48 dB cuts, half on the mid and side (96 sections), 256-frame buffers | 6.1 % | | |
| 24 Dynamic bells | 5.6 % | 222 µs (17 %) | 576 µs |
| 1 Spectral bell, Linear Phase | 1.1 % | 109 µs (8 %) | 298 µs |
| 8 Spectral bells, Linear Phase | 3.4 % | 155 µs (12 %) | 261 µs |
| 24 Spectral bells, Linear Phase | 15.7 % | 599 µs (45 %) | 1155 µs |
| 1 Spectral bell, Look-ahead | 1.1 % | 55 µs (4 %) | 319 µs |
| 8 Spectral bells, Look-ahead | 3.4 % | 136 µs (10 %) | 358 µs |
| 24 Spectral bells, Look-ahead | 17.5 % | 636 µs (48 %) | 946 µs |
| 24 Spectral bells, Low Latency | 21.1 % | 728 µs (55 %) | 801 µs |

The Spectral bands at 2048 frames, far over a −60 dB threshold, so every band works every hop.
Before the bands' analysis was spread over the hop, a transform did every band's work in one
buffer: 8 Spectral bands took 2.8 ms and 24 took 4.5 ms in the buffer that held it (two to three
times the 64-frame buffer's 1333 µs, a dropout every 256 frames) at 12.7 % and 41 % of a core on
average; the powers kept as powers, the band's own bins only and the steps and factors kept with
the band took the mean to a third. The filter ways cost a little more than Linear Phase for many
bands: up to eight bells on each side of each band run every frame.

## Tests

`devices/eq/src/tests.rs`: the device contract (`device_api::conformance`); every type against the
measured response table; the cut filters' Q against the measured peaks; Adaptive Q against the
measured half-gain points, shelves untouched; Scale; the defaults and every band off passing the
sound; each placement where it says; a slot not in use silent, and a new EQ using the first eight;
the tilts' shapes; thirteen changes while playing without a click; the same bell at four
sample rates; every band at its extremes stable, silence in, silence out.
`devices/eq/src/golden_tests.rs`: golden renders of twelve scenarios, a Dynamic bell turning a
tone burst down and a Spectral band cutting a resonance in each way and Soft among them, compared
within 1e-6 with the files in `devices/eq/tests/golden`, whose README lists them, and a render of
each stock preset. `crates/dsp/src/band_dynamics.rs` and `spectral_dynamics_tests.rs` test the
detector, the automatic threshold and times, the free range, Soft, the tilt, the ways' delays
and windows, how soon the filter ways cut a resonance that starts, a band's level read alike in
every way, the 12 dB cliff, the usable-frequency edge, left/right-before-mid/side ordering, a
band switched off before its analysis, the fitted-bell counter, the bells fitted to a cut and a
band's Delta. `crates/dsp/src/svf.rs` tests the
filter against the cookbook biquads and under fast modulation; `crates/als/src/devices_tests.rs`
tests the import, and `crates/model/src/eq_slots.rs` the move of a two-curve EQ onto the slots.
`devices/eq/src/panel.rs` tests the layout and the strip; `crates/ui/tests/detail_eq_panel.rs` the
panel itself: the display, the dots and their drags, the column's switch, the type and placement
menus, a band made by a double-click and a band deleted, each through the commands it writes.
`crates/engine/src/spectrum.rs` tests the watch and the ring round trip, the input ring and the
external row; `crates/engine/src/chain_tests.rs` the input tap ahead of the device. The panel's
band folding in `crates/ui/src/detail/eq_curve.rs` tests a tone against its band at every
resolution, the overlap, which panel shows its external spectrum and the EQs offered;
`crates/ui/tests/detail_eq_panel.rs` the popup's Input reaching the engine, the external row
watching another track's EQ, and the strip's column.
