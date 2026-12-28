---
description: Experimental Instrument modal core, local single-source import and reusable native runtime
read_when: Instrument, modal synthesis, sample-to-instrument, comprehensive instrument
type: spec
status: planned
last_verified: 2026-12-28
covers:
  - devices/instrument/**
  - crates/dsp/src/modal.rs
  - crates/dsp/src/bar.rs
---

# Instrument

Native state can be saved through [Instrument presets](instrument-presets.md): the shared
modal profile and one verified sample reference, with an explicit collected-folder option.
Project save/reopen retains the same source identity and never re-runs analysis or fitting.

Instrument is an experimental native instrument. Its public Rust runtime is shared by stock
and future export adapters. The stock panel uses the device SDK. It has no network operation,
training service, proprietary library dependency or background fitting requirement.
The [compact and expanded editor](instrument-editor.md) presents the same parameters on
Play, Model and Sample pages; navigation is local view state, not an audio control.

## Sound and controls

Source selects Modal, Sample or Hybrid. Body selects what Modal plays: **Struck** (the struck
modal body of revision 1, described in the rest of this section) or one of the experimental
bodies of revision 3: **Marimba bar**, **Vibraphone bar**, **Xylophone bar**, **Glockenspiel bar**
and **Kalimba tine** ([Bar bodies](#bar-bodies-revision-3)).
Struck is an original mathematical
prototype, not a calibrated piano, string or orchestral instrument. Sixteen damped modes per
voice describe a struck resonant body. Sixteen voices bound its work and memory. A key sets the
fundamental in equal temperament; velocity sets excitation amplitude. Brightness shapes the
mode amplitudes, Structure stretches their frequency ratios, Strike position changes the
excitation pattern and Decay sets the fundamental's time to lose 60 dB. High modes decay faster.
Quality selects 8 or 16 modes. Modes at or above 0.45 times the sample rate are omitted, not
folded into the audible band.

The original remains revision 1. [Accepted modal profiles](instrument-modal-profile.md) use
revision 2: a bounded stored list of ratios, magnitudes and T60 values replaces the heuristic
modal data. Default model controls preserve that profile; Decay, Brightness, Structure and
creative Strike color transform it on the next strike. This runtime accepts data and does not
fit, calibrate or infer a physical instrument from a recording.
Release damps a released key; the sustain pedal holds it. Attack, Decay and Sustain are an
amplitude envelope shared by the Sample layer and fitted (revision-4) models; the original
struck model (revision 1) and profiles (revision 2) keep their 2 ms onset. For fitted models
Release is a damper that caps every resonance's T60, and the soft pedal (controller 67), damper
noise and pedal resonance apply ([fitted model sets](instrument-modal-profile.md#fitted-model-sets-revision-4)). Gain and the Hybrid sample blend are
smoothed. Changing the body controls or Source affects the next strike, so a held body does
not jump to another body's state. Modal mode starts no sample voices; Sample mode starts no
modal voices. Hybrid starts and advances both layers even at Blend 0% or 100%, so moving Blend
during a held note reveals its current source position and decay rather than a stale onset.
Released hidden layers still advance to silence. Switching to a pure Source retires the other
layer after its fade; switching back requires another note.
The ordinary pitch wheel bends both sources by two semitones in either direction. Retuning a
modal voice retains phase; a mode pushed past the anti-alias margin is stopped. Sustain delays
the sample gate's note-off as well as the modal release. One-shot samples still run to their end.
The shared sample runtime keeps pending pedal releases per voice. Repeating a key while the
pedal is down leaves the old released voices sustained; lifting the pedal releases those voices
while the newest held note continues. Retiring an inaudible sample source preserves the current
pedal and pitch-wheel state for the next note.

Sample uses the SDK's existing sample runtime. Root, key range, source trim, loop bounds and
Gate / One shot / Loop / Sustain / Continue playback describe a single-source key map; Continue
holds a note past its recording with the fitted continuation and its Width, Vibrato depth,
Vibrato rate and Hold morph controls on the editor's Hold page
([a held note continued past its recording](instrument-held-continuation.md)), or, with Hold style
Recording, with grains of its own held part ([grain hold](instrument-grain-hold.md)). Hybrid mixes this source
with the modal body; it does not infer a physical model from the source. Missing sample files
produce silence in Sample mode, and leave the modal body audible in Hybrid mode.

### Revision 1 reference

For mode number `n` starting at one, Structure `s`, Brightness `b` and Strike position `p`:

- Frequency is `fundamental * n * sqrt((1 + s*n*n)/(1 + s))`.
- Initial signed amplitude is `sin(pi*n*p) / n^(2 - 1.5*b)`.
- Decay time is `body_decay / (1 + 0.12*(n - 1))`.
- Usable amplitudes are divided by `max(1, sum(abs(amplitude)))`. The voice starts with a
  2 ms linear fade and a `0.25 * velocity` level. A stolen voice's last output fades for 2 ms
  while the new strike fades in; there is no unbounded extra tail voice.

The independent analytical render anchors in
`devices/instrument/tests/data/modal-v1-reference.txt` pin revision 1 at its default controls,
48 kHz, key 60 and velocity 0.8. They are self-authored CC0 data, not recorded reference audio.
Acoustic quality is not established by matching this mathematical reference.

### Bar bodies (revision 3)

Marimba bar and Vibraphone bar are experimental physical models of one struck bar per key: a
free-free bar's modes, excited by a mallet whose contact time depends on how hard and how fast it
strikes. They are not calibrated against recordings and claim no likeness to a particular
instrument. Each bar has a tube resonator under it; the vibraphone motor, the damper pedal and
dead strokes are not modelled yet. Struck, Sample and Hybrid behave as described above whatever
these controls say.

**Tuning.** A key sets the fundamental `f1` in equal temperament (A4 = 440 Hz). Mode `n` sounds at
`f1 * ratio_n(key)`. `U_n` are the uniform free-free bar's ratios `(beta_n / beta_1)^2`, where
`beta_n` is the `n`-th positive root of `cos(beta) * cosh(beta) = 1` (1, 2.7565, 5.4039, 8.9330 …).
A tuned mode blends the profile's target `T_n` with `U_n` geometrically (in cents) by a register
weight `w_n(key)` that is 1 at and below the first key, 0 at and above the second and linear in
between: `ratio_n = T_n^w_n * U_n^(1 - w_n)`. Modes above the last tuned mode keep the uniform
bar's spacing from it: `ratio_n = ratio_last * U_n / U_last`.

| Profile | Tuned targets | Register weights | Last tuned mode |
|---|---|---|---|
| Marimba bar | `T_2 = 4`, `T_3 = 10` | `w_2`: keys 84 → 96; `w_3`: keys 60 → 79 | 3 |
| Vibraphone bar | `T_2 = 4` | `w_2 = 1` at every key | 2 |

**Decay.** Each mode's time to lose 60 dB depends on its frequency `f` by the profile's material
law, scaled by Body decay `D` relative to its 2-second default. Marimba bar (wood) uses the loss
law of Chaigne & Doutaut, an amplitude decay rate `alpha(f) = a0 + a2 * f^2` with
`a2 = 2 * pi^2 * eta`, `eta = 9.4e-7 s` for rosewood (Rucz et al. 2021) and `a0 = 1.5 / s`, so
`T60(f) = ln(1000) / alpha(f) * D / 2`. `a0` is chosen so that a low bar rings near the 3 to 4 s
Stevens gives for a marimba bar over a detuned tube; a bare F4 bar then rings 1.8 s, shorter than
the 3.03 s Rucz et al. measured on a thinner xylophone bar.
Vibraphone bar (aluminium) uses `T60(f) = 8 s * (1 + (261.63 / 1500)) / (1 + f / 1500) * D / 2`;
no per-mode measurements of vibraphone bars were found, so its law is an assumption.

**Bar and strike position.** The bar's mass is `M(key) = M_ref * 2^(-(key - 60) / 24)`, with
`M_ref` 0.4 kg (Marimba bar) or 0.5 kg (Vibraphone bar); every mode's modal mass is `M / 4`.
Mode `n`'s shape is the uniform free-free shape
`phi_n(x) = (cosh(beta_n x) + cos(beta_n x) - s_n (sinh(beta_n x) + sin(beta_n x))) / 2` with
`s_n = (cosh(beta_n) - cos(beta_n)) / (sinh(beta_n) - sin(beta_n))`, which is 1 or -1 at the ends;
the second mode has a node at the center. Strike position `p` measures from the center to the
end: the contact point is `x = 0.5 * (0.98 - p) / 0.96` of the bar's length, so the lowest
setting strikes the center and the highest the end.

**Mallet.** Velocity sets the impact speed `v = 4 m/s * velocity`. The mallet has mass
`m = 0.025 kg` and a contact force `F = K * d^2.5 * (1 + lambda * d')` while it compresses
the bar's surface by `d > 0` (never negative, so it does not stick). Mallet hardness `h` sets the
contact time the mallet would have against a rigid surface at 1 m/s,
`tau_ref = 1.5 ms * (0.4 / 1.5)^h` (1.5 ms soft to 0.4 ms hard, the range of contact times in
Rucz et al. 2021, whose 35 g mallet at 1 m/s touched for 0.7 ms), from which
`K = 3.5 * m / (2 * d_ref^3.5)` with `d_ref = tau_ref / (2 * I)` and
`I = sqrt(pi) * Gamma(1 + 1/3.5) / Gamma(1/2 + 1/3.5)`; and the dissipation
`lambda = 0.05 + 0.45 * (1 - h)` s/m. Harder and faster strokes therefore touch the bar for a
shorter time and excite higher modes: brightness follows velocity and hardness without a filter.
Below middle C the mallet is softer, as players use graded sets with softer mallets for the low
bars: the hardness used is `max(0, h - 0.3 * clamp((60 - key) / 36, 0, 1))`.

Mallet model selects how a stroke reaches the modes. Both drive each mode, as a damped
oscillator, with `phi_n(x) * F(t) / (M / 4)`, integrated exactly over each sample for the force
the model gives.

- **Contact** (the default) simulates the mallet against the bar. The mallet starts at the bar's
  surface at the stroke's sample, moving at `v`; the compression is the mallet's position less
  the bar's displacement at `x`, the sum of `phi_n(x)` times each mode's displacement. Each
  sample is divided into `S` equal steps, `S = clamp(ceil(4 * omega_c / sample_rate), 1, 32)`,
  where `omega_c` is the angular frequency of the contact's highest stiffness against the
  reduced mass of mallet and bar (see Pulse), at the largest compression a rigid surface would
  allow. Within a step the force is held constant, each mode advances exactly, and the mallet
  moves by semi-implicit Euler. A stroke on a ringing bar meets it where it is and as it moves.
  The contact ends when the mallet leaves the surface, or after 20 ms; a mallet that has not
  reached a receding surface after 10 ms gives up.
- **Pulse** applies a half-sine force `F(t) = (pi * J / (2 * tau)) * sin(pi * t / tau)` for
  `0 <= t <= tau`. The bar is treated as a point mass `m_b = 1 / sum(phi_n(x)^2 / (M / 4))` over
  its sounding modes, with the reduced mass `mu = m * m_b / (m + m_b)`. The impulse is
  `J = (1 + e) * mu * v` with restitution `e = max(0, 1 - 2 * lambda * v / 3)`, and the duration
  `tau = 2 * I * d_max / v` with `d_max = (3.5 * mu * v^2 / (2 * K))^(1 / 3.5)`. Strokes add
  linearly to what the bar already does.

A new stroke on a bar whose previous contact or pulse has not finished replaces it; the rest of
the earlier stroke is dropped.

**Torsion.** A stroke lands a little off the bar's center line, so a Marimba bar also twists.
Its first two torsional modes sound at `T_n(key) * f1`, from the measurements of one rosewood
marimba (La Favre): `T_1` is 1.56 at key 36, 1.8 at key 43, 2.05 from key 50 to 59 and 1.87 from
key 60 up, linear in between, so it lies between the first two bending modes (as Yoo, Rossing &
Larkin 2003 report for concert marimbas); `T_2` is 9.1 at key 36 and 7.6 from key 47 up. They
decay by the material law like the bending modes, have the shape `0.2 * cos(n * pi * x)` at the
contact point (an offset of a fifth of the cross-section's radius of gyration, an assumption) and
modal mass `M / 2`, and join the output at a quarter of a bending mode's weight for their
frequency, since they radiate weakly (Bork et al. 1999). At 16 modes per voice a Marimba bar has
14 bending and 2 torsional modes, at 8 it has 7 and 1. Vibraphone bar has no torsional modes: no
measurements of them were found.

**Mallet noise.** While the mallet touches the bar, the stroke also sounds a short noise of its
own, the knock of the mallet's head: white noise, high-passed at
200 Hz and low-passed at `0.6 / tau` (tau as for Pulse, so harder and faster strokes knock
brighter), multiplied in each sample by the contact force and by `3e-5 * sqrt(M(key) / M_ref)`
per newton. Each stroke starts its noise afresh from its own speed and mallet, so the same
stroke knocks the same whatever the bar did before, and different strokes knock differently. It
ends with the contact and goes to the output only: the bar's motion is the same
with or without it. It is an attack residual, not a model of the mallet head's vibration.

**Sound.** The output is each mode's velocity weighted by Brightness `b` as a tilt,
`(f_n / f1)^(b - 0.5)`, summed and scaled by `0.08 * sqrt(M(key) / M_ref)`, which keeps the level of
light, high bars comparable with heavy, low ones. Quality selects 8 or 16 modes; modes at or above
0.45 times the sample rate are left out of the bar, its point mass and its output. Structure has
no effect on bar bodies.

**Resonator.** The tube under each bar is one damped resonance tuned to the bar's fundamental
`f1`, with quality factor 60 (decay rate `pi * f1 / 60`; measured tube damping gives 57 to 68:
Rucz et al. 2021, Soares, Debut & Antunes 2022). The first mode's velocity drives it, and
its own velocity joins the output with the first mode's weight: once it has built up, it adds
`4 * r` times the first mode's output, in phase with it (the tube, not the bar, radiates most of a
mallet instrument's fundamental), where `r` is the Resonator control (0 to
100 %, default 100 %); a tuned tube raises the fundamental by more than 10 dB (Rucz et al.
2021). A low tube builds up and dies away more slowly than a high one. The tube draws its energy
from the bar, so the fundamental sounds stronger and shorter: the first mode's amplitude decay rate
grows by `r * 8 / s * (f1 / 349 Hz)^0.75` for Marimba bar, fitted to a bare F4 bar's 3.03 s
shrinking to 0.67 s over a tuned resonator (Rucz et al. 2021) and to a low D sharp ringing 3 to 4 s
over a detuned tube and 1 to 2 s over a tuned one (Stevens); and by `r * ln(1000) / 12 s` for
Vibraphone bar, an assumption that keeps middle C near the 5.7 s overall decay Wang et al. 2012
measured on a vibraphone. The tube follows the pitch wheel with its bar; at 0 % there is no tube. A tube above the
anti-alias margin is left out with its mode.

**Stereo.** The bars lie in a row, so each bar body's voice is panned by its key: pan
`w * clamp((key - 60) / 36, -1, 1)`, low keys to the left and high keys to the right, by the
equal-power law scaled to unity at the center, where `w` is Stereo width (0 to 100 %, default
50 %). The pan is fixed when the bar takes its voice. Struck, accepted profiles and fitted sets stay
in the center on both channels, as before.

**More bodies.** Body's later entries keep the earlier ones' values (Struck 0, Marimba bar 1,
Vibraphone bar 2) and add Xylophone bar (3), Glockenspiel bar (4) and Kalimba tine (5). Unless
stated here, they behave as Marimba bar.

| Body | Tuned targets (register weight) | Torsion `T_1`, `T_2` | Decay law, `T60(f)` at Decay 2 s | Tube or box | `M_ref` | Hardness added | Level |
|---|---|---|---|---|---|---|---|
| Xylophone bar | `T_2 = 3`, `T_3 = 6` (full at every key) | 1.98, 4.07 | the rosewood law | tube as Marimba bar | 0.156 kg | +0.3 | 0.6 |
| Glockenspiel bar | measured ratios 2.71, 5.15, 8.43, 12.21 for modes 2 to 5, uniform beyond | 3.57, 7.07 | `4 s * (1047 Hz / f)^1.5` | none | 0.7 kg | +0.4 | 3 |
| Kalimba tine | `T_2 = 5.63`, `T_3 = 14`, on clamped-free modes | none | `2.5 s * (261.63 Hz / f)` | box at 480 Hz, quality 10, steady gain 1, no added damping | 0.008 kg | 0 | 0.6 |

Level multiplies the body's output weights and mallet noise beside the bar mass law (Marimba bar
and Vibraphone bar are 1); it is measured so that each body's loudest key peaks between a tenth and
four times Struck's at full velocity, as for the first two bodies.

The xylophone's 1 : 3 : 6 is a thinned-bar profile (Gough 2007, after Fletcher & Rossing), its
torsional ratios those of the untuned rosewood bar Rucz et al. measured, and its bar mass theirs
(135 g at F4). The glockenspiel's bars are not tuned beyond the fundamental; its ratios are those
of a measured C6 bar (Gough 2007, after Fletcher & Rossing), and its decay law an assumption chosen
so that only the first two partials still sound after 0.2 s, as Gough describes. Kalimba tine's
ratios are the mean measured first overtone of a five-tine kalimba (Chapman 2006, 5.3 to 5.9, where
an ideal clamped-free tine gives 6.27) and the second prominent overtone of an mbira (McNeil &
Mitran 2008); its decay law and box quality are assumptions, and its box frequency comes from a
builder's figure of 440 to 520 Hz (low confidence).

**The tine.** Kalimba tine's modes have clamped-free shapes, `phi_n(x)` 0 at the clamp and 1 or -1
at the free end, where `x` is `1 - 0.5 * p` of the tine's length from the clamp for Strike position
`p`. A tine is plucked, not struck: the finger bends it statically at `x` by `5e-4 s * v` (2 mm
at full velocity) and lets go, so it starts from that deflection at rest, each mode's share
divided by `sqrt(1 + (omega_n * t)^2)`, where `t` is the mallet's contact time at the stroke's
speed (a softer finger rounds off the higher modes). A pluck adds to what the tine already does
and has no mallet noise. The box resonance sits at its fixed frequency, driven by the tine's whole
weighted output, and does not follow the pitch wheel. Kalimba tine rings freely like Marimba bar.

**Shaping controls.** Every bar body (not Struck) has four more controls, neutral at their
defaults, that shape the selected body rather than replace it:

- **Tuning** (0 to 100 %, default 100 %) multiplies every tuned target's register weight, so 0 %
  leaves the bar's or tine's natural ratios (uniform free-free, or ideal clamped-free).
- **Ring** (0 to 100 %, default 50 %) multiplies each mode's time to lose 60 dB by
  `(f_n / f1)^(ring - 0.5)`: higher settings let the upper modes ring longer, lower ones damp them.
- **Torsion** (0 to 100 %, default 50 %) scales the torsional modes' output weight by `2 * torsion`.
- **Mallet weight** (0 to 100 %, default 50 %) sets the mallet's mass to `25 g * 2^(2 * weight - 1)`
  (12.5 to 50 g; Rucz et al. used 35 g, McAdams et al. 12 g).

A body's added hardness is added to Mallet hardness after the graded set, capped at 100 %.

**Coefficient changes.** When a re-strike, damping or the pitch wheel changes a ringing bar's
frequencies, decays or weights, the step this would make in its output fades out linearly over
2 ms instead of sounding as a click.

**One body per bar.** A key is one bar. A note on a key whose bar still sounds strikes that same
bar again, whether the key is held, released or damping, so a roll keeps one voice and a stroke
excites the bar's current motion. Otherwise the bar takes a silent voice, or else the voice
struck longest ago; a stolen voice's output fades for 2 ms, as in Struck. A re-strike applies the
current controls to the ringing bar, keeping each mode's motion: a mode that leaves the
sounding set stops. A key whose sounding voice belongs to another body takes a new voice. This
policy is the device's own until the shared voice lifecycle work (#1632) can express a
per-key body; it adds no allocator to the shared crates.

**Release and pedal.** Marimba bar rings freely: note-off and the sustain pedal do not damp it.
Vibraphone bar is damped on note-off, unless the sustain pedal holds it, and when the pedal lifts
for released keys: damping caps every mode's time to lose 60 dB at Release, keeping its phase; a
new stroke restores the profile's decay. Damping caps the tube's decay the same way. All notes
off damps both bodies the same way. Pitch
wheel retunes a ringing bar as it retunes Struck.

A bar whose state stops being finite falls silent instead of producing invalid output.

### Live values for the panel

Instrument hands its panel seven live values ([ADR 0032](../decisions/0032-device-readouts.md)),
written at the end of every block, so the editor can show what a note does
([instrument-editor.md](instrument-editor.md) › Expanded editor):

| Readout | Value |
|---|---|
| `#r0` to `#r4` | The energy of the body's first five modes, 0 to 1. For each sounding modal voice: the mode's amplitude, divided by the largest sum of its first five amplitudes since the voice's last strike, times that strike's velocity; the largest over the voices |
| `#r5` | Seconds since the last note-on, 0 to 60 (60 before the first) |
| `#r6` | The last note-on's velocity, 0 to 1 |

A body's first five modes are the ones it was given first: Struck's and a fitted set's first five
resonances, a bar's or tine's five lowest bending modes. A mode's amplitude is the size of its
rotating state (its output weight times its displacement and velocity together), so it falls as
the mode decays and does not flicker with its phase. A source with no modal voice sounding hands
zeros for `#r0` to `#r4`. Working the values out reads each voice's first five modes once per
block; nothing allocates or locks.

## Import and project state

`device.loadSample` accepts Instrument and loads an ordinary local audio file. The command is
one undoable project edit and selects Sample, so the next note plays the imported source.
Like manually selecting Source, import overrides an enabled Source automation lane while keeping
its points. A held-note continuation and its grains were fitted to the previous recording, so the
import removes them in the same edit ([held continuation](instrument-held-continuation.md)); a morph
target, another Instrument's, stays. Undo restores the previous source reference, Source value, continuation and
lane state together; redo restores the complete import.
Root defaults to MIDI 60. The explicit [local analysis workflow](instrument-analysis.md) can
propose a root from the loaded audio; the person checks it and accepts it in one undo step,
including the normal root-automation override. Completion itself changes nothing. Automatic
segmentation and physical-model fitting are not part of that pitch proposal. Source bytes use the
existing decoded-audio and sample-reference lifecycle: project save rebases the path, keeps
an absolute fallback, and the existing collect/missing-file/relink workflow applies.

All sound controls are stored as stable native parameter IDs. `model_revision` is metadata in
the existing native parameter state, hidden from the stock panel; a newly added Instrument stores
3. Revision 3 adds Body, Mallet hardness, Mallet model, Resonator, Stereo width, Tuning, Ring,
Torsion and Mallet weight, and its Struck body is revision 1's
renderer unchanged. A stored 1 is therefore read as revision 3: a revision-1 project has no Body
value, so it opens on Struck with the new controls at their defaults and renders exactly as
before. A project without a stored revision is read as revision 1. Revisions 2 and 4 render an
accepted profile or a [fitted model set](instrument-modal-fitting.md) and ignore Body, Mallet
hardness, Mallet model, Resonator, Stereo width, Tuning, Ring, Torsion and Mallet weight; adopting a profile stores 2, adopting a set stores 4.
The device never rewrites the stored value, so an older build that knows only revisions 1 and 2
silences a revision-3 project's modal body, but plays Struck for a revision-1 project in which a
bar body was chosen later. Unknown
revisions retain their value and silence the modal body rather than running another revision.
This temporary metadata parameter is not a sound control; export adapters must preserve it in
state without exposing it as an automatable control. Future revisions must preserve the rendering
contract of revisions 1 to 4 or provide a migration and retained renderer. The sample reference is `suhina-sample-v1`,
independent of the model revision. Opening a project decodes its local source and restores
controls; it never refits. Portable plug-in assets are not implemented by this source-reference
contract, which currently belongs to the stock project's model layer.
Revision-2 profile bytes have their own bounded `instrument_modal_profile` extension; changing
or moving a sample reference cannot overwrite them. Graph identity includes their content, and
project save/reopen restores the accepted modes without a recording, fitting run or cache.
Missing, invalid or incompatible profiles silence the modal layer, while sample playback stays
independent. The canonical format and atomic adoption command are in the profile specification.

## Bounds and quality gates

The modal core has at most 256 active modes and no dynamic storage. A bar's contact runs at most
32 steps per sample for at most 30 ms per stroke. The sampler is configured
for at most 16 voices; Hybrid can therefore run 16 modal and 16 sample voices together. Sample
rendering reuses the shared runtime and its documented source limits. Preparation, decoding and graph
replacement happen away from the audio callback. Rendering, note events, parameter changes
and reset perform no allocation, deallocation, locking, logging or I/O.
The final mix saturates only at the finite `f32` limits, including when positive output gain
would otherwise overflow an extreme imported float sample. This is not an audio limiter.

Deterministic tests cover tuning/decay, bounded invalid inputs, note release/pedal/reset,
identical output across block partitions, sample rendering and project reopen. For the bar
bodies they also cover mode placement, brightness rising with velocity and hardness, strike
position against the mode shapes, repeated strokes on one bar never gaining more energy than the
strokes brought, low sample rates with the hardest mallet, and render anchors of both profiles
and both mallet models. A release-mode
benchmark reports fixed rendered-frame workloads rather than making CI pass on wall-clock
thresholds. The initial development reference machine is a Ryzen 5 5600X; this is a measurement
context, not a claim of a measured real-time polyphony budget. The provisional acceptance target
is at most 20% of one core on average at 48 kHz / 64 frames with all 16 voices, including the
dense-retrigger workload, and a 99th-percentile block shorter than one block deadline. Modal
voice state is bounded below 15 KiB per voice (a revision-4 voice carries 128 fitted resonators
with their stereo weights, its held layer and its noise tail; a voice holds one body at a time: 16 struck modes, a 16-mode bar with its contact, or the fitted resonators;
the sixteen voices are one heap allocation made when the Instrument is built); the whole runtime
target is 256 KiB, excluding
shared source PCM and the SDK's prepared stretch buffers. Report those exclusions with the
measurement rather than calling them free. `cargo run --release -p suhina-device-instrument
--example benchmark` measures Modal, Sample and Hybrid at 64/256 frames, with pitch movement
every block and a separate 16-retriggers-per-block workload, and the bar bodies with rolls on
sixteen bars. Listening and calibrated acoustic
quality remain separate release gates.

## Not yet

The complete plan remains in #1579. No family F01-F18 is declared complete by this prototype.
Calibrated piano, bowed/plucked strings, winds, brass, reeds, voices, percussion and the other
planned families still need their own model, independently licensed references, articulation
coverage and listening validation. Folder/multisample import builds on the shared zone work
in #739; model candidates, automatic fitting, provenance and portable preset bundles remain
future work. The broader resonator request #394 also includes excitation and coupling models
that this first struck body does not supply. The bar bodies still lack the vibraphone motor
and damper pedal, dead strokes, resonances of the tube above its first, and calibration (#1609). MPE (#921) and CLAP/VST3 exports (#931) are parallel
implementation workstreams that must use this same core.

## Sources

- Self-authored modal model: each mode is a complex oscillator multiplied by
  `exp(-ln(1000)/(sample_rate*decay_seconds))` per sample; a finite normalized sum is its output.
- Existing shared sample contract: [Sampler](sampler.md).
- Native device architecture: [ADR 0004](../decisions/0004-built-in-devices.md).
- Bar modes, mode shapes and mallet contact: [F11 research](../research/instrument-f11-mallets.md)
  and its sources (Fletcher & Rossing; Chaigne & Doutaut 1997; Hunt & Crossley 1975; Avanzini &
  Rocchesso 2001).
- More bodies: C. Gough, "Musical Acoustics", ch. 15 of the Springer Handbook of Acoustics
  (2007), pp. 649–651; D. M. F. Chapman, Canadian Acoustics 34(3):26–27, 2006; L. McNeil,
  S. Mitran, J. Acoust. Soc. Am. 123(2):1169–1178, 2008.
- Values of the bar bodies: P. Rucz et al., J. Acoust. Soc. Am. 149(5):3200–3212, 2021 (bar and resonator decay, resonator gain and damping, rosewood loss factor,
  mallet contact times); M. Soares, V. Debut, J. Antunes, 53º Congreso Español de Acústica 2022
  (tube damping); L. H. Stevens, "The Acoustics of Resonators" (resonator decay in the low
  register); La Favre, measurements of the torsional modes of a rosewood marimba
  (lafavre.us); J. Yoo, T. D. Rossing, M. Larkin, "Vibrational modes of five-octave concert
  marimbas", SMAC 2003; I. Bork et al., Acustica 85, 1999; S. McAdams et al., J. Acoust. Soc.
  Am. 115(3), 2004 (the loss law's form); Wang et al., ICSV19, 2012 (vibraphone decay). The contact time against a rigid surface is the closed-form duration of a mass
  striking a spring `K * d^alpha`.
