---
description: Canonical bounded modal profiles, native Instrument rendering and atomic project adoption
read_when: modal profile, fitted modes, Instrument model state, modal adoption, F11
type: spec
status: current
last_verified: 2026-12-28
covers:
  - crates/dsp/src/modal.rs
  - crates/dsp/src/modal/profile.rs
  - crates/dsp/src/modal/profile_tests.rs
  - crates/dsp/src/modal/model.rs
  - crates/dsp/src/modal/model_tests.rs
  - devices/instrument/src/lib.rs
  - devices/instrument/src/profile_tests.rs
  - devices/instrument/src/panel.rs
  - devices/instrument/src/editor.rs
  - crates/device-api/src/lib.rs
  - crates/model/src/instrument_profile.rs
  - crates/engine/src/slot_factory.rs
  - crates/engine/src/chain.rs
  - crates/engine/src/chain_tests.rs
  - crates/session/src/instrument_profile.rs
  - crates/session/src/commands/instrument_profile.rs
  - crates/session/tests/instrument_profile.rs
  - crates/device-registry/tests/reset.rs
---

# Modal profiles

This is the native runtime/state prerequisite for fitting in #1624 and the F11 family in
#1609, delivered by #1644. It renders supplied modal data; it does not estimate it, identify a
physical object or certify acoustic realism. The original heuristic model remains revision 1.
Accepted profiles use renderer revision 2. Fitted recordings and sets of them, with phases,
two-part decays, beating partners, attack residuals and parameter-space fusion across
recordings, use revision 4 ([Fitted model sets](#fitted-model-sets-revision-4)). Room
separation, morphing controls and calibrated families remain separate work.

## Shared data contract

`suhina_dsp::modal::profile` owns immutable `ModalProfile` and `ProfileMode`. Analysis, native
rendering and packages use this one codec. It depends on no project, GUI, file or audio runtime.
`ModalProfile::new(reference_key, reference_hz, modes)` validates before constructing fixed
storage. Getters expose the reference key/Hz and the active mode slice. Each mode has a frequency
`ratio`, nonnegative `magnitude` and `decay_seconds` (time to decay by 60 dB).

Bounds are part of schema 1: reference key 0..127, reference Hz 8..20000, one to sixteen modes,
strictly increasing ratios in 1/256..256, magnitudes 0..1 with at least one positive magnitude,
and T60 0.001..60 seconds. Every number is finite. Frequencies beyond the renderer's existing
anti-alias margin are silent at that sample rate; they are not folded into the audible band.

The reference key is a mapping anchor, not a claim about a detected fundamental. At that key,
mode frequency is exactly `reference_hz * ratio`. A fitter can choose the nominal frequency of
the user's root key and encode measured resonances as ratios; inharmonic material need not
have a unique fundamental. Other keys transpose this frequency by equal-tempered semitones.
Pitch wheel offsets remain relative to these measured strike frequencies.

`encode()` returns a fixed 408-byte array; `decode(&[u8])` accepts exactly 408 bytes. Header:
eight-byte magic `SHMODAL` followed by NUL, little-endian u16 schema (1), u16 renderer (2),
u8 reference key, u8 active count, two zero reserved bytes, and little-endian f64 reference Hz.
Sixteen 24-byte records follow, each ratio/magnitude/T60 as little-endian f64. Unused records
are all zero. Unknown revisions, noncanonical reserved/padding bytes and invalid values fail
before a profile is returned. Prepared profiles and their codec never allocate.

## Rendering and controls

Revision 1 preserves its existing formula and render reference. Revision 2 requires a valid
profile: absence or malformed data never silently selects revision 1. Existing sample playback
remains independent, so a Hybrid with an unavailable modal profile can still play its sample.
The existing 16-voice/16-mode ceiling, source fades, pedal behavior and shared ModalBank remain.
Loading a profile happens off the audio thread and clears previous signal state. Graph swaps
retire old device ownership outside the callback through the existing engine mechanism.

At default model controls, revision 2 reproduces its supplied ratios, magnitudes and T60.
Decay multiplies T60 by `body_decay / 2`. Brightness applies the spectral tilt
`ratio.powf(1.5 * (brightness - 0.5))`. Structure applies the ratio between the existing
dispersion factor at the current value and at the neutral value 0.002. Strike multiplies
magnitudes by a bounded modal-index excitation weight relative to its neutral value 0.25:
`(0.25 + 0.75*abs(sin(pi*n*strike))) / (0.25 + 0.75*abs(sin(pi*n*0.25)))` for n=1..16.
This is a creative excitation-color control, not a measured impact position. Magnitudes are
normalized before ModalBank excitation; T60 and frequencies retain the bank's safety limits.
Velocity excites a new strike and never rewrites a previous strike. No new automation IDs appear.

## Project state and commands

Profile bytes live in the device's `suhina` extension `instrument_modal_profile`. The existing
sample-reference envelope in `Device.state` is unchanged; loading, relinking or collecting a
sample cannot overwrite the profile. The model layer stores bounded opaque bytes without a
dependency on DSP. Native construction receives them through an off-thread capability, and
graph identity includes their exact content as well as the current sample identity.

`instrument.adoptModalProfile` is one ordinary project EDIT command. It takes track and full
device path, a bounded profile object (`referenceKey`, `referenceHz`, `modes` containing
`ratio`, `magnitude`, `decaySeconds`) and optional `source` (`Modal`, default, or `Hybrid`).
It validates the complete profile and Instrument target before editing. Adoption writes the
profile, model revision 2, Source, the full 16-mode quality budget and the four neutral model controls above, with the same
manual automation override contract as `device.setParam`. Lane points remain intact. One undo
restores the old profile, revision, controls, source and lane enabled/override state together.
A parameter a device group's macro maps follows its macro, so adoption, and accepting or adding a
fit, is refused while one it would write is mapped
([device groups](device-groups.md) › Macros).

The compact and expanded SDK captions follow the stored revision. Revision 2 labels Strike as
creative color rather than physical position. A revision label identifies the requested model;
it does not certify valid/correct calibration data. Unsupported or missing modal data is silent.

The session's typed `apply_profile` helper performs those same mutations inside an existing
EDIT command; future fit acceptance uses it after validating its job and device identity,
without nested command execution or another undo step. It reads no file and grants no new
filesystem authority. Saved projects reopen their accepted model without fitting, a source
recording or disposable cache. Portable preset/asset packages remain their own coordinated
delivery; the existing parameter-only preset path does not establish portability.

## Fitted model sets (revision 4)

Schema 1 profiles describe one decaying sine per mode. A fitted recording needs more to sound
like its source, and several recordings of an instrument need to become one playable
instrument. `suhina_dsp::modal::model` owns `ModelSet`, a bounded set of fitted recordings that
the native Instrument renders as **revision 4**. Revision 2 profiles keep their contract.

**One recording** (`ModelRecording`) has a key (the mapping anchor; its equal-tempered frequency
is the reference), a velocity in (0, 1] it stands for, a `source` 0..15 (which instrument it was
recorded from, for morphing: ten pianos are ten sources), an absolute `level` (the recording's
amplitude in source full-scale units that the normalized magnitudes multiply, 0 < level <= 16),
one to 64 modes and an optional attack. A mode has:

- `ratio` (1/256..256, strictly increasing), `magnitude` (0..1; the magnitudes of a recording sum
  to at most 1), `decay_seconds` (T60 of the slow part, 0.001..60) and `phase` (radians at the
  strike, -pi..pi);
- an optional fast part: `fast_decay_seconds` (0 for none, else 0.001..decay_seconds) and
  `fast_share` (0..1 of the magnitude), so a mode can fall quickly first and ring on;
- an optional beating partner: `beat_ratio` (1 for none, else within 0.97..1.03 of the ratio, not
  1) and `beat_share` (0..0.5 of the slow part), a second sine close in frequency with the slow
  T60, for strings detuned against each other.

The **attack** is mono PCM at `attack_rate` (1000..48000 Hz, or no attack with length 0), at most
0.25 s, in the same normalized units as the magnitudes. It is what the modes do not explain at
the start of the recording (strike noise, hammer and body knock), faded out over its second half.

**Set and codec.** A set holds one to 32 recordings, sorted by key, then velocity, then source,
with no two at the same key, velocity and source. `encode()` writes magic `SHMSET2` and NUL,
little-endian u16 schema 2, u16 revision 4, u8 count and three zero bytes; then per recording:
u8 key, u8 source, two zero bytes, f32 velocity, f64 level, u8 mode count, three zero bytes, u32 attack rate, u32 attack
length, the modes as eight little-endian f64 each (ratio, magnitude, decay, fast decay, fast
share 0..2, beat ratio, beat share, phase; a fast share above 1 makes the slow part
`magnitude * (1 - fast share)` negative: an aftersound in opposite phase to the prompt sound,
which a coupled piano string pair gives) and the attack as little-endian f32. `decode` accepts only
canonical bytes within these bounds (at most 32 recordings, 64 modes and 12000 attack samples
each, every number finite) and fails before returning anything otherwise. **Schema 4** adds a
stereo part: the schema-3 held-layer flags (all present, possibly all zero) and then, per
recording, four bytes `[1, reference channel, 0, 0]` followed by each mode's other-channel gain
(0..8) and phase offset (-pi..pi) as little-endian f32, a u32 length (0, or the attack's length)
and the attack's other channel as f32; or `[0, 0, 0, 0]` for a recording without one. A set
without a stereo part encodes as schema 3 or 2 as before. The model layer's opaque state limit
is 4 MiB, which holds 32 stereo recordings with two 48 kHz attack channels each (about 3.2 MB):
an attack is kept at its source's rate, up to 48 kHz.
Decoding precomputes, off the audio thread, which mode of every other recording each mode
matches (the nearest ratio within 3 %, `|ln(r2 / r1)| <= 0.03`, each mode used at most once) and
each recording's **decay law**: the least-squares slope of `ln T60` against `ln frequency` over
its non-sustained modes, weighted by magnitude and limited to -2..0 (0 with fewer than two such
modes). Higher partials and higher notes of real instruments ring shorter; the law says how much
for this recording.

**A played note** (`ModelSet::voice`, allocation-free, at note-on) fuses the recordings in
parameter space, never by mixing their audio:

1. Each recording gets weight `1 / (d^2 + 1e-6)` with distance
   `d = |key - recording key| / 12 + 2 * max(0, |velocity - recording velocity| - v)`, where `v`
   is the smallest `|velocity - recording velocity|` in the set, times its source's morph
   factor; all recordings take part and the weights are normalized. Velocity counts from the
   nearest velocity recorded: recordings that share one velocity (a chord split into notes,
   single strikes of several keys) are told apart by key alone at every played velocity, so a
   recorded key plays its own recording (before, a velocity away from the recorded one added the
   same distance to every recording and blended the neighbouring notes in, shifting partials a
   chord's notes share so that they cancelled when played together). Recordings of one note
   at one velocity from several sources (ten pianos playing one note) therefore average with
   equal weight at the neutral morph; between recorded keys, the nearer recordings dominate.
   **Source morph** `m` (0..1, neutral 0.5) tilts the weights across the sources present, in
   source-number order: source rank `k` of `S` gets `x = k / (S - 1)` and factor
   `(1 - x) * (1 - m) + x * m` (all equal at 0.5; with two sources, `m = 0.3` is 70 % the first
   and 30 % the second). With one source the factor is 1.
2. The heaviest recording is the anchor. For each of its modes, the matched modes of the other
   participating recordings are combined with their weights: ratio, both T60s and the beat ratio
   as weighted geometric means, shares as weighted arithmetic means over the matching
   recordings, and magnitude as a weighted mean in which a recording without a match counts
   zero, so a resonance only one source has fades in proportion. Before combining, each
   recording's T60s follow its decay law to the played key: times `2^((key - recording key) / 12)`
   raised to the law's slope (sustained 60 s modes stay). Level is a weighted geometric mean.
   Phases are the anchor's.
3. Frequencies are the played key's equal-tempered frequency times the fused ratio. Each mode
   becomes up to three sines with its phase: the slow part
   `magnitude * (1 - fast_share) * (1 - beat_share)` at T60 `decay_seconds`, the fast part
   `magnitude * fast_share` at `fast_decay_seconds`, and the partner
   `magnitude * (1 - fast_share) * beat_share` at `ratio * beat_ratio` with the slow T60. At most
   128 sines sound per voice (64 with Modes per voice 8); the weakest by `amplitude * sqrt(T60)`
   are left out.
4. The anchor's attack plays from the strike, read at
   `attack_rate / sample_rate * 2^((key - recording key) / 12)` with linear interpolation and the
   same pitch wheel offset as the modes.

The voice level is `velocity * level`, so at the recording's own key a Modal note is as loud as
the Sample note; magnitudes are normalized by their sum when it exceeds 1. The model controls
transform each fused mode exactly as revision 2 transforms a profile mode (Decay scales both
T60s, Brightness tilts by ratio, Structure disperses ratios, Strike color weights by mode
index); the attack is not changed by them.

**Hammer and felt.** A harder strike on a felt hammer or mallet is brighter and knocks more, not
only louder. Recordings at several velocities supply that directly: the nearest layer's attack
plays and the modes interpolate. **Velocity to brightness** `v` (0..1, default 0.35) adds the rest
relative to the anchor recording's velocity `v0`: the tilt exponent gains `1.5 * v * (velocity - v0)`
and the attack is multiplied by `(velocity / v0)^v`, so a softer note than the recording is darker
with less knock. At `v = 0` velocity changes only the level.

**Envelope.** A revision-4 voice ramps its gate in over 0.25 ms instead of 2 ms, since the attack
reproduces the recorded onset. The amplitude envelope controls, shared with the Sample layer, then
shape it: Attack (linear rise, 0..10 s), Decay (linear fall to Sustain, 0..10 s) and Sustain
(0..1) multiply the voice on top of the fitted decays; at Attack 0 and Sustain 1 the recording
plays as fitted. **Release** is a damper, not a fade: on note-off (or pedal-up for a released key)
every sine's T60 is capped at Release, keeping its phase and frequency, as felt dampers stop
strings; the attack runs to its end. Pedal, voice stealing, pitch wheel and source fades behave as
for revision 2. A missing, malformed or unsupported set is silent.

**Tail playback.** A recording's tail plays with each note of its anchor as decaying
band-passed noise: per band and channel, white noise of unit variance from its own seeded
generator (for a stereo recording the two channels are independent, so the tail is as wide as
the recording's residue; a mono recording's tail is the fitted channel's noise in both) through three identical unity-peak band-pass sections, times the band's density and
`sqrt(fs / 2)`, falling with the band's T60 (carried to the played key by the
recording's decay law and scaled by Decay, as the modes are). The held layer's single
section falls 6 dB per octave, so a piano's strong low bands leaked into the treble, where a band
spans many more hertz: a fitted chord's 8 kHz octave played 28 dB above the recording's. Three
sections fall 18 dB per octave; each has `Q = 1.2637`, which makes the cascade's noise bandwidth
`f0 sqrt(pi) Gamma(5/2) / (2 Q Gamma(3))` exactly the band's 2/3 octave
`f0 (2^(1/3) - 2^(-1/3))`, so with unit-variance noise (one-sided density `2 / fs`) the gain
`density * sqrt(fs / 2)` gives each band the power measured in it. It comes in as the attack goes:
silent for the attack's first half, then the complement of its raised-cosine fade, and in full
from its end (at once without an attack). The damper caps its T60 like the modes', and the
envelope shapes it with them. **Schema 5** stores the tail after the schema-4 parts: per
recording `[1, 0, 0, 0]` and 33 f32 (the fitted channel's eleven densities, the other
channel's, the eleven T60s), or `[0, 0, 0, 0]`; densities are 0..1 and T60s 0 (band off) or
0.05..60.

**Glide.** A recording whose pitch moved into its note (a cello sliding up a tone, a guitar
bend, a whistle scooping down) carries its glide: 2..16 points of (seconds from the strike,
cents from the note), the first at 0 s, times increasing to at most 4 s, cents within two
octaves, the last at 0 cents. The glide is a way of playing, not part of the sound: a note
started on its own begins on its pitch. With **Legato glide** on (`glide`, a switch, default
off), a note started **legato**, while another key of the Instrument is held with a fitted note
sounding, glides from the newest such key's current pitch over **Glide time** (`glide_time`,
0.01..2 s, default 0.15 s): its anchor's glide, its times stretched to Glide time and every point
scaled so it starts at the held key's offset (each point's cents over the glide's first, clamped
to 0..1, times the offset, so a glide that overshoots holds at the held pitch); without a
recorded glide, or one that starts within a cent of its note, a straight line from the offset.
So any fitted sound can glide, a recorded one with its own shape. With the switch off, legato
notes start on their pitch too. From the
note-on, every 32 samples (counted from the note-on, so the result does not depend on the block
size), the glide's offset at that time, interpolated linearly, is added to the bend and Model
tune the fitted sines are tuned to (through the held layer when one plays, keeping phase); the
attack is read faster or slower by the same ratio, as the fitter cut it from the recording
resampled flat along the glide. Once the glide's last time has passed the note holds its pitch.
The person first heard every note of a guitar bend's model bend up into its pitch, which the
recording's player meant for one note only.
A sine the glide moves to 0.45 of the sample rate or above is silenced, as the pitch wheel
silences it. **Schema 6** stores the glide after the schema-5 parts: per recording
`[1, count, 0, 0]` and 32 f32 (sixteen times, then sixteen cents, unused points zero), or
`[0, 0, 0, 0]`; a count outside 2..16 is malformed. A set without glides encodes as before.

**Exact levels.** A fitted voice strikes its resonators with the sines' amplitudes as they are
(`ModalBank::strike_phased_exact`): the revision 1 and 2 banks scale a strike down when the
absolute amplitudes sum above 1, which an aftersound in opposite phase makes them do, and a
piano C4 played 2 dB quieter than its recording.

**Stereo playback.** A note takes each sine's stereo placement from the anchor recording's mode
it comes from (its phase comes from there too): the reference channel plays the sine, the other
channel plays it times the gain and shifted by the offset, `g * sin(phase + offset)`, which the
resonator gives without a second oscillator (`g cos(offset)` times its sine part plus
`g sin(offset)` times its cosine part). Pedal resonance, beating partners and fast parts share
their mode's placement. The anchor's attack plays its two channels the same way round. A
recording without a stereo part plays every sine in both channels, as before; the original model
and profiles stay mono.

**Piano pedals and dampers** (approximations of the mechanism, not fitted from recordings, which
rarely contain them):

- **Damper noise** (0..1, default 0.2): when a damper lands (note-off, or pedal-up for a released
  key), the voice adds a 40 ms burst of low-passed noise (one-pole low-pass at 600 Hz, linear
  fade) at `damper noise * 0.05` of the voice level at that moment. Deterministic per voice
  (a fixed linear-congruential sequence), allocation-free.
- **Pedal resonance** (0..1, default 0.3): a note struck while the sustain pedal is down also
  sets undamped strings ringing at its partials. Each mode gains a fourth sine at its frequency
  with `pedal resonance * 0.15` of its slow part, twice its slow T60 and a quarter-cycle phase
  offset; the sine budget still keeps the strongest 64. A coupling model between strings is not
  attempted.
- **Soft pedal** (controller 67 at or above half, or the Play page's **Soft pedal** switch, the
  `soft_pedal` parameter, for playing without a pedal or automating it): fewer strings and a
  softer felt region are struck, so a note is quieter (level times 0.7), darker (tilt exponent -0.45) and has no beating
  partner. It applies to notes struck while it is down.

**Model tune** (`model_tune`, -24..+24 semitones, continuous, default 0): moves the pitch of every
modal voice (the original model, a profile and a fitted set) by that many semitones, so a model
fitted at a wrong root, or a few cents off, can be tuned after it was accepted without fitting
again. It adds to the pitch wheel's bend: the sines, the held layer and the attack's read rate
follow `bend + model tune`, and a change retunes sounding notes as a bend does. Which recordings
of a set a key fuses still follows the played key, so tuning a mislabelled set moves its pitch
without moving its recordings across the keyboard. The Sample layer keeps its own tuning, Root.

The fitted attack is the recorded hammer; these settings shape what a single recording cannot
show. Sympathetic coupling between particular strings, the damper's recorded sound and
half-pedalling remain open in #1624.

**Held layers.** A recording may carry a held layer (vibrato, per-mode onsets and
vibrato-coupled levels, band noise, a measured release and a body envelope that stays in Hz).
A set with one encodes as schema 3: schema 2 followed by a flagged layer per recording; a set
without encodes byte for byte as schema 2. A measured release sets the damper's T60 cap (scaled
by Release against its default 0.25 s). The layer, its fusion and how a voice plays it are in
[held tones](instrument-sustained-models.md).

**Budget.** A revision-4 voice holds 128 resonators (each with its two other-channel weights),
an attack read position, its envelope, its held layer's state (per-sine levels, ramps and
couplings, eleven noise filters) and its tail's (eleven bands of three `f32` sections in two
channels) beside the 16 resonators of revisions 1 and 2 or a bar body: under 15 KiB per voice, about 240 KB
for the sixteen, within the runtime's 256 KiB target. The voices are one heap allocation made
when the Instrument is built (never on the audio thread): inline, a debug build copied the whole
Instrument through its constructors several times on the stack, and a plug-in scanner's 1 MB
stack overflowed. The set itself
(at most 4 MiB) is shared and prepared off the
audio thread. Note-on fuses at most 32 recordings of 64 modes without allocating.

**Commands.** `instrument.acceptFit` adopts a set with the fitted recording as its only member
(revision 4, Source Modal, full modes, neutral model controls, Attack 0, Sustain 1, Source morph
0.5, one undo step). `instrument.addFit` adds a ready fit's recording to the device's existing
revision-4 set as one undo step, with an optional `velocity` (default 0.8) and `source` (default
0), or `newSource` instead of `source`: one more than the highest source in the set, so another
instrument's recordings morph against the ones already there (a set that already uses source 15
refuses it). A recording at the same key, velocity and source as an existing one is an error, as
are a thirty-third recording or a device without a revision-4 set. The Sample page offers both
**Add to model** (source 0) and **Add as new source**. It selects Source Modal and leaves
the model controls alone. The proposal invalidation rules of fitting apply.

