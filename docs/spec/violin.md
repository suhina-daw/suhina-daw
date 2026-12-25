---
description: The profile-driven Violin instrument - four bowed strings, thermal bow friction, finger pads, a fitted body modal bank, Low/Balanced/High quality solver rates and modal banks, 3 kHz controls, character and articulation layers, pressure-coupled vibrato, harmonics, shared resonance and chord roll, optional room/finish stage, performance profiles, expressive MIDI, knock/prep and panic handling
read_when: Violin, violin, bowed string, bow force, bow speed, sounding point, bridge distance, rosin, hair tilt, bow engagement, finger pressure, vibrato, harmonics, articulation, chord roll, resonance, finish, performance profile, legato, expression, thermal friction, Helmholtz, sympathetic strings, physical model instrument, device panel
type: spec
status: current
last_verified: 2026-12-23
covers:
  - devices/violin/**
  - crates/strings-core/**
---

# Violin

Violin is Suhina's built-in bowed-string instrument (`devices/violin`,
`suhina-device-violin`). It is an original physical model built from published open acoustics
research: four strings modelled as travelling waves in two transverse polarizations and
torsion, a thermal stick-slip friction law for the bow, two-point finger pads for stopping the
string, and a body modal bank fitted to measured bridge mobility. The model produces the sound
itself; it plays no samples and applies no audio effects. The post "A Playable Violin
Simulation" (virtu.is, December 2026) and the papers it cites set the scope; the equations and
parameters here are Suhina's own implementation from the public literature. The shared physical
engine lives in `crates/strings-core` (`profile`, `solver`, `friction`, `fingerboard`,
`articulation`, `voice` and `engine`); `devices/violin` is the thin Violin wrapper supplying its
profile, parameter mappings, panel and finish stage. The engine does not model hands, arms,
collision or fingering kinematics.

## Instrument profiles

All physical constants live in a serializable `InstrumentProfile`
(`crates/strings-core/src/profile/mod.rs`, `serde` JSON preset; built-in presets in `profile/presets.rs`): equal-tempered tuning and key range,
scale length, per-string open note, linear mass density, tension, derived characteristic
impedance (`sqrt(mu * T)`), base T60, loss-pole reference, torsion ratios/decrease and
sympathetic coupling, body modes (frequency, Q/damping, modal mobility residue), bridge
admittance reference points and output calibration, bow/contact time constants, finger-pad
constants, rosin friction/heat constants, the `character` block (hair tilt and bow engagement
gains, pressure-vibrato gains and attack/release constants, harmonic node pressure/force scales,
air blend corner/gain/modal cut, spiccato/tremolo timing and finish room/tilt constants), pitch
compensation and three quality levels (each with modal count, solver rate and sympathetic-coupling
scale). `validate()` checks finite values, counts, ordering, impedance consistency, character
ranges and all other ranges before anything is prepared.
`strings_core::solver::Solver::with_profile` and `Violin::with_profile` swap a validated profile
without changing the DSP solver; the viola, cello and double-bass profiles are existing built-in
presets.
The default Violin profile is built in Rust, with the shipped JSON at
`crates/strings-core/profiles/violin.json`; it round-trips through JSON and no dataset or audio is
embedded.

## Model

Each string (default G3 196.00 Hz, D4 293.66 Hz, A4 440.00 Hz, E5 659.26 Hz at A4 = 440 Hz) is
a digital waveguide:

- **Horizontal transverse motion** (the bowing direction), **vertical transverse motion** (toward
  and away from the fingerboard) and **torsion**, mapped to the surface velocity the bow sees.
  Each is a closed loop of four fractional-delay segments between the bridge, the bow contact,
  two finger-pad contacts 8 mm apart and the nut. The segments move smoothly as the finger stops
  the string, so pitch bend, vibrato and slurs retune the sounding length without a jump. The
  transverse wave speed is `c = 2 L f_open`; the torsional loop runs at the profile's ratio to
  the open-string frequency and is heavily damped.
- Characteristic impedances and damping follow the profile's measurement-based string values.
  The three polarizations of one string share the bow contact: the bow force splits between the
  transverse and torsional channels by their admittances, as in Mansour, Woodhouse and Scavone,
  and the torsional surface velocity adds to the transverse velocity in the friction equation.
- A normalized loss filter and a loop gain set each string's frequency-dependent decay (base T60
  2.2 to 3.5 seconds for E to G at 50% String Damping, about 2.9 to 4.6 seconds at the default
  40%, with stronger high-partial damping than the bare fit). The one-pole lowpass is defined at
  48 kHz and scaled to the fixed solver rate as the same analog pole; its magnitude is
  normalized to unity at the sounding pitch, and a first-order DC-blocking highpass with the
  lowest corner that keeps sub-fundamental gain within the safe loop-gain budget (very low for
  low and mid notes, tightening only in the high register) keeps the loop bounded without
  injecting low-frequency phase lead. This prevents the high-note loop gain from clamping and
  collapsing the fundamental into a short, overdriven limit cycle, while preserving the
  high-partial rolloff. A stopped or open string's combined phase delay is compensated from the
  loop delay so the sounding pitch tracks the target pitch. The released string is damped to
  silence by the Release time.
- **Finger pads:** two shunt impedances 8 mm apart on the fingerboard. The dimensionless pad
  impedance `R/Z` is `1500 * pressure^4`; at the default 80% the string reflects cleanly from
  the bridge-side pad, while a light touch partially transmits and damps the string (producing
  muted/harmonic notes and a buzzy half-pressed region) and a firm touch stops the pitch. The
  pad is the same junction for all three polarizations. A released finger lifts its pad and the
  Release damping silences the string.
- **Bow and friction:** an implicit thermal rate-and-state friction law on the bow contact. The
  friction curve at the current contact temperature is
  `mu(v, T) = rosin_gain * h(v) * Y(T)` with
  `h(v) = 0.5 * sgn(v) * (|v| + 0.27)^-0.4` and the yield factor
  `Y(T) = 0.344 + 1.217 / (1 + exp((T - 28.34) / 12.96))`
  (`T` in kelvin above ambient), from Woodhouse and Galluzzo's enhanced tribological model;
  every curve and heat constant comes from `InstrumentProfile::rosin`. The friction curve, its
  slope and curvature, the yield factor and the sliding cooling term are prebuilt lookup tables
  at the active solver rate; the friction inner loop uses them and a small polynomial hyperbolic
  step, with exact transcendentals only on hostile out-of-range fallbacks. The contact heat state follows
  `T_eq = 299.5 * |mu| * |v_rel| / sqrt(|v_rel| + 0.011)` with
  `dT/dt = 1800 * sqrt(|v_rel| + 0.011) * (T_eq - T)` per second, integrated exactly over each
  sample (the profile stores `heat_gain = 299.5`, `cool_rate = 1800`, `cool_speed = 0.011`). At each sample the sticking force and the slipping branch are solved
  implicitly through the string's contact admittance (`v_rel = v* + F / (2 Z_eff)`), warm-started
  from the previous branch with capped Newton/bisection iterations (at most 8 bracket, 5 turning
  point and 8 root steps); this gives Helmholtz motion, stick-slip hysteresis, double slipping
  and the scratchy or raucous regimes at extreme settings. Seeded bow-hair unevenness gives the
  bow a little hiss; its amount is Bow Noise, and String Prep adds extra damping plus hair/buzz
  noise.
- **Bow:** a string's normal force ramps onto contact over a few milliseconds, the bow speed
  ramps in and out with the stroke, and a bowing note sounds while its key is down. Short
  stopped strings scale the attack and crossing ramp shorter with pitch so the high register
  starts on its fundamental rather than an upper mode, and the bowed/lifting string's bow speed
  is scaled by `sqrt(f / 440 Hz)` (clamped 1 to 2.5) so high notes stay in a clean Helmholtz
  motion across the Expression range instead of collapsing into an overtone or scratch at low
  bow energy. Up to two
  strings are bowed at once (double stops); a third note steals the oldest bowing string. Bowing
  one string moves the bridge, which feeds back into every string, so unplayed open strings ring
  in sympathy through the body and bridge coupling. The coupling is sparse and capped: while
  notes sound, at most three strings run at once (the active strings plus the best harmonic
  matches among idle open strings, at most two), and each quality level scales that idle
  coupling. A string whose envelope falls below the audibility floor sleeps and clears its
  delay lines, waking again on a note or significant bridge drive.
- **Performance layer:** **Play Mode** selects `Expression` (default),
  `LegatoMono` or `RawPhysics`. Note-on and legato transitions never zero the waveguide modal
  states or re-initialize the bow friction/thermal solver; string waves, loss states and friction
  continue across the transition. Expression keeps polyphonic double stops and treats overlapping
  or threshold-close notes on a reused string as legato: bow energy and string waves are
  preserved, the new pitch glides over **Transition / Glide** time scaled by interval and overlap
  velocity, and no new bow stroke or hard attack burst is triggered. The two-point finger-pad
  stopped/open contact layout and effective string length are interpolated continuously rather
  than switching branches, keeping stop/harmonic/buzz behavior intact. **Shift Feathering**
  briefly lowers pad pressure during wide shifts with a safe floor so firm stops glide instead of
  choking or spiking into buzz unless the player explicitly drives a light pressure. LegatoMono
  prefers a same-string finger transition when the new key is playable within a practical leap;
  when it must cross strings, the old lead gets a short bow lift while its ringing tail stays
  alive, the new string enters through a soft bow-crossing ramp, and **String-Crossing Dip**
  applies a brief bow-force reduction plus bridge-distance nudge. **Legato Threshold** (ms)
  turns a close note-off/note-on gap into the same legato transition; longer gaps start a new
  bow stroke. RawPhysics bypasses the layer and runs the old physical controls and allocation
  directly.
- **Bow direction and phrase state:** separated notes start a new bow stroke and alternate
  down/up when **Auto Bow Direction** is on (down-bow carries a slightly weightier bias); after a
  phrase gap with no held note the next stroke resets to down-bow. Each separated new stroke
  executes a micro **Bow Reversal Window**: bow speed ramps smoothly to zero over the first part
  of the window with brief extra damping/release, then ramps back up into the new stroke
  direction, avoiding a slammed re-attack. Voice steals use a short one-pole bow-lift release so
  the old string's residual energy blends out instead of being hard-zeroed; explicit panic/reset
  remains immediate. A deterministic seeded humanizer per stroke drives the `Humanize` macro:
  down/up asymmetry, tiny force/rosin/attack timing jitter and gentle intonation drift on shifts.
  `Attack Sharpness` and MIDI velocity shape the attack ramp and a brief rosin burst in
  Expression/LegatoMono; they do not hold a static volume for the whole note. Note-off starts a
  **Bow Lift / Decay** ramp that lowers bow force and speed smoothly before the bow leaves the
  string, letting the string decay into sympathetic resonance instead of hard-choking it.
- **Expression mapping:** continuous energy (bow speed) comes from one selectable source -
  **Expression CC** = CC11 (default), CC1 Mod Wheel or Aftertouch - through the existing 3 kHz
  one-pole smoother, decoupled from the pitch trigger. The player-facing 0..100% value and its
  panel readout stay full range, while the model maps it onto the user-configurable
  **Expression Min / Expression Max** physical bow-energy range (defaults 40% to 100%, with a
  safe floor of 30% on Expression Min) so low settings stay in a clean Helmholtz regime instead
  of stalling or scratching below about 30% raw bow speed. Channel pressure / optional CC adds
  **Bow Force / Overpressure** (a bounded normal-force curve `1 + 0.6 p + 0.2 p^2`, plus
  rosin/noise bite and a small `1 + 0.6 p` bow-speed lift so overpressure grows louder without
  falling into low-frequency stick-slip chatter), and CC74 moves **Bridge Distance** between
  sul tasto and sul ponticello. Mod wheel adds vibrato depth and a small rate lift;
  **Vibrato Delay** holds back the delayed onset on sustained notes, and a slow seeded drift
  modulates depth and rate so the vibrato is not a robotically constant sine.
- **Bow contact and character:** the Sounding Point control sets bow distance from the bridge
  (sul ponticello near, sul tasto far); **Hair Tilt** shifts between edge/soft and full/edgy hair
  contact (force, rosin grip and noise around the neutral 50% setting), **Bow Engagement** moves
  between lifted/airy and planted contact, and **Stroke Variation** adds seeded per-stroke force,
  rosin, attack-time and intonation variation beside **Humanize**. **Articulation** selects Auto,
  Detache (separate strokes with quicker entry), Martele (accented bite with stronger rosin burst),
  Spiccato (short bounced stroke that lifts and lets the string ring), Tremolo (periodic bow
  speed/force pulses) or Retake (each new stroke resets to down-bow cleanly). Overlapping notes
  stay slurs in Auto/Expression and in LegatoMono; explicit articulations articulate them
  separately. Severe settings remain bounded by the friction and loop-gain clamps.
- **Left hand, harmonics and vibrato coupling:** driven by finger pressure, **Pressure Vibrato**
  lets deepening finger contact widen vibrato especially quickly and lift rate more slowly;
  releasing pressure settles width before rate, with attack/release constants in `character`.
  Pitch glides/portamento remain continuous across the two-pad layout. **Harmonic** selects Off,
  natural octave/twelfth/15th (open-string node) or artificial octave/twelfth/15th (above the
  stopped key). The harmonic node uses a lighter pad impedance and lower bow force so the
  fundamental stays clean, and its pitch/length transitions use the existing smoothed delay and
  contact paths rather than resetting the string. Per-note pitch/pressure/timbre expression and
  channel pitch bend stay additive.
- **Shared resonance and chord roll:** **String Resonance** exposes the open/unplayed-string
  sympathetic mix (multiplying the quality mode's sympathetic scale); **Body / Air** blends a
  high-passed bridge-force presence path against the modal body without changing the profile's
  modal bank. **Chord Roll** delays close note-ons in a chord into evenly spaced attacks (fixed
  pending-note storage, cancelled cleanly by note-off/all-notes-off/choke). Quality modes still
  control modal count, solver oversampling and sympathetic scale.
- **Finish stage:** **Room / Finish** is an optional post-body stage: a near/far microphone blend
  (far low-pass and attenuation), a compact early/late-reflection room with damped feedback, and
  a dark/bright tone tilt around the neutral 50% Finish setting, with smoothed bypass/fade. While
  the toggle is off and its fade reaches zero the stage is skipped and cleared, costing no
  per-sample work; all its delay buffers are allocated in `prepare` and cleared without allocating.
- **Performance profiles:** selectable Manual, Classical Cantabile, Dry / Intimate and Expressive
  Live profiles tune control/model smoothing time constants, pressure-vibrato coupling, the
  bow-noise floor and sympathetic resonance balance in `performance.rs`; they change the sound
  without overwriting stored parameter values. New devices receive Classical Cantabile with the
  room/finish stage, gentle pressure vibrato, chorus-style stroke variation and a 20 ms chord roll.
- **Body:** 26 fitted modes from 270 Hz to 8 kHz by default, from `InstrumentProfile::body`
  (the CNSM violin dataset, Levaggi violin, phase-2 measurement 1, CC BY 4.0, positive mobility
  imposed by a modal fit), realized as an exact zero-order-hold modal resonator bank in a
  preallocated fixed array. Each mode has frequency, Q and mobility residue; horizontal and
  vertical bridge motion are coupled through shared modes (`vertical coupling = 0.7`). The
  body's bridge velocity is the reflected wave seen by every string and, with a light direct
  bridge-force mix, the audio output. Body Resonance scales the modal coupling (0.4 to 1.6
  times; the 25% default keeps body feedback stable without wolf-like high-note transients).
  Mute adds high-frequency string damping, lowers body coupling and blends in a 2.5 kHz one-pole
  low-pass on the output. **Body Knock / Prep** provides a `body_knock` control that injects a
  modal velocity impulse when moved and on new note attacks (an audible body tap) and a
  `string_prep` control that adds prepared-string damping and buzz. Modes sleep below an
  amplitude floor and wake with hysteresis on note attacks, knocks or significant bridge drive;
  the bridge velocity sum is updated along with the modal states rather than recomputed in a
  second pass. **Quality modes** select the modal count and solver oversampling from the profile:
  Low = 10 modes at 96 kHz (sympathetic scale 0.25), Balanced = all 26 modes at 192 kHz (the
  default, full coupling) and High = all 26 modes at 384 kHz (full coupling). Changing quality
  reuses the preallocated delay lines and preserves the note slot, contact, length and thermal
  friction state when the solver rate changes. **Engine** selects the experimental Spectral engine (the default for now;
  `crates/strings-fft`, wrapping the vendored FFT bowed-string library in
  `third_party/viola-ex-machina-synth`, LGPL-2.1-or-later) or the Waveguide core; switching
  engines resets sounding state and maps the shared performance controls onto the spectral
  engine for A/B evaluation.
- **Rates, control and inner loops:** the string/bridge/body/friction solver runs at the active
  quality mode's fixed internal rate (96/192/384 kHz for Low/Balanced/High), independent of the
  host rate. Host audio is converted by a preallocated causal Lagrange resampler: when the host
  is slower than the internal rate, an eighth-order Butterworth low-pass at 0.42 of the host rate
  prevents aliasing before decimation. Player and contact controls (bow force, speed, bridge
  distance, finger pressure, vibrato, damping, release, body, mute, expression, pressure,
  rosin/noise, knock/prep, pan/volume) are smoothed by one-pole filters at a fixed **3 kHz**
  control tick (32/64/128 internal samples at the three rates); the solver reads a held
  `Controls` snapshot between ticks. Per-string pitch, tuned frequency, loss-filter lowpass and
  highpass poles, normalization gain, phase delay, loop gains, pad reciprocals, open delay
  proportions and sympathetic selection are recomputed at that 3 kHz tick (or immediately on a
  note/expression change) and cached, so the
  audio-rate loop has no `powf`, `sin`, `exp` or `atan2`: pitch and pluck shaping use fast
  `exp2`/raised-sine approximations, pad scattering uses a precomputed reciprocal, and open
  delay allocation uses cached reciprocal sums. All scratch arrays are stack-preallocated and
  no heap allocation, lock or I/O runs in `process`. MIDI note-on/off and string selection act
  at block boundaries.
- **Tuning:** the bowed stick-slip contact adds a reactive phase that pulls stopped pitches away
  from the linear loop frequency; a compact 46-value profile compensation table (G3 to E7,
  linearly interpolated across pitch bend and vibrato) counteracts it for the normalized loss
  filter and pitch-scaled bow. Pizzicato and passive ringing use the unadjusted delay. At the
  default bow the played pitch stays within about 3 cents across the range at 44.1/48/96/192 kHz
  in Balanced quality; Low and High also stay within about 4 cents at 48 kHz in the tested
  range, with a few more cents at extreme dynamics or settings.
- **Sound out:** body velocity, a small direct bridge-force term and a DC blocker, then Volume
  (dB) and Pan, with a finite safety clamp. `process` is allocation-free, lock-free and
  block-size independent; all buffers, modal arrays and resampler history are allocated during
  construction/prepare. Non-finite/hostile control values are replaced and bounds-clamped;
  software state floors also clear denormals, and `process` applies the shared
  `suhina_ipc::denormals::Flush` to the calling audio thread (x86_64 MXCSR FTZ/DAZ where
  available, aarch64 FPCR FZ) so hardware flush-to-zero and denormals-are-zero are active for
  every block. Output volume/pan gains are derived at control ticks, not with `powf` per sample.
  Once every note release has finished (and any knock has decayed), the wave state is cleared
  and the solver is skipped until the next note; sleeping body modes and idle strings are
  additionally skipped during active processing. Delay-line taps share one Hermite weight
  computation across channels/sides with the same delay.
- **Panic/reset:** `Device::reset`, CC 120 All Sound Off, a transport `playing: true -> false`
  transition and profile/device reset clear all strings, body and friction/thermal state
  immediately instead of waiting for release envelopes, and retire every active identified note
  so `drain_finished` reports it. Ordinary note-off still keeps the Release envelope. CC 123 and
  `AllNotesOff` release held notes; identified note choke silences its string and body layers.

## Playback and controls

| Parameter | Range | Default | Meaning |
|---|---|---|---|
| Bow Force | 0.05 to 4.0 N | 0.75 | normal force of the bow on the string |
| Bow Speed | 0.02 to 1.2 m/s | 0.35 | bow travel speed |
| Sounding Point | 8 to 70 mm | 27 | bow contact distance from the bridge: near = sul ponticello, far = sul tasto |
| Rosin Friction | 0 to 100% | 50% | friction gain 0.5 to 1.5 |
| Hair Tilt | 0 to 100% | 50% | edge vs. full-hair contact character (force, rosin and noise) |
| Bow Engagement | 0 to 100% | 50% | lifted/airy vs. planted contact force |
| Bow Noise | 0 to 100% | 12% | seeded bow-hair unevenness during sliding |
| Finger Pressure | 0 to 100% | 80% | pad impedance; harmonic/light, buzz, or stopped |
| Pressure Vibrato | 0 to 100% | 0% | finger-pressure coupling to vibrato width (fast) and rate (slow) |
| Harmonic | choice | Off | Off, Natural Octave/Twelfth/15th, Artificial Octave/Twelfth/15th |
| Vibrato Depth | 0 to 80 cents | 0 | finger vibrato depth (mod wheel adds up to 50 cents) |
| Vibrato Rate | 3 to 9 Hz | 5.5 Hz | finger vibrato rate (mod wheel lifts slightly; organic drift) |
| Vibrato Delay | 0 to 2 s | 0.20 s | delayed vibrato onset on sustained notes |
| Attack Sharpness | 0 to 100% | 55% | soft entry through fast accented martelé; velocity shapes ramp and rosin burst |
| String Damping | 0 to 100% | 40% | sets decay time and high-frequency loss |
| Bow Lift / Decay (`release`) | 0.02 to 1.5 s | 0.12 s | bow-force/speed lift ramp and decay time after note-off |
| Body Resonance | 0 to 100% | 25% | body modal coupling 0.4 to 1.6 times |
| Body / Air | 0 to 100% | 0% | adds high-passed bridge presence against the modal body |
| String Resonance | 0 to 100% | 100% | shared open/unplayed-string sympathetic mix |
| Body Knock | 0 to 100% | 0% | body-modal knock/attack transient level |
| String Prep | 0 to 100% | 0% | prepared-string damping and buzz |
| Mute | toggle | off | practice mute: darkens and damps the string and body |
| Pizzicato | toggle | off | notes started while on are plucked at the bow point |
| Quality | choice | Balanced | Low = 10 modes at 96 kHz; Balanced = 26 modes at 192 kHz; High = 26 modes at 384 kHz |
| Engine | choice | Spectral | Spectral = the experimental vendored FFT bowed-string engine (default for now); Waveguide = the physical `strings-core` engine (`crates/strings-fft`, LGPL-2.1-or-later, for A/B evaluation) |
| Play Mode | choice | Expression | Expression (performance layer + polyphonic double stops), LegatoMono, RawPhysics |
| Expression CC | choice | CC11 | continuous bow-energy source: CC11, CC1 Mod Wheel or Aftertouch |
| Expression Min | 30 to 100% | 40% | lowest physical bow-energy fraction used at 0% expression |
| Expression Max | 30 to 100% | 100% | highest physical bow-energy fraction used at 100% expression |
| Transition / Glide | 0 to 0.5 s | 0.08 s | glide time for legato transitions, scaled by interval and overlap velocity |
| Bow Reversal Window | 0 to 0.08 s | 0.02 s | micro bow-reversal down/up ramp before a separated new stroke |
| Shift Feathering | 0 to 100% | 35% | brief pad-pressure reduction during wide glides, with a safe floor |
| String-Crossing Dip | 0 to 100% | 35% | brief bow-force reduction and bridge-distance nudge on string crossings |
| Legato Threshold | 0 to 250 ms | 30 ms | note gap below which the next note becomes legato instead of a new stroke |
| Humanize | 0 to 100% | 20% | scales seeded stroke asymmetry, timing/rosin jitter and intonation drift |
| Stroke Variation | 0 to 100% | 0% | extra seeded per-stroke force, rosin and attack variation |
| Articulation | choice | Auto | Auto, Detache, Martele, Spiccato, Tremolo or Retake |
| Chord Roll | 0 to 120 ms/note | 0 ms | staggered rolled-chord attack spacing |
| Performance Profile | choice | Manual | Manual, Classical Cantabile, Dry / Intimate, Expressive Live |
| Auto Bow Direction | toggle | on | alternate down/up on new strokes; phrase gaps reset to down-bow |
| Mic Blend | 0 to 100% | 35% | post-body near/far microphone blend (active with Finish) |
| Room | 0 to 100% | 25% | early/late reflection room tail level |
| Finish | 0 to 100% | 50% | dark-to-bright output tone tilt |
| Room / Finish | toggle | off | enables the optional post-body finish stage; bypassed when off |
| Pan | -1 to 1 | 0 | stereo balance |
| Volume | -36 to +12 dB | 0 | output gain |

New devices added to a project also receive the `NEW_DEVICE` smart starting values in
`devices/violin/src/params.rs`: Classical Cantabile, Expression/CC11, gentle vibrato (10 cents,
5.4 Hz, 0.28 s delay) with pressure coupling, slightly firmer bow/finger settings, a 0.20 s Bow
Lift / Decay, a 0.10 s transition glide, 25% humanize + 25% stroke variation, 45% Expression Min,
25 ms bow reversal, 40% crossing dip, 35 ms legato threshold, a 20 ms chord roll and the
room/finish stage on at 35% mic blend, 25% room and 55% finish. Projects that already contain a
Violin keep their stored values.

### Notes and expressive controls

- The profile's playable key range defaults to G3 (key 55) through E7 (key 100); notes outside
  are ignored. A note is assigned to the highest string whose open pitch is at or below its key,
  choosing a free lower string if that string is busy, and replacing the note on the chosen
  string if none is free. At most two strings sound notes at once.
- In Expression/LegatoMono, MIDI velocity scales the attack ramp (soft entry vs. accented
  martelé) and the brief rosin burst; continuous **Expression CC** (default CC11, selectable to
  CC1 or Aftertouch) drives the smoothed bow energy for the sustain. In RawPhysics velocity
  scales normal bow force statically as `0.45 + 0.65 * velocity`; Pizzicato uses velocity for the
  pluck amplitude. Mod wheel (CC 1) adds up to 50 cents of vibrato depth and a small rate lift;
  vibrato has a configurable delayed onset and seeded organic drift. Pressure Vibrato couples
  finger pressure to vibrato width (fast) and rate (slower), settling on release. CC 74 and
  per-note timbre move the bow contact point around Sounding Point between half and twice its
  distance. Channel pressure adds overpressure force and rosin/noise bite. Pitch bend bends
  sounding notes by ±2 semitones.
- Identified note instances (MPE/native expression) are supported: per-note pitch in semitones
  (added to the channel bend), pressure adds bow force, and timbre moves that string's bow
  contact point around Sounding Point. A choke silences the string immediately.
- Overlapping notes are legato when they reuse a string (Expression) or in LegatoMono: bow
  energy is preserved, pitch glides, and no hard re-attack occurs. Separated notes start new bow
  strokes with alternating down/up direction. Note-off ramps bow force/speed down over the
  Bow Lift / Decay time so the string decays naturally into sympathetic open strings.
- In Pizzicato, a note-on starts the pad stop and applies a 3.2 ms raised-sine pluck force at the
  bow point, scaled by velocity and the string impedance; the string rings freely until released.
- A held note's finger moves to the new pitch on the same string (legato/slur), keeping the bow
  and string motion; the 8 mm pads keep the pitch continuous through vibrato and pitch bend.
  LegatoMono crossing to another string uses a short bow-crossing crossfade rather than
  instantaneous retuning.
- Articulation overrides slurs and threshold legato for explicit strokes: Detache re-articulates
  with a quicker entry, Martele adds an accented bite, Spiccato lifts the bow automatically after
  its short stroke, Tremolo pulses bow speed and force while held, and Retake resets each new
  stroke to down-bow. Harmonic replaces the stopped/open pitch target with the selected natural
  or artificial node ratio, using lower node pressure and bow force so the fundamental stays
  clean; changing it while held glides through the smoothed string lengths and pad contact.
- Chord Roll queues simultaneous/close note-ons with fixed pending-note storage (bounded to eight)
  and starts each as a fresh attack at the selected spacing; note-off, all-notes-off and choke
  cancel pending notes cleanly. The optional Room / Finish stage fades in after the body/DC stage
  with stereo near/far mic blend, damped early/late reflections and tone tilt, and is bypassed
  and cleared when off.

## Panel

The compact panel is a 920 × 168 performance page: Bow (Force, Speed, Point, Rosin, Tilt, Engage,
Attack), Fingers (Press, Depth, Rate, Delay, P.Vib), Strings & Body (Damp, Bow Lift, Body, Reso),
Output (Volume, Pan), a live Expression readout, and a switch/menu row for Mute, Pizzicato,
Quality, Play Mode, Engine, Articulation, Profile, Auto Bow and Finish. Advanced shaping (Bow Noise,
Knock, Prep, Expression CC, glide/humanize/stroke variation, Expression Min/Max, reversal,
feathering, crossing dip, legato threshold, harmonic nodes, Body/Air, Chord Roll and room/mic/
finish tone) is in the expanded 1080 × 330 editor, which lays out every parameter with larger
dials and labelled readouts. Both draw every control by id; all parameters are marked drawn in
each canvas's `hidden_parameters` so no generated list repeats them. With **Spectral** selected
(engine value 1), controls the FFT engine cannot use (bow force/speed, rosin, finger pressure,
string/body tuning, quality, play mode and the physical performance layer) are dimmed, ignore
input and show the hover text `Spectral engine does not support this`; selecting **Waveguide**
re-enables them. The panel is built in Rust by `devices/violin/src/panel.rs`
(`suhina_device_violin::layout`).

## Limits

- One instrument and one bow at a time; double stops are capped at two bowed strings.
- Body and string modal constants are compact profile tables, not a per-instrument measurement;
  the body fit keeps magnitude and the resonance structure of one measured violin, not its phase.
- Torsion is a single damped loop per string; finite bow width (multiple hair contacts) and bow
  stick flexibility are not modelled. No hand/arm kinematics or collision checks exist.
- The bowed pitch compensation table is fitted at the default profile, body, bow force, bow
  speed and 27 mm bridge distance; extreme settings or a light finger stop can leave several
  cents of residual detuning.
- No convolution reverb or audio-rate bow-hair friction noise beyond the seeded friction perturbation.
- The profile bank is fixed at 8 strings and 32 body modes; the default Violin uses four strings
  while profiles support up to eight. The visible Violin range, modal selection, solver-rate
  oversampling and sympathetic scale are profile data and Low/Balanced/High quality choices, not
  runtime-grown arrays. Changing quality while notes ring clears wave tails on a rate change;
  switching only modal count keeps matching state.
- The performance layer is a state machine over preallocated per-string note slots, not a
  sample library or script host; it has no hand/arm model. Legato portamento applies to string
  pitch, crossing strings crossfades the two physical strings, and Humanize values are
  deterministic from a seeded stream so tests and renders repeat. Articulations, harmonic nodes
  and chord rolling are compact parameter states, not a hand/finger kinematics engine; the
  finish stage is a small early-reflection/tone model, not a convolution room, and its buffers
  are prepared once per sample rate.

## Sources

- J. Woodhouse and P. Galluzzo, "Enhanced Tribological Modelling of Violin Rosin", *Tribology
  Letters* **73**, 128 (2025), CC BY 4.0: the friction curves, temperature yield behaviour and
  heat balance behind the bow.
- J. H. Smith and J. Woodhouse, "The tribology of rosin", *Journal of the Mechanics and Physics
  of Solids* **48**, 1633-1681 (2000): the thermal friction model's origin.
- H. Mansour, J. Woodhouse and G. P. Scavone, "Enhanced Wave-Based Modelling of Musical Strings.
  Part 2: Bowed Strings", *Acta Acustica united with Acustica* **102**, 1094-1107 (2016):
  transverse and torsional travelling waves and the bow's characteristic impedance.
- H. Beigi and G. Conneely, "Learned Bow Control on a Measured Bowed-String Model: Two Minimum
  Bow Forces and the Imitation of a Steady-State Tabulation", Columbia University technical
  report (2026): measured string impedances, tensions and the implicit friction solve.
- C. Desvages and S. Bilbao, "Two-polarisation finite difference model of bowed strings with
  nonlinear contact and friction forces", DAFx-15 (2015), and E. Maestre, C. Spa and J. O. Smith
  III, "A bowed string physical model including finite-width thermal friction and hair
  dynamics", ICMC-SMC 2014: two polarizations, bow contact and body admittance.
- R. Pauget Ballesteros, P. Lalitte, V. Lostanlen and C. Fritz, "CNSM Dataset" (2026), CC BY
  4.0, DOI 10.5281/zenodo.18696785: the Levaggi violin, phase 2, measurement 1 bridge mobility
  from which the 26 body modes were fitted (magnitude only).
- "A Playable Violin Simulation", virtu.is (December 2026): the scope and presentation of a
  physical-model violin with strings, body, bow and fingers.
