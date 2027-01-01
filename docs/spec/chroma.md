---
description: The built-in Chroma effect - Loudness drive, Saturation and tilt Color, 2.5 ms lookahead limiting, grain-cloud Halo and Freeze, ceiling compliance, Residual dry/wet, readouts and panel
read_when: chroma, saturation limiter, colour limiter, loudness, halo, freeze, lookahead limiter, ceiling, residual, grain cloud, character limiter
type: spec
status: current
last_verified: 2027-01-01
covers:
  - devices/chroma/**
  - crates/dsp/src/grain_cloud.rs
  - crates/dsp/src/lookahead.rs
---

# Chroma

Suhina's `chroma` (`devices/chroma`): a stereo, saturation-forward dynamics limiter. Loudness
drives the signal into a Color tilt and an oversampled asymmetric waveshaper, a 2.5 ms lookahead
limiter holds the peaks at the Ceiling, and an optional Halo grain cloud adds a blurred tail that
Freeze can latch. Residual blends the processed signal with the latency-aligned dry input. The
design and wording are Suhina's own; it is not measured from or imported from another product.

## Parameters

Values are plain values in their unit (ADR 0004). Ids are stable.

| # | Id | Name | Range | Default | Unit, scale |
|---|---|---|---|---|---|
| 0 | `loudness` | Loudness | −12 – +24 dB | +4 dB | decibels, linear |
| 1 | `saturation` | Saturation | 0 – 100 % | 35 % | percent, linear |
| 2 | `color` | Color | −100 – +100 % | +25 % | percent, linear |
| 3 | `release` | Release | 5 ms – 1 s | 250 ms | seconds, logarithmic |
| 4 | `ceiling` | Ceiling | −12 – 0 dB | −0.3 dB | decibels, linear |
| 5 | `halo` | Halo | 0 – 100 % | 0 % | percent, linear |
| 6 | `freeze` | Freeze | off/on | off | toggle |
| 7 | `residual` | Residual | 0 – 100 % | 100 % | percent, linear |

## Behaviour

Per frame and side:

```text
input ─► Loudness ─► Color tilt ─► Saturation (2×) ─► lookahead delay ─► gain ─┐
                                                                               ├─► ceiling ─► Halo ─► Residual ─► out
input (delayed by the same latency) ──────────────────────────────────────────┘
```

- **Loudness.** A decibel gain before Color and Saturation; +4 dB is moderate drive into the
  character stages, and lowering it lets quiet sources stay clean under the limiter.
- **Color.** A first-order tilt around 900 Hz: Color at −100 % warms by boosting the low shelf and
  cutting the high shelf by 8 dB, +100 % brightens with the opposite pair, and 0 % is flat.
  It runs before the waveshaper, so which side of the spectrum is pushed hardest into Saturation
  follows Color. The filters are retuned every 16 frames while Color moves, keeping their state.
- **Saturation.** At 0 it is the identity. Above 0 it drives `x · drive` (drive `1 + 4·s`) into an
  asymmetric soft `tanh` (`bias` 0.18, adding even as well as odd harmonics), divides by the drive,
  applies makeup `1 + 1.1·s` and mixes the shaped result back by `s`. The curve runs at twice the
  sample rate through `dsp`'s IIR half-band oversampler, followed by a 5 Hz DC blocker that removes
  the asymmetry's offset (`DcBlocker`, running at the base sample rate, so its corner is 5 Hz).
- **Lookahead limiter.** The stereo peak after Saturation asks for `ceiling / peak` whenever it is
  over the Ceiling. The shared `dsp::LookaheadLimiter` takes a sliding minimum over the lookahead
  window (2.50 ms plus one frame), a release-only follower (Release as a time constant) and a
  moving average over the same window, giving the gain applied to the delayed post-saturation
  signal. The gain starts falling a whole
  window before a peak and reaches what the peak needs exactly when it leaves the delay, so
  limiting is a smooth fade rather than a clip.
- **Ceiling.** The output clamp follows the smoothed Ceiling. It also bounds whatever reaches the
  end of the chain after Halo and Residual, so no sample leaves above the Ceiling, including when
  the dry Residual path is louder than it or when the Ceiling is moving down.
- **Halo.** The shared `dsp::GrainCloud` is a four-voice Hann grain cloud over a 300 ms history of
  the limited signal. The grain length is rounded to a whole number of four-frame quarters (64 ms
  at 48 kHz), so the grains are staggered by exact quarter periods and their windows sum to
  exactly two. Each grain reads at 0.72–1.0× speed from a random position up to 145 ms old, held
  at least the grain's whole travel plus two frames behind the write position so it never reaches
  the history seam; half the summed grains is a convex blend of recent signal and cannot overshoot
  it. Halo blends limited × `(1 − 0.5·halo)` with cloud × `0.5·halo`; at 100 % the direct sound
  and blurred tail each carry half. The direct signal is not delayed, so Halo adds no latency.
- **Freeze.** A second cloud mirrors the live history and cloud while Freeze is off. Turning
  Freeze on stops that held history's writes and write position while its cloud keeps reading the
  latched texture; a 30 ms crossfade moves the Halo output from live to held. Turning Freeze off
  resumes writes to the held ring and crossfades back to live. Both clouds run deterministically
  from the same seed, so the crossfade has no step at either end.
- **Residual.** Linear dry/wet: `dry · (1 − residual) + wet · residual`. The dry input runs
  through an identity copy of the same IIR half-band oversampler as the wet path and then the
  lookahead delay, so its phase tracks the wet path across the band instead of cancelling high
  frequencies at intermediate settings; the total reported latency is unchanged. At 0 % the
  output is that phase-aligned dry path (not a sample-exact delayed copy), and at 100 % the
  processed path is the whole output.
- **Latency.** The lookahead takes `ceil(2.50 ms · sample rate)` frames and the saturation
  oversampler adds two frames (`IirOversampler2x::LATENCY`). `Device::latency` reports the sum:
  122 frames at 48 kHz, 113 at 44.1 kHz, 242 at 96 kHz. The dry path uses the same total delay.
- **Changes and safety.** Loudness, Saturation, Ceiling, Halo, Residual and Freeze are smoothed
  (20 ms for the continuous controls, 30 ms for Halo and Freeze); Color glides over 20 ms with
  its filters retuned while moving, and Release updates the follower's time constant directly
  while the gain envelope remains continuous. Input samples that are not finite become silence
  before either the dry or wet path, every internal state is flushed, the final clamp bounds the
  output, and `reset` clears all buffers in place without allocating.

## Readouts

What `Device::readouts` holds, from the block's frames (`suhina_device_chroma::readout`):

| Index | Value |
|---|---|
| 0 | Gain reduction now, in dB (0 to 24), held as a falling peak with a 0.18 s time constant |
| 1 | Output peak, in dBFS (−60 to 0), held as a falling peak with a 0.18 s time constant |
| 2 | The Ceiling parameter, in dB |
| 3 | The Freeze crossfade position: 0 live, 1 held |

A reset and a sample-rate change put them back to idle (0 dB reduction, −60 dBFS output, the
current Ceiling, Freeze settled at its parameter).

## The panel

420 × 168, built in Rust from the SDK's widgets (`devices/chroma/src/panel.rs`). A large
Loudness dial sits at the left, a dark display fills the middle, and a prominent Freeze button
labeled HALO LATCH sits at the right. Ceiling, Release, Saturation, Color, Halo and Residual run
along the bottom as dials. The display uses the device-display and series theme tokens and the
theme accent for the live arc, output fill and readouts, so it takes the current Suhina theme's
colors: a gain-reduction arc marked 0/12/24 dB with a moving accent dot, GR and OUT values,
Lookahead 2.50 ms, the Ceiling value, and an output bar crossed by a ceiling marker. Freeze uses
the theme accent when active (`accent_on`).

## Decisions

1. **A fixed 2.50 ms lookahead and the saturation oversampler make latency constant.** Reporting
   one value that cannot move under automation keeps graph latency compensation stable; the
   display shows the lookahead caption, and the dry Residual path uses a matching identity
   oversampler and the lookahead delay so its phase tracks the wet path.
2. **Color is a pre-saturation tilt, not a post EQ.** Tonal voicing shapes which side of the
   spectrum drives the waveshaper, and a first-order shelf pair around 900 Hz keeps the tilt
   gentle and cheap. A zero Color is the identity.
3. **Saturation blends from the identity and has makeup inside the curve.** The amount smoothly
   moves from clean to driven without a click; the asymmetric `tanh` adds even harmonics and the
   makeup keeps the average level near unity so Loudness and Ceiling remain the level controls.
4. **Halo is additive-convex.** Four evenly staggered Hann windows normalize to a convex blend of
   the limited history, so the blurred path cannot raise the peak above the Ceiling; the final
   clamp only catches Residual and moving-Ceiling overshoot.
5. **Freeze latches a separate mirrored ring and crossfades clouds.** Keeping the live and held
   clouds in step while off means engaging Freeze starts from the same texture, and the 30 ms
   crossfade on both edges prevents clicks without touching the direct signal.
