---
description: The profile-driven Double Bass instrument - four low bowed strings (E1-A1-D2-G2), thermal bow friction, finger pads, a scaled body modal bank, Low/Balanced/High quality solver rates, 3 kHz controls, character and articulation layers, pressure-coupled vibrato, harmonics, shared resonance and chord roll, optional room/finish stage, performance profiles, expressive MIDI, knock/prep and panic handling
read_when: Double Bass, double bass, upright bass, bowed string, E1, A1, D2, G2, bow force, bow speed, sounding point, rosin, finger pressure, vibrato, harmonics, articulation, chord roll, resonance, finish, performance profile, legato, expression, physical model instrument, device panel
type: spec
status: current
last_verified: 2026-12-24
covers:
  - devices/double-bass/**
  - crates/strings-core/**
---

# Double Bass

Double Bass is Suhina's built-in low-register bowed-string instrument (`devices/double-bass`,
`suhina-device-double-bass`). It is a thin profile-driven wrapper around the shared physical
engine in `crates/strings-core`: it supplies the Double Bass `InstrumentProfile`, parameter
mapping and defaults, the same instrument finish stage, host MIDI/note bindings and
compact/expanded panels as Violin, while the solver, friction law, fingerboard contact,
articulation layer and voice allocation are shared ([Violin](violin.md)). The model produces
the sound itself; it plays no samples and applies no audio effects.

## Instrument profile

The Double Bass profile is `strings_core::profile::presets::double_bass()`, built in Rust,
serialized at `devices/double-bass/profiles/double-bass.json` and
`crates/strings-core/profiles/double-bass.json`, and validated by `InstrumentProfile::validate()`
before an engine is prepared. It derives from the Violin profile and replaces the
instrument-specific values:

- **Tuning and strings:** E1, A1, D2 and G2 open strings (MIDI keys 28, 33, 38, 43), fourths
  between strings, A4 = 440 Hz and playable range E1 through G3 (keys 28..=55). Scale length is
  1.06 m. Characteristic impedances are 0.85, 0.65, 0.50 and 0.40 N·s/m; tensions 140, 130, 120
  and 100 N; base T60 5.5, 5.0, 4.4 and 3.8 s; torsion frequency ratios 4.8, 5.0, 5.2 and 5.3.
  String mass density is derived from impedance and tension (`mu = Z² / T`).
- **Body:** the 26 Violin body modes are pitch-scaled by 0.36 (97.1 Hz to 2.88 kHz) with output
  trim 3.8, vertical coupling 0.7, direct bridge mix 0.035 and knock gain 0.8; the reference
  admittance table is recalculated from the scaled modes. This is a derived bass-sized profile,
  not a separate measured double-bass modal fit.
- **Bow and fingerboard:** default bridge distance 55 mm, contact time constant 5.5 ms, bow-speed
  attack/release 20/30 ms, position time constant 1.8 ms and pluck time 6 ms; finger pads are
  12 mm wide, 18 mm string spacing apart, with a 5.5 ms pad smoothing time constant and the
  shared `1500 * pressure^4` dimensionless impedance law.
- **Character and performance:** spiccato 150 ms with 75 ms release and 60 ms lift; tremolo
  8 Hz with 5.5 ms smoothing; Body / Air corner 1.2 kHz; bow-force/rosin/stroke scaling 1.2,
  1.2 and 1.2 with bow-speed scale 1.1; vibrato depth scale 0.95 and rate scale 0.85; legato
  time scale 1.15; register split at 70/300 Hz with low gain 1.15 and high gain 0.9, and low
  register damping 0.8; sympathetic scale 0.9. A double-bass wolf-note model is centered at
  62 Hz (Q 9, gain 0.1, maximum feedback 0.2, clamped to a body mode).
- **Rosin:** the shared Woodhouse-Galluzzo thermal friction constants remain those of the
  Violin profile.
- **Pitch compensation:** a 28-point table from E1 to G3 counteracts the bowed stick-slip phase
  sharpening so the played range stays in equal temperament at the default setup.
- **Quality:** Low selects 10 body modes at a 96 kHz fixed solver rate with sympathetic scale
  0.25; Balanced selects 26 modes at 192 kHz (sympathetic scale 1.0); High selects 26 modes at
  384 kHz (sympathetic scale 1.0).

`DoubleBass::with_profile` accepts any validated `InstrumentProfile`, and
`DoubleBass::with_rate` builds the default Double Bass at a supported host rate (8 kHz to
384 kHz). The shipped profile is tested for validation and JSON round-trip with the other
`strings_core` presets.

## Model and behavior

Double Bass uses the shared coupled string/bridge/body solver with horizontal and vertical
transverse travelling waves plus torsion, a thermal stick-slip bow friction law with precomputed
tables and capped root solves, two-point finger pads, sleeping body modes and sparse sympathetic
open strings. Up to two strings bow at once for double stops; a third note steals the oldest
bowed string. The same performance layer provides Expression (default), LegatoMono and
RawPhysics modes, legato/portamento with continuous pad and string-length transitions, shift
feathering, string-crossing dip, configurable CC11/CC1/Aftertouch expression and range, attack
shaping, seeded humanize, bow direction and bow-lift release, articulations (Detache, Martele,
Spiccato, Tremolo, Retake), pressure-coupled vibrato, natural/artificial harmonics, shared
string resonance, Body / Air blend and chord roll. The optional Room / Finish stage adds
near/far mic blending, early/late reflections, a dark-to-bright tilt and stereo output after the
body stage. FTZ/DAZ flushing is applied by the shared engine on the audio thread; hostile
control values are bounded; reset, CC 120, transport stop and profile rebuild clear all sounding
state immediately.

Pitch bend shifts sounding notes by ±2 semitones, and identified note instances (`NoteEvent::
Instance`) carry per-note pitch, pressure and timbre expression as described for Violin. The
Double Bass range accepts notes 28..=55; notes outside that range are ignored.

## Engine selection

**Engine** defaults to the experimental **Spectral** engine for now (`crates/strings-fft`,
wrapping the vendored FFT bowed-string library in `third_party/viola-ex-machina-synth` for the
Double Bass instrument, LGPL-2.1-or-later); **Waveguide** selects the physical `crates/strings-core`
engine. Switching engines resets sounding state and the finish stage; the shared performance
controls map onto the spectral engine for A/B comparison. The spectral path is an evaluation
spike: the upstream FFT engine still allocates and uses a channel on its host path, and per-note
expression is not represented there.

## Playback and controls

The Double Bass's parameter table has the same stable ids and ranges as Violin
(`devices/double-bass/src/params.rs`). Its bare parameter defaults differ to give a bass setup:

| Parameter | Range | Default | Meaning |
|---|---|---|---|
| Bow Force | 0.05 to 4.0 N | 1.15 N | normal force of the bow on the string |
| Bow Speed | 0.02 to 1.2 m/s | 0.24 m/s | bow travel speed |
| Sounding Point | 8 to 70 mm | 55 mm | bow contact distance from the bridge |
| Rosin Friction | 0 to 100% | 57% | friction gain |
| Bow Noise | 0 to 100% | 9% | seeded bow-hair unevenness |
| Finger Pressure | 0 to 100% | 87% | pad impedance: light/harmonic, buzz or stopped |
| Pressure Vibrato | 0 to 100% | 0% | finger-pressure coupling to vibrato width and rate |
| Harmonic | choice | Off | Off, natural/artificial octave, twelfth or 15th |
| Vibrato Depth | 0 to 80 cents | 0 | finger vibrato depth (mod wheel adds up to 50 cents) |
| Vibrato Rate | 3 to 9 Hz | 4.6 Hz | finger vibrato rate |
| Vibrato Delay | 0 to 2 s | 0.20 s | delayed vibrato onset |
| Attack Sharpness | 0 to 100% | 55% | soft-to-accented attack ramp and rosin burst |
| String Damping | 0 to 100% | 45% | string decay and high-frequency loss |
| Bow Lift / Decay | 0.02 to 1.5 s | 0.30 s | bow lift ramp and decay after note-off |
| Body Resonance | 0 to 100% | 32% | modal body coupling around the neutral level |
| Body / Air | 0 to 100% | 0% | high-passed bridge presence against the modal body |
| String Resonance | 0 to 100% | 100% | shared open/unplayed-string sympathetic mix |
| Body Knock | 0 to 100% | 0% | modal body knock/attack transient |
| String Prep | 0 to 100% | 0% | prepared-string damping and buzz |
| Mute | toggle | off | practice mute: darker, damped string and body |
| Pizzicato | toggle | off | plucks notes started while on |
| Quality | choice | Balanced | Low/Balanced/High modal count and solver rate |
| Pan | -1 to 1 | 0 | stereo balance |
| Volume | -36 to +12 dB | 0 dB | output gain |
| Play Mode | choice | Expression | Expression, LegatoMono or RawPhysics |
| Expression CC | choice | CC11 | CC11, CC1 Mod Wheel or Aftertouch expression source |
| Transition / Glide | 0 to 0.5 s | 0.08 s | legato glide time |
| Humanize | 0 to 100% | 20% | seeded stroke timing/force/intonation variation |
| Auto Bow Direction | toggle | on | alternating down/up strokes with phrase reset |
| Expression Min | 30 to 100% | 40% | lowest physical bow-energy fraction |
| Expression Max | 30 to 100% | 100% | highest physical bow-energy fraction |
| Bow Reversal Window | 0 to 0.08 s | 0.02 s | micro down/up ramp before a new stroke |
| Shift Feathering | 0 to 100% | 35% | brief pad-pressure reduction during wide glides |
| String-Crossing Dip | 0 to 100% | 35% | force reduction and contact nudge on crossings |
| Legato Threshold | 0 to 250 ms | 30 ms | gap below which the next note becomes legato |
| Hair Tilt | 0 to 100% | 50% | edge/full-hair contact character |
| Stroke Variation | 0 to 100% | 0% | extra seeded per-stroke variation |
| Bow Engagement | 0 to 100% | 50% | lifted/airy to planted bow contact |
| Articulation | choice | Auto | Auto, Detache, Martele, Spiccato, Tremolo or Retake |
| Chord Roll | 0 to 120 ms/note | 0 ms | staggered chord attack spacing |
| Performance Profile | choice | Manual | Manual, Classical Cantabile, Dry / Intimate or Expressive Live |
| Engine | choice | Spectral | Spectral = the experimental vendored FFT bowed-string engine (default for now); Waveguide = the physical `strings-core` engine (`crates/strings-fft`, LGPL-2.1-or-later, for A/B evaluation) |
| Mic Blend | 0 to 100% | 35% | near/far microphone blend in the finish stage |
| Room | 0 to 100% | 25% | early/late reflection room level |
| Finish | 0 to 100% | 50% | dark-to-bright tone tilt |
| Room / Finish | toggle | off | enables the optional finish stage |

New devices added to a project receive the `NEW_DEVICE` values in
`devices/double-bass/src/params.rs`: Classical Cantabile, Expression/CC11, bow force 1.15 and
speed 0.24, bridge distance 55 mm, rosin 57%, bow noise 9%, finger pressure 87%, vibrato
10 cents at 4.8 Hz with a 0.32 s delay and 50% pressure vibrato, attack sharpness 58%, damping
45%, bow lift 0.30 s, body 32%, string resonance 85%, Body / Air 25%, 12% transition glide,
21% humanize, 20% stroke variation, 26 ms bow reversal, 40% crossing dip, 35 ms legato
threshold, 20 ms chord roll, hair tilt 55%, bow engagement 65%, and the room/finish stage on
with 35% mic blend, 28% room and 51% finish. Existing projects keep the values stored with
their Double Bass.

## Panel

Double Bass uses the same two-canvas panel layout as Violin, built in Rust by
`devices/double-bass/src/panel.rs` (`suhina_device_double_bass::layout`). The compact 920 × 168
canvas places Bow, Fingers, Strings & Body, Output, a live Expression readout and the
switch/menu row; the expanded 1080 × 330 editor shows every parameter with larger dials and
labeled readouts. Every control is a typed SDK widget or theme-aware drawing and both canvases
mark every parameter as drawn so the generated list does not repeat them. With **Spectral**
selected, controls the FFT engine cannot use are dimmed, ignore input and show `Spectral engine
does not support this`; selecting **Waveguide** re-enables them. The panel loads from the registry
under the built-in id `double-bass` with display name `Double Bass`, title role `Instrument`.

## Tests and reference

`devices/double-bass/src/tests.rs` runs the device conformance checks and tests the Double Bass
range (E1 through G3), open/stopped tuning, double stops and third-note stealing, pizzicato,
mute, pitch bend, expression and pressure, identified note expression, choke, body knock,
quality modes and solver rates, reset/panic and transport stop, profile replacement, other host
sample rates, finish stage, performance profiles/articulations and the Waveguide/Spectral engine switch. The deterministic 48 kHz
phrase reference lives at `devices/double-bass/tests/golden/default.f32` and is compared within
1e-5 per sample by `golden_tests.rs`.

## Limits

- The body profile is scaled from the shared 26-mode violin fit rather than fitted to a measured
  double bass; it keeps the resonance structure and tuning of the bass-sized profile, not a
  separate double-bass dataset.
- The same 4-string/32-mode fixed storage and two-bowed-string limit apply as for Violin.
- Pitch compensation is calibrated at the default double-bass setup and can leave small
  residual detuning under extreme bow force, damping or finger pressure settings.

## Sources

- J. Woodhouse and P. Galluzzo, "Enhanced Tribological Modelling of Violin Rosin", *Tribology
  Letters* **73**, 128 (2025), CC BY 4.0: friction curves, temperature yield behavior and heat
  balance.
- J. H. Smith and J. Woodhouse, "The tribology of rosin", *Journal of the Mechanics and Physics
  of Solids* **48**, 1633-1681 (2000): thermal friction model origin.
- H. Mansour, J. Woodhouse and G. P. Scavone, "Enhanced Wave-Based Modelling of Musical Strings.
  Part 2: Bowed Strings", *Acta Acustica united with Acustica* **102**, 1094-1107 (2016):
  transverse/torsional travelling waves and contact impedance.
- H. Beigi and G. Conneely, "Learned Bow Control on a Measured Bowed-String Model: Two Minimum
  Bow Forces and the Imitation of a Steady-State Tabulation", Columbia University technical
  report (2026): measured string impedance and implicit friction solve.
- C. Desvages and S. Bilbao, "Two-polarisation finite difference model of bowed strings with
  nonlinear contact and friction forces", DAFx-15 (2015), and E. Maestre, C. Spa and J. O. Smith
  III, "A bowed string physical model including finite-width thermal friction and hair
  dynamics", ICMC-SMC 2014: two polarizations, bow contact and body admittance.
- "A Playable Violin Simulation", virtu.is (December 2026): scope and presentation of the shared
  physical-model bowed-string design.
