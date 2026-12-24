---
description: The built-in Subtractive instrument - oscillators, sub oscillator and shapes, filters and drive staging, envelopes, cycling envelope, two LFOs, modulation, voice modes, MPE, variation and loudness compensation, panel and presets
read_when: Subtractive, subtractive, subtractive synth, synthesizer, sub oscillator, oscillator shape, cycling envelope, modulation matrix, voice modes, unison, stereo mode, variation, synth filter, device panel, factory presets
type: spec
status: current
last_verified: 2026-12-19
covers:
  - devices/subtractive/**
  - crates/dsp/src/oscillator.rs
  - crates/dsp/src/envelope/adsr.rs
  - crates/dsp/src/synth_filter.rs
  - crates/dsp/src/lfo.rs
  - presets/subtractive/**
---

# Subtractive

Subtractive is Suhina's built-in subtractive synthesizer (`devices/subtractive`,
`suhina-device-subtractive`). It is an original clean-room design built from public descriptions
of compact subtractive instruments, general DSP practice and Suhina's own listening and tests. No
binary, audio recording, preset file or copied interface of another product was used. The result is
not a calibrated emulation of another instrument: its waveform Shape curves, filter equations,
saturation thresholds and modulation scalings are Suhina's own, chosen for musical usefulness,
stability and real-time safety.

## Sound and signal path

Each voice has two oscillators, a sub oscillator, a white-noise generator and a shared filter
chain. Osc 1, Osc 2, Sub, Noise each have an enable switch, a gain in decibels and a routing
switch. A source routed to the filter enters the filtered mix; a source routed around it enters
the bypass mix and skips the filter and its saturation. The filtered mix runs through the
pre-filter saturation, the switchable state-variable filter (low-pass, 24 dB low-pass, high-pass,
band-pass or notch), the non-resonant high-pass filter and the post-filter saturation; it is then
scaled to the nominal headroom and summed with the bypass mix. Envelope 1 applies the amplitude
contour to the summed oscillator section. Velocity, the per-voice pitch sources, pan, master Volume
and a soft output limit complete each voice.

The implementation is per-sample throughout. It has no fixed control block: events, modulation,
oscillator phase, filters and envelopes all advance once per frame, so the output does not depend
on how the host divides a stream into blocks. Voices are pre-allocated and all processing is
allocation-free.

## Oscillators

`crates/dsp/src/oscillator.rs` holds the band-limited oscillator core. Saw and pulse waveforms use
PolyBLEP around their discontinuities; the remaining waveforms are continuous. Every oscillator
advances its phase only by the instantaneous frequency, clamped below Nyquist. The phase resets on
a note when Retrigger is on; with Retrigger off a voice keeps its slot's free-running phase.

Osc 1 has seven waves and one Shape control (0 to 100%):

| Wave | Base | Shape 0 to 100% |
|---|---|---|
| Sine | sine | phase-modulated sine, `sin(theta + 2.5 * shape * sin(theta))`, from pure sine to an FM-like folded tone |
| Triangle | triangle | triangle folded at `1 + 3 * shape` depth, reflecting its peaks at full scale |
| Shark Tooth | triangle blending into band-limited saw | morph from triangle to saw |
| Saturated | half sine plus half triangle | asymmetric-looking saturation: `tanh((1 + 4 * shape) * base) / tanh(1 + 4 * shape)` |
| Saw | band-limited saw | sync-style sweep: inner saw at `1 + 4 * shape` times the note frequency, reset each outer cycle, with PolyBLEP at both discontinuities |
| Pulse | band-limited pulse | duty cycle `25% + 25% * shape` |
| Rectangle | band-limited pulse | duty cycle `50% - 40% * shape`, from square to a narrow pulse |

Osc 2 has five base waves - Sine, Triangle, Saturated, Saw and Rectangle - with the same
waveform definitions at fixed zero Shape, an Octave control and a Detune control in semitones from
-7 to +7. Both oscillators have an Octave control from -2 to +3 octaves. The default patch starts
with Osc 1 on Saw at Shape 0% and Osc 2 on Sine one octave down (-1).

The sub oscillator is a separate band-limited 50% rectangle below the played note, independent of
Osc 2, with On (default off), Octave (-2 to 0, default -1), Gain (-70.6 to +6 dB, default -12) and
To Filter (default on). It adds its own per-slot Variation offset and uses its own oscillator
state; it is not affected by Osc 1 Shape, Osc 2 Detune or pitch modulation destinations other than
the pitch sources both oscillators share.

Noise is white, deterministic per voice slot and reset, and has only enable, gain and filter
routing.

A single Retrigger switch resets both oscillators and the sub oscillator together at note-on.
Each source's gain runs
from -70.6 dB (silence) to +6 dB. The first saturation point works in normalized drive: a
full-scale source at the default -6.0 dB is the filter's nominal headroom (drive 1); sources above
-6.0 dB push the pre-filter knee into saturation. The second saturation stage is driven by source
gain above 0.0 dB after the main filter and the series high-pass, distorting the resonant output before
it is scaled back. The resulting distortion therefore depends on gain staging as well as on the
filter controls.

## Filters

`crates/dsp/src/synth_filter.rs` provides the voice filter. The main filter is a 12 dB/octave
nonlinear state-variable filter with four standard modes: Low-pass, High-pass, Band-pass and Notch
(band-stop), plus a 24 dB/octave Low-pass mode that feeds the resonant low-pass into a second
fixed-damping Butterworth low-pass stage. Its resonance maps from damping at low settings to a very
small damping near 100% and slightly negative damping above 100%, with smooth saturation of the
band-pass state bounding high-resonance and self-oscillating motion. The modes share the same
first-stage low/high/band-pass state; a non-resonant 12 dB/octave high-pass follows the selected
mode. A voice seeds the filter once on each upward crossing of 100% effective resonance, so
moving the Resonance control or a modulation source into self-oscillation starts the tone even
when every source is silent; it does not re-excite every sample while resonance stays high.

- Filter mode: Low-pass (default), High-pass, Band-pass, Notch (band-stop) or Low-pass 24 dB.
- Filter frequency (cutoff): 20 Hz to 20 kHz, logarithmic, default 8 kHz.
- Resonance: 0 to 110%, default 12%. Values above 100% reach self-oscillation; the saturated
  band-pass state bounds the resulting tone.
- Key tracking: 0 to 100%, default 50%; 100% moves cutoff one octave per played octave around
  middle C (key 60).
- High-pass frequency: 10 Hz to 20.5 kHz, logarithmic, default 10 Hz.
- Filter cutoff has two dedicated modulation slots (source and -100% to +100% amount) and the
  modulation matrix's Filter Frequency destination. A full amount shifts cutoff by nine octaves.
- High-pass cutoff is a modulation matrix destination with the same nine-octave full scale.
- Resonance has a modulation matrix destination; modulation may push it above the knob's 110%
  ceiling up to 130% internally.

## Envelopes and LFO

`crates/dsp/src/envelope/adsr.rs` provides a per-sample exponential ADSR. Attack rises to the
peak over its time, decay falls toward Sustain along an exponential curve normalized to land
exactly on Sustain at its time, and release follows the same curve from the level at release to
zero. Times are logarithmic from 0.5 ms to 60 s for attack and decay and 1 ms to 60 s for release;
Sustain is 0 to 100%. Envelope 1 is the amplitude envelope of every voice. Envelope 2 is a general
modulation source with the same ADSR stages.

Envelope 2 can switch to the Cycling Envelope. It restarts on each note and runs as a looped
function generator. Tilt moves the midpoint between a fast-rise/long-fall shape and a long-rise/
quick-fall shape; 50% is a symmetric triangle; extremes use exponential curvature. Hold inserts a
plateau at the top, taking up to half of the cycle. Its four time modes are Rate (0.17 to 1700 Hz),
Ratio (0.25 to 32 times the note frequency), Time (cycle period 1 ms to 60 s) and Sync (tempo
beat divisions from 1/32 to 8 bars). Ratio mode reaches audio rate for FM-style modulation through
Pitch Mod.

The instrument has two identical LFOs, LFO 1 and LFO 2. Each has nine waves: Sine, Triangle, Saw
Up, Saw Down, Square, Sample & Hold, Wander (sample-and-hold with cosine S-curve interpolation),
Linear Envelope and Exponential Envelope (one-shot decaying shapes restarted on each note). Each
has four time modes: Rate (0.02 to 1000 Hz), Ratio (0.25 to 32 times the note frequency), Time
(1 ms to 60 s) and Sync (the same beat divisions). Each has its own On toggle, Retrigger toggle,
Amount (0 to 100%) and dedicated Amount Mod source/amount slot. Off gates that LFO's value to zero
while its phase keeps running; Retrigger off initializes a new voice from that LFO's own
device-level free-running phase. At Amount 0 the LFO value is zero, so no connected modulation
receives anything; the Amount Mod source adds to Amount before clamping and gates to zero while On
is off. The LFO 1 Rate, LFO 2 Rate and Cyc Env Rate destinations in the modulation matrix shift
their rate by up to four octaves either way at full amount.

## Modulation

Every modulation chooser uses the same ten sources: Off, Env 1, Env 2 (or the cycling value),
LFO 1, Key, Velocity, Mod Wheel, Pressure, Slide and LFO 2. Key is bipolar around middle C, from -1
at the bottom of the MIDI range through 0 at key 60 to +1 at the top. Velocity, Mod Wheel, Pressure
and Slide are 0 to 1. Envelopes are 0 to 1; LFO 1 and LFO 2 are -1 to +1 for periodic waves and 0 to
1 for the one-shot envelopes. Slide follows per-note timbre for identified notes and is 0 for
legacy notes.

There are seven fixed local routing slots and a three-row matrix:

- **Osc 1 Shape Mod**: one source and a -100% to +100% amount. The amount adds to Shape before
  clamping to 0..100%, so it can move the waveform even when Shape is at 0%. The host-facing
  amount is bipolar; the device description uses -1 to +1.
- **Pitch Mod** (two slots): each source and -100% to +100% amount adds up to +/-48 semitones to
  both oscillators and the sub oscillator before their individual octave, Osc 2 Detune and Sub
  Octave offsets.
- **Filter Freq Mod** (two slots): each source and amount adds up to +/-9 octaves to the filter
  cutoff.
- **LFO Amount Mod** (one slot for each LFO): one source and 0 to 100% amount adds to that LFO's
  Amount before clamping.
- **Mod Matrix** (three rows): source, destination and -100% to +100% amount. Destinations are
  Off, Osc 1 Gain, Osc 1 Shape, Osc 2 Gain, Osc 2 Detune, Noise Gain, Filter Frequency, Filter
  Resonance, HP Frequency, LFO 1 Rate, Cyc Env Rate, Main Volume and LFO 2 Rate. Full amounts move
  gain by +/-36 dB, pitch by +/-12 semitones, cutoff by +/-9 octaves and rate by +/-4 octaves;
  Shape and Resonance add directly to their 0..1 scales (Resonance up to the internal 130%
  ceiling).

A source may feed several destinations at once. There is no routable random source: the Variation
control is a fixed per-voice offset generator. Modulation amounts are not themselves modulation
destinations. Rate destinations use the previous sample's source values, avoiding an algebraic
loop when an LFO modulates its own rate.

## Voice modes, variation and loudness

Up to 32 voices are allocated in fixed slots. The Voices selector sets a total budget of 4, 8, 16,
24 or 32 voices.

- **Poly**: one voice per note.
- **Mono**: one note at a time rendered with up to four voices; Thickness sets the relative level
  of the three extra voices (0 leaves only the primary voice audible) and they are slightly
  detuned and phase offset to thicken the sound. A new note chokes the previous note unless it is
  a legato overlap. Legato retunes the held voice or voices without restarting envelopes or
  phases. Glide, 0 to 2 s, slides pitch only between overlapping legato notes in Mono. Identified
  occurrences join the same last-note-priority stack: overlapping identified notes follow Mono's
  Legato and Glide, retain their own expression state, and route Off, Choke and expression events
  by occurrence ID, returning to the previous held note when the current one is released or
  choked. A returning held note restores its own velocity too, so the Velocity source and Vel >
  Vol follow the note that is now sounding. Changing Voice Mode clears the stack on an actual mode
  change (a same-valued write changes nothing), while sounding voices remain reachable by Note Off
  in the new mode.
- **Stereo**: two voices per note panned left and right. Stereo Spread sets the pan separation;
  the pair also has a small phase and detune offset so it produces width even with Variation at 0%.
- **Unison**: four voices per note detuned around the pitch by fixed offsets scaled by Unison
  Strength (up to about +/-30 cents at 100%) and spread across the stereo field.

Voices are allocated from inactive slots first, then the oldest released voice, then the oldest
voice. Every note group has one sequence number. The total voice count never exceeds the budget.
Lowering Voices while notes sound retires active voices immediately in that same allocation order
(released before held, oldest first), finishing identified occurrences only after their last layer
or held Mono entry has ended; raising it only opens slots for later notes.

The **Variation** control (0 to 100%) scales fixed per-voice-slot random offsets derived from the
device's Serial seed: up to about +/-12 cents for each oscillator and the sub oscillator and +/-0.35
octave for the filter cutoff. Because offsets belong to the slot and serial, reloading a project
reproduces them. A subtle loudness compensation raises low notes by up to 2.5 dB relative to middle
C, where the boost reaches zero. The master Volume silence decision is applied before that
compensation: Volume at or below the -70 dB silence floor is exactly silent for every key, while
keys above the floor receive the low-note boost.

Master controls are Volume (-70.6 to 0 dB, default -8 dB), Vel > Vol (0 to 100%, blending
velocity-controlled gain from no effect to full velocity scaling), Transpose (-48 to +48
semitones), Note PB (per-note pitch bend from MPE, default on) and PB Range (0 to 12 semitones
around the wheel, default 2).

## Per-note expression

The device implements `NoteInstanceDevice` for identified notes. Each identified note-on carries
an initial pitch, pressure and timbre state; its voices share the identity until every layer has
ended. Expression events update only the addressed occurrence, including its release tail.
Choke silences its voices at once and releases the identity. Finished identities are reported
through `drain_finished` only after their final voice has ended; zero-level retained layers and
occurrences held beneath a newer Mono note stay active until they actually end or are choked.
Pressure feeds the Pressure modulation source and adds no gain by itself; Slide feeds the Slide
source from timbre. Per-note pitch is applied in semitones only while Note PB is on. When no voice
is free the oldest voice is taken as for ordinary notes, except that admission is refused if the
bounded lifetime table is full. Ordinary notes keep their note-on/note-off, sustain pedal, wheel
and channel-pressure path.

## Panel

The panel is built from the Suhina device SDK in `devices/subtractive/src/panel.rs`; every control
is a typed SDK widget or a passive drawing using theme tokens, so themes change palette, series
colors (`--device-display`, `--device-series-1` to `5`), fonts and control styling without moving
the layout.

The compact row (1080 by 168 px) is one continuous control surface without separate boxed
sections. Accent-token headings and thin theme-border dividers lay out seven columns from left to
right: Osc 1 (On toggle, wave menu, Oct and Shape, and a live Osc 1 waveform scope underneath),
Osc 2 (On toggle, wave menu, Oct and Detune, and a live Osc 2 waveform scope underneath), Osc Mix
(Noise toggle, Osc 1/Osc 2/Noise gain dials and a live combined mix scope of the enabled
oscillators and noise, weighted by their gains, octaves and detune), Filter (Mode menu with
Low-pass, High-pass, Band-pass, Notch and Low-pass 24 dB, Frequency, Resonance, Key, High-pass and
a live filter response graph showing the selected mode's slope), Env 1 (A/D/S/R knobs with the
reusable interactive ADSR graph below them), LFO 1 (On toggle, wave menu, a Rate control that
binds to the active rate mode — Rate, Ratio, Time or Sync — with the other mode controls hidden so
the shown value always has an effect, Amount and a live modulation scope), and Voice (Mode, Voices,
Variation, Glide, Volume and a live stereo peak meter). Dials are native `Dial` widgets with
captions and tooltips; choices are menus. Lit toggles fill with the theme accent and show their
caption, while silent toggles show Off.

The expanded editor (1580 by 560 px) continues the same single-surface style with accent headings
and theme-border dividers, holding all 96 parameters in ten sections in two rows of five: Osc 1,
Osc 2/Noise, Filter, Pitch/Env 1 and Sub Osc on top; Env 2/Cycling, LFO 1, Mod Matrix, Voice and
LFO 2 below. The Sub Osc section binds its On, Octave, Gain and To Filter controls; LFO 2 has the
same Wave, Rate Mode, Amount, Amount Mod and Retrigger controls and live scope as LFO 1.
Rate-mode fields (Rate, Ratio, Time and Sync) are shown only for the chosen mode; every parameter is bound on the expanded canvas. Envelope 1 and non-cycling Envelope 2 each
pair their A/D/S/R knobs with the reusable host-drawn interactive `Widget::Envelope` graph; when
Envelope 2 is switched to Cycling, its graph is replaced by the reusable `Widget::CyclingScope`,
which draws the live Tilt/Hold curve and can be dragged horizontally for Tilt and vertically for
Hold. Osc 1 and Osc 2 each use the reusable host-drawn `Widget::OscillatorScope` following their
Wave (and Osc 1's Shape) controls; Osc 2's waveform draws its fixed zero shape. The compact Osc Mix
column and both LFO displays use the reusable host-drawn `Widget::OscillatorMixScope` and
`Widget::ModulationScope`, following Wave/Amount and the On toggle (flattening when off) and the
mix controls respectively; the Filter
sections use the reusable host-drawn `Widget::FilterScope` to plot the selected filter mode's
response over 20 Hz to 20 kHz, following Mode, Frequency and Resonance, in the theme's
`--device-series-4` color so it stands apart from the oscillator and LFO scopes; its response
curve is clipped to the plot field rather than clamped, so a response below the plotted -48 dB
floor leaves through the bottom edge and vanishes instead of drawing a horizontal line there. A signal-flow
diagram and live peak readouts are drawn with theme tokens. The host-drawn graphs follow each
referenced parameter's live effective value when LFO modulation drives it (for example Shape
moving the Osc 1 waveform and mix scopes, or Filter Frequency/Resonance moving the response curve),
while the knobs and readouts stay anchored to the base or automated value. Toggles fill with the theme accent
when on and show Off when off.

A controller's knobs page through one fixed default order based on the closed device: the compact
panel's dials first, then the remaining continuous and whole-number controls of the expanded panel
quadrant by quadrant (top row left to right, then bottom row left to right), row-major inside each
quadrant (the expanded panel's numeric fields included, and independent of its rate-mode fields).
The device header's **Parameter Map** button opens the fully expanded panel in parameter mapping
mode, where every map-able control shows its controller dial number (or `–` when disabled); the
original compact device panel below mirrors the overlay in a slightly darker accent. Clicking a
parameter in either panel picks it and focuses the **Order** field, so typing a number immediately
moves the parameter to that controller position; **Mapped** enables or disables it (a re-enabled
parameter joins the end, ready to be moved). The expanded header's configuration dropdown chooses
**Default**, a saved configuration, or shows **Custom** for an unsaved mapping; the name field and
**Save** button store the current mapping under a chosen name, and the **Delete** button removes
the selected saved configuration from the device and the library file (keeping the current map as
**Custom** if it was active, and disabled when no saved configuration is selected). Changing a
mapped parameter
activates **Save** and leaves the chosen configuration as saved until **Save** is pressed; with the
name field empty, **Save** overrides the chosen configuration, while a typed name saves the
mapping under that name. Up to 32 named configurations fit on one device. Saved configurations are written as
JSON to `Parameter Maps/subtractive.json` under the library (`Documents/Suhina` by default):
`{ "version": 1, "device": "subtractive", "maps": [{ "name": "Live", "parameters": [...] }] }`.
They are loaded when a session or Subtractive device opens, so saved maps survive quitting and
Reopening Suhina or starting a new project. Loading and saving merge library and project
configurations with library entries winning same-name conflicts; project-only configurations
are kept, saving refuses to overwrite an invalid, malformed or unreadable file, to exceed 32
merged configurations, to write more than 512 KiB, or to copy an unknown dial id from a project
configuration into the library file. Deleting a saved configuration removes it from the device
and the library file; deleting an active configuration leaves its order as **Custom**, deleting a
project-only configuration does not create a file, and deleting the last configuration leaves a
valid empty configuration list (or clears the device map when its current order matches the
default). Undo and redo check that the library file still holds the
bytes the history step expects before writing; a step that would erase or overwrite another open
project's later save or delete of the same file is refused without moving the history step or
the project. Selecting refreshes only the selected device. The enabled parameters, current
configuration and a copy of the configurations are also stored with the device in its version 2
`suhina/parameter_map` extension, saved with the project and edited by `device.setParameterMap`,
`device.saveParameterMap`, `device.deleteParameterMap` and `device.selectParameterMap`. Those
four metadata commands do not
rebuild the playing graph: controller readings and the library file update while the engine keeps
its graph. The controller reading's `dials` follows the current map, and later sessions reopen the
same configurations and selected order. Agents may not run `device.saveParameterMap` or
`device.deleteParameterMap` and are refused `edit.undo`/`edit.redo` when the next history step
would change a library file; ordinary project undo and redo stay available. `Device::readouts` publishes output peaks, linear meter
values and active voice count for the compact panel's peak meter.

## Presets

`presets/subtractive/` ships CC0 factory presets of Suhina's own: a warm poly pad, a round bass,
glass keys, a wide unison lead and a crisp stereo pluck. Each names every parameter; none comes
from another product.

## Verification

Tests cover: oscillator waveform continuity (including fractional Shape across the Triangle fold)
and band-limited spectrum; the default patch's Saw, Shape 0%, Sine and -1 octave settings; the
independent sub oscillator's octave, gain and routing; exponential ADSR times and curves; all five
filter modes' responses (including the steeper 24 dB low-pass), resonance, self-oscillation seeded
on later or modulated resonance crossings, and stability; the filter response graph's magnitude
curve leaving the plot field instead of flat-lining; all oscillator
shapes; filter routing and gain-staged saturation; envelope/cycling/LFO modes for both LFOs and
every modulation source and destination; voice modes, allocation, stealing, immediate voice-budget
shrink, Mono legato/glide and velocity restoration including identified overlaps, expression and
sustain; voice-mode change releasability; MPE identified notes, expression, choke and retirement
including zero-level layers; deterministic Variation offsets; LFO Amount zero and each LFO's On
toggle silencing its routes; block-size independence; every sample rate from 8 kHz to 384 kHz;
hostile input; allocation-free reset; parameter-map conflict, validation, deletion and agent
restrictions; and a golden render pinned at 48 kHz. The registry's conformance suite runs on the device, and its
panel and controller dial order are checked for parameter coverage and bounds.

## Known differences and limits

- Shape curves are original approximations chosen for musical range, not transfers measured from
  another instrument.
- The filters are own equations in the same broad class (12 dB state-variable modes plus a cascade
  with a fixed Butterworth second stage for 24 dB low-pass, with bounded resonance), not exact
  replications of any named filter design.
- Ratio-mode audio-rate pitch modulation is exponential frequency modulation and is not
  oversampled; extreme amounts and high notes can alias.
- No audio input, oscillator sync mode, sample playback, preset randomizer, or import mapping from
  foreign project files is implemented in this first version.

## Sources

- Public product manual and release notes of a compact subtractive synthesizer, public
  parameter reference and reviews, consulted only for facts and behaviour (see the repository's
  research notes); all implementation choices are Suhina's own.
- Standard DSP references used as general knowledge: PolyBLEP band-limited synthesis, trapezoidal
  state-variable filters, equal-power panning and exponential envelope curves.