With `notes`, `instrument.acceptFit` adopts a chord's fit as its notes instead: a new set with
one recording per note at its key ([splitting a chord](instrument-modal-fitting.md#splitting-a-chord-into-notes)),
in the same single undo step and with the same control reset. A fit without two notes, or a
folder's fit, refuses it. The Sample page shows **Accept as notes** with the notes' names when
the fit found a chord.

## Evidence and limits

Deterministic tests cover canonical round trips and hostile bytes, reference tuning, neutral
and changed model controls, revision-1 render preservation, block partitions, allocation-free
rendering, missing/unknown models, graph identity, atomic automation/undo, and saved-project
render equality. Fixtures are self-authored. CI performs compilation and tests under the
maintainer's CI-only instruction. No new calibrated-family or musician acceptance is claimed.

## Sources

Public research that informs revision 4's choices; no implementation is copied from any of them.

- Gabriel Weinreich, *Coupled piano strings*, J. Acoust. Soc. Am. 62(6), 1474-1484 (1977): unison
  strings slightly out of tune produce a prompt sound followed by a longer aftersound, and beating.
  Revision 4 approximates this with a fast and a slow part per mode and a beating partner, fitted
  from the recording rather than from a coupling model.
- Anatoli Stulov, *Hysteretic model of the grand piano hammer felt*, J. Acoust. Soc. Am. 97(4),
  2577-2585 (1995), and Donald E. Hall, *Piano string excitation* (series), J. Acoust. Soc. Am.
  (1986-1987): felt stiffens under harder blows, so higher partials grow faster than the
  fundamental with hammer velocity. Velocity to brightness and the attack gain are a bounded
  stand-in when only one velocity was recorded; recordings at several velocities supply it.
- Balázs Bank, Stefano Zambon, Federico Fontana, *A modal-based real-time piano synthesizer*,
  IEEE Trans. Audio, Speech, Lang. Process. 18(4), 809-821 (2010): a piano rendered as banks of
  decaying modes, with dampers as added losses and sympathetic resonance of undamped strings
  under the pedal. Revision 4's damper caps T60 the same way; its pedal resonance is a simpler
  per-partial approximation without string coupling.
- Neville H. Fletcher and Thomas D. Rossing, *The Physics of Musical Instruments*, 2nd ed.
  (Springer, 1998): partials and higher notes of struck and plucked strings decay faster, the
  basis of each recording's decay law.
- Anders Askenfelt and Erik V. Jansson, *From touch to string vibrations*, J. Acoust. Soc. Am.
  88(1) (1990) and later parts: the hammer and action noise precede and accompany the string
  tone, which the fitted attack keeps from the recording.
