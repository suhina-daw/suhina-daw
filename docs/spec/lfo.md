---
description: The built-in LFO effect - its controls, waveforms, transport behavior, scrolling history scope, additive parameter modulation, and secondary live parameter feedback
read_when: LFO, LFO device, modulation, modulation mapping, map parameter, lfo.map, lfo.unmap, lfo.setRange, mapped parameter, accent dot, modulation indicator, live parameter value, LFO scope
type: spec
status: current
last_verified: 2026-12-28
covers:
  - devices/lfo/**
  - crates/dsp/src/lfo.rs
  - crates/engine/src/modulation.rs
  - crates/engine/src/scope.rs
  - crates/engine/src/meters.rs
  - crates/engine/src/plugin_params.rs
  - crates/engine/src/automation.rs
  - crates/session/src/modulation.rs
  - crates/model/src/modulation.rs
  - crates/ui/src/detail/lfo_modulation.rs
  - crates/ui/src/detail/device_canvas.rs
---

# LFO and parameter modulation

Suhina's `lfo` (`devices/lfo`) is an effect device that passes audio through unchanged and produces a
low-frequency control signal. Its eight mapping slots (1 to 8) each add modulation to one parameter
of another top-level device on the same track: a native built-in or `.sd` device, or a hosted
plug-in (CLAP, VST3, VST2, AU/AUv3 or Faust). This is Suhina's own design; the controls, history
buffer and modulation model below are the contract.

## Device

`lfo` is a built-in effect (`DeviceKind::Builtin("lfo")`, role `Effect`) and can sit anywhere on a
track's chain, on audio and note tracks alike.

| # | Id | Name | Range | Default | Kind, unit |
|---|---|---|---|---|---|
| 0 | `wave` | Waveform | Sine, Triangle, Square, Saw Up, Saw Down, Sample & Hold, Smooth Random | Sine | choice |
| 1 | `sync` | Sync | off/on | off | toggle |
| 2 | `rate` | Rate | 0.01 – 20 | 1 | Hz, logarithmic |
| 3 | `time` | Time | 4 Bars, 2 Bars, 1 Bar, 1/2 Dotted, 1/2, 1/2 Triplet, 1/4 Dotted, 1/4, 1/4 Triplet, 1/8 Dotted, 1/8, 1/8 Triplet, 1/16 Dotted, 1/16, 1/16 Triplet, 1/32 | 1/4 | choice, cycle length in beats |
| 4 | `depth` | Depth | 0 – 1 | 1 | percent, depth of the swing |
| 5 | `offset` | Offset | -1 – 1 | 0 | percent, bias of the center |
| 6 | `phase` | Phase | 0 – 1 | 0 | percent, phase shift in cycles |
| 7 | `delay` | Delay | 0 – 10 | 0 | seconds of playback before the swing starts |
| 8 | `attack` | Attack | 0 – 10 | 0 | seconds the swing takes to fade in after the delay |
| 9 | `smooth` | Smooth | 0 – 1 | 0 | percent, moving-average width of the waveform |
| 10 | `jitter` | Jitter | 0 – 1 | 0 | percent, repeatable per-cycle timing jitter |
| 11 | `hold` | Hold | off/on | off | toggle, freezes output and phase |
| 12 | `retrigger` | Retrigger | off/on | off | momentary button, jumps phase to `phase` |

The waveform at cycle position `cycles` is in -1 to 1 for every shape; Sample & Hold holds a
repeatable pseudo-random value for each cycle and Smooth Random glides between the same values.
`smooth` averages the waveform over a small symmetric window (at most 8% of a cycle each side,
five weighted samples); `jitter` offsets each cycle by repeatable hash-based timing jitter of up to
5% of a cycle. Both are pure functions of the cycle position and settings, so any block size gives
the same sound. The output is `clamp(0.5 + 0.5 * (offset + wave * depth * gate), 0, 1)`, where
`gate` is 0 during the delay and then ramps from 0 to 1 over the attack. With the defaults
(`depth` 1, `offset` 0) the output covers the whole 0 to 1 travel.

### Transport, hold and retrigger

While the transport is rolling, tempo-synced cycles derive their phase from the song beat, so they
follow seeks, loops and tempo changes, and free cycles advance at the chosen hertz rate and keep
their phase across stops. The delay and attack clock counts seconds since playback last started,
and starts again when playback starts from a stop.

While the transport is stopped, the LFO runs a live display waveform from the same settings at the
current tempo and cycle length (or rate), so playing notes live from a MIDI controller hears the
same modulation its live feedback shows. The stopped waveform applies no delay or attack gate;
those shape transport playback. Starting playback aligns a synced LFO to the song's beat and resumes
a free LFO from its playing phase.

`hold` freezes the output, phase and delay/attack clock at their current values while playing, and
holds the stopped live level while stopped. New scope samples stay at the held level (a flat
line). Leaving hold resumes from that frozen position: in synced mode an offset makes the beat
continue where it stopped.

A rising edge of `retrigger` jumps the current cycle to the `phase` setting (free cycles restart at
zero; synced cycles get an offset so the current beat is at `phase`), keeping delay/attack time; the
scope records the resulting step as a discontinuity. In synced mode the hold-release and retrigger
offsets last only for the current playback run: starting playback again from a stop with Hold off
clears the offset so the LFO follows the song's beat again. Starting under Hold keeps the frozen
phase until Hold is released.

The device publishes its output, phase and gate, absolute cycle position, cycles per second,
seconds played since the last start, and whether the transport is playing as readouts (`#r0` output,
`#r1` phase, `#r2` gate, `#r3` cycles, `#r4` cycles per second, `#r5` elapsed seconds, `#r6`
playing) for its panel and for current-state readouts.

### Scrolling history scope

The scope is a fixed ring of 512 samples per watched device, filled by the audio thread at a
300 Hz control tick (`scope::SAMPLE_HZ`) with the device's actual output after waveform, rate,
phase, smoothing, jitter, depth and offset shaping. New samples enter at the right edge; older
samples scroll left. Each sample is stored once, so changing `depth`, `offset`, `smooth` or
`jitter` affects only samples appended afterwards and never morphs the history already scrolled
left. `hold` flatlines newly appended samples at the held level; `retrigger` can step the trace.

The audio thread samples at 300 Hz, above the Nyquist frequency of the 20 Hz free-rate maximum
and the fastest synced rate (1/32 at 999 BPM, about 133 Hz), and the
host copies samples to the monitor with atomics; drawing averages the ring samples that fall into
each graph column (decimation) and never changes the DSP math. The graph draws a horizontal baseline
at the offset-shifted center and marks the newest sample with an accent dot at the right edge.

## Mappings

A project keeps `modulations`: each mapping names the LFO device (`source`), the target device
(`target`) on the same channel, the LFO slot (1 to 8), the target parameter id, a `min`/`max` range
on the parameter's 0 to 1 travel (both 0 to 1; `min > max` inverts) and a `bipolar` rule (default
true). A parameter has at most one source: mapping it again moves the mapping. One slot holds one
mapping; an LFO holds at most eight, and a channel holds at most 64 mappings
(`MAX_CHANNEL_MODULATIONS`). Only continuous and whole-number parameters can be targets:
for built-ins (`ParamInfo::is_modulatable`), `.sd` graphs (a continuous, logarithmic, integer, knob
or number `ParameterControl`) and hosted plug-ins (a listed, writable, non-hidden, non-toggle,
non-choice parameter, `ParamInfo::holds() == false`) toggles, choices and buttons are refused. In
the panels only controls that present a numeric parameter as a knob, dial, slider or number field
are offered, and the generated `GraphParameter::modulatable` flag carries the same rule for
built-in, `.sd` and plug-in panels. A mapping is ignored while either device is disabled, missing
or moved out of the channel's top-level chain, and the session drops stale mappings after every
edit. Copying, cutting, pasting or duplicating whole tracks keeps the mappings whose source and
target are both on the copied channels, remapping both endpoints to the copied devices' new ids;
freezing a track keeps the mappings of its kept channels in the freeze project, so the render
plays them as the live chain does and a mapping edit makes the frozen file stale.

For a hosted plug-in the parameter id is the plug-in's own id in decimal; the mapping uses the
plug-in's parameter listing (`device.pluginParams` / the generated panel's parameter list), and the
session refuses a plug-in whose parameters are unavailable, not running on a live track, or do not
include a writable numeric parameter. A frozen track's resting plug-in answers from the listing
remembered when it stopped; after a project reopen, when no listing is cached yet, the first
mapping or listing request starts a background host probe and asks the caller to try again once
the rack's next sync has taken the listing, without blocking the window or session thread.
Read-only mapping listings use cached parameter names while a stale live listing refreshes in the
background. Writing a new base for an undriven parameter with no stored project value requests a
fresh listing tied to that mapping request (its source LFO, resolved slot and target parameter)
and asks the caller to retry until it answers; only the host read started for that request can
answer it, while a panel read or a reply for another or superseded request is discarded, so what a
plug-in loads in its own editor is never mapped from the previous preset's cached values. Closing its
editor, a manual editor edit or a changed state read marks the listing stale, while modulation
echoes and ordinary automation-lane echoes do not. An offline render asks a plug-in once more for its listing when the first one is missing or empty
and a mapping or automation lane needs its metadata, so exported and frozen files match
playback. The host
sends each listed plug-in's parameter shapes and listed values to the engine through `PluginParams`,
alongside `PluginSteps`; the first listed
value of each parameter stays as its reported stable base when later live listings carry a
modulated effective value, and only writable, non-hidden, continuous numeric parameters are in
that list. Mapping a plug-in parameter for which the project stores no value records its listed
value as the project's stored base, so the live effective value the plug-in reports back is
never mistaken for a manual base edit; a project that stores no such value (for example from an
older project) still reports the stable first listed value in its panel while modulated. M4L devices imported
from another DAW are `DeviceKind::Foreign` placeholders that do not run and carry no runnable
parameters, so they cannot be mapped or show live feedback yet; when they become hosted devices
they use the same plug-in path and the same `GraphParameter` feedback fields as VST3/AU/CLAP.

Modulation is **additive**: the effective value is
`clamp(shape.from_normalized(clamp(base_or_automated_position + delta, 0, 1)), min_bound, max_bound)`
in the parameter's own unit, with a whole-number parameter cut toward zero as usual. The target's
stored base value and its automation lane are never changed by modulation: the lane keeps playing
and its value feeds the base of the formula. The mapping's `min` and `max` are positions on the
parameter's 0 to 1 travel, not absolute clamp bounds around the base: dragging a mapped control
edits its base/center anchor (`device.setParam` in one pointer-drag gesture), leaving the
mapping's `min`/`max` and every automation point as written. The effective window shifts with the
dragged base because the normalized delta is added on top of it, and clamps at the parameter's
bounds. The expanded LFO panel's mapped range `min`/`max` fields read and write those same mapping
values through `lfo.setRange`; neither a base drag nor a range edit rewrites the other. A manual
base edit while an automation lane is enabled keeps the existing "Off: set by hand" convention:
the lane is disabled, its points are kept, and the engine follows the dragged base. Reports a
hosted plug-in sends back that match the monitor's live effective value for a mapped parameter
are treated as echoes of the modulation, not manual edits, so they cannot overwrite the base
during a drag; for a stepped parameter the echo tolerance stays within half a step, and an AUv3
editor report is a manual move even when its value matches the live effective value. For a **bipolar** mapping (the default) the LFO output
`u` in 0..1 gives `delta = (u - 0.5) * (max - min)`, swinging symmetrically around the base; for a
**unipolar** mapping `delta = min + (max - min) * u`, adding the range directly. For hosted plug-ins
the shape is the linear range from the plug-in's listed `min`/`max`, the base is the project's
stored value for that parameter id (or the first listed value kept stable when the project sets
none), and the effective value is converted back to the plug-in's own range before it is sent. The
monitor publishes the effective value and whether it is clamped at the parameter's minimum or
maximum for all target kinds.

## Commands

| Id | Kind | Parameters | What it does |
|---|---|---|---|
| `lfo.map` | edit | `track`, `device` (the LFO), optional `slot` (1 to 8; default: the existing slot when the parameter is already mapped on this LFO, else the first free), `target` (device path on the track's own chain: built-in, `.sd` or hosted plug-in), `param`, optional `min`, optional `max`, optional `bipolar` (each defaults to what the slot already has; an empty slot takes 0, 1 and true) | Maps the slot to the target parameter additively; mapping a mapped parameter moves it |
| `lfo.unmap` | edit | `track`, `device` (the LFO), `slot` | Removes the mapping in the slot |
| `lfo.setRange` | edit | `track`, `device`, `slot`, `min`, `max`, optional `bipolar`, optional `gesture` | Changes the mapped range and polarity |
| `lfo.list` | read | `track`, `device` | Lists the LFO's mappings with target names, parameter names, ranges and polarity |

Mapping refuses a source that is not an LFO, a nested target, another LFO, a toggle, choice or
button parameter, an unknown parameter, a plugged-in target whose parameter list is unavailable or
lacks a writable numeric parameter, a slot outside 1 to 8, a range outside 0 to 1, a new mapping that would exceed the project's
1024-mapping limit (`MAX_MODULATIONS`) and one that would exceed its channel's 64-mapping limit
(`MAX_CHANNEL_MODULATIONS`). Canonical decimal plug-in
parameter ids (`"07"` and `"7"`) name the same target when mappings are pruned and validated. Each
edit is one undo step (and an `lfo.setRange` drag with one gesture id is one step), and the playing
engine hears each edit.

## Engine

The engine builds each chain's modulation plan with the graph (off the audio thread). The LFO
sources and native target base values live in [`crate::automation::DeviceLanes`]'s modulated states;
hosted plug-in targets live in their slot's [`crate::plugin_params::SlotParams`] modulated states.
The plan computes normalized deltas at the transport frame grid (every 32 frames' worth of beats
anchored to absolute beats, so the sound does not depend on block size), following the source LFO
device's input-time transport spans (including automation of the LFO's own parameters) and matching
each synced mapping's beat to that target device's input-time transport spans, with a discontinuity
detected on the target beat rather than the source beat. A chain plays at most 64 mappings; hosted
plug-in targets are given the same transport-time plan as audio effects. For a built-in or `.sd`
target it pushes delta changes into `DeviceLanes`, which merges them with that block's automation
changes and resolves effective values for the device. For a hosted plug-in target it pushes delta
changes into `SlotParams`; `SlotParams::plan_delayed` emits effective `ParamEvent`s at the block's
first frame, at automation lane points and `RAMP_STEP` frames, at every LFO delta change and at a
historical span boundary, combining the lane/set base with the delta and clamping it with
`automation::modulated_value`; within the slot's 512-event block cap, lanes and modulated
parameters share intermediate events fairly by their demand in the block (span starts and
boundaries keep priority, and unused shares are redistributed). Pacing spreads a scarce budget
across the block only when total demand exceeds it; when every lane point and modulation change
fits, each keeps its frame. A full change list keeps the previous delta so the dropped change is
retried in the next block. Base and automated values stay in their separate fields in both paths;
only effective values reach devices or plug-ins. The plan allocates only at graph build (including
each modulated plug-in parameter's delta buffer), with room reserved for a block's changes; the
audio callback does no allocation, blocking locks or logging. During a latency-split transport
transition, a stopped source span whose target still plays its input-time tail keeps the LFO's
delay/attack clock and free-running phase continuous across pieces and blocks instead of
restarting them per block. Stopped Hold caches the held display value with the scope so phase and
retrigger edits do not move live feedback off the held level. While a source and its target are
both stopped, the plan drives the target with the same live display waveform the scope and feedback
show, emitting changes on a fixed grid counted from stopped frames so block size does not change the
sound. Through a stopped source's latency tail while the target still plays, the target follows the
LFO at its own beat on the fixed grid, and the delay/attack clock keeps running from the playing
clock. While the target is stopped and the source still plays, the target keeps the delta it last
sent while playing. Adopting a running chain after an edit
keeps each surviving modulation source's LFO phase, free-running cycle count, delay/attack clock, hold
state and retrigger edge, so free LFOs and fade-ins continue across graph swaps. An unchanged
mapping keeps its last applied delta for both native and hosted targets, so adding an unrelated
device while the source is held does not step a mapped parameter. Adopting a running
plug-in slot swaps its modulation target list, queues the stored base value for a parameter that is
no longer modulated, and sends the effective value of a newly modulated or range-changed target
while stopped, so removing a mapping restores the base. Any output reopen or sample-rate
reconfigure that carries plug-ins onto a replacement renderer also carries the controller's latest
`PluginSteps` and `PluginParams` maps onto its plug-in slots, so hosted modulations and stepped
lanes survive the switch.

A live base edit (`device.setParam` from a mapped knob drag) updates the target's base in the
modulation plan rather than writing the bare base to the device: native targets queue a frame-0
base change in `DeviceLanes` that is merged with the current delta in `resolve_modulation`, and
hosted plug-in targets update the set base `SlotParams` already combines with modulation. The
effective value moves with the drag on the next block and never snaps back to a stale base when
the next LFO step lands, while the stored project base changes only through the command that
owns the drag gesture.

The renderer publishes each mapped target's live effective value in its own unit, its normalized
modulation delta and its clamp state (in bounds, at minimum, at maximum) through
`MeterMonitor::modulation_value`, `MeterMonitor::modulation_state` and
`MeterMonitor::modulation_feedback`, updated each block, including while stopped: the stopped
modulation plan evaluates the same live display waveform the scope shows and applies it to the
target, so mapped knob indicators and audible parameters sweep together without touching the stored
base or automation. Editing Phase or Retrigger while stopped moves the stopped scope, modulation
feedback and target at once, and a held level stays held in all three. The monitor key packs the device id and parameter key into one nonzero `u64`: a
built-in/`.sd` parameter index or the full decimal parameter id for a plug-in. The same
`GraphParameter` feedback fields (`ParamModulation { effective, delta, normalized_delta, clamped }`)
drive native built-in, `.sd` and hosted plug-in panels, so a modulated parameter shows live
effective feedback wherever the host exposes that parameter; indicators and base-drag previews use
the parameter's normalized travel (linear, logarithmic, Gain or whole-number truncation) and the
normalized delta rather than raw value units. The modulation tables use a sequence counter so a
feedback read that races a publish returns `ModulationFeedback::Busy` instead of a mixed entry;
the session defers classifying a plug-in editor report in that case rather than treating it as a
manual edit, and a deferred report is matched against the current effective value and the recent
values published before it so a moving LFO does not turn its echo into a manual edit. That
echo history keeps only values actually sent to the target, in double precision, and expires its
historical values after 250 ms of rendered audio without new sends even while the LFO is held or
its depth is zero, so an idle mapping cannot suppress a matching manual edit indefinitely. The session's remembered fallback also expires once the
engine stops publishing a target, such as when its source is disabled while the mapping remains.
M4L import
placeholders carry no runnable parameters yet (see Mappings).

### Thread and buffer ownership

- **Audio callback (real-time):** owns each `Modulation` plan's LFO DSP state and per-chain
  `DeviceLanes`; it writes the `ParamEvent` buffers of each `PluginSlot` and appends LFO scope
  samples into `ScopeMonitor`'s rings, including for LFOs inside device groups using their nested
  device path key. Every block path allocates nothing, blocks on no lock and does no logging: the
  scope append uses a bounded CAS try-lock that never waits and drops that block's scope samples
  while an owner reset holds the ring's short fixed-size writer lock. The LFO's `take_scope` batch
  is copied into a fixed `[f32; MAX_SCOPE_BATCH]` buffer and drained into the ring through
  atomics; a block with more ticks keeps the newest batch and its sampling clock keeps
  advancing.
- **Monitor (`MeterMonitor`):** owns `ScopeMonitor` (16 watch rows, one fixed 512-sample atomic ring
  each) and the modulation tables (64 entries per track, for every project track up to 1024,
  metered or not). Rows are allocated by active
  `(track, device id, path)` ownership: views of one device share a row, a replacement device at
  the same path resets the old owner's ring, and distinct devices get distinct rows even when their
  path keys collide. A row is released two frames after its panel stops watching it, and a full
  table evicts the least recently watched row rather than an active panel's. The UI claims a watch
  row and reads samples with atomic loads; the audio
  thread appends samples with atomic stores under the current device id and generation (a chain
  built before ids were assigned, whose device id is `NONE`, matches the watched path), and resets
  a row's count when its owner changes. Past ring samples are immutable; shaping changes affect
  only subsequently appended samples.
- **Graph build / control thread:** owns the project, `Modulation` source/mapping plan and the
  plug-in `PluginParams` metadata. `SlotFactory` creates `SlotParams` and `Modulation::build`
  registers modulated targets off the audio thread, reserving all change/event capacity there.
  Graph swaps adopt running plug-in slots on the audio thread without allocating (`SlotParams::adopt`).
- **UI thread:** owns the `Detail` model and `GraphParameter` metadata only; it never writes DSP
  state, base parameter values or automation lanes directly. Mapped-knob drags emit
  `device.setParam` actions carrying one gesture id; `follow_modulation` reads the monitor and
  writes only each parameter's secondary `ParamModulation` feedback, leaving `value`, text and
  lane readouts on the base/automated value. The scope panel only reads the monitor ring and
  decimates samples per graph column for drawing.

The audio thread samples the scope at 300 Hz (`scope::SAMPLE_HZ`), above the Nyquist frequency of
the 20 Hz free-rate maximum and the fastest synced rate (1/32 at 999 BPM, about 133 Hz). While the transport plays it records the actual LFO output; while
stopped it runs the live display waveform from the same settings and rate/cycle length, and the
mapping plan uses that same phase for both knob feedback and the target's modulation so the sine
keeps scrolling leftward and notes played live hear it. Hold freezes the scope at its held level and flatlines new samples only while active;
releasing Hold resumes the live display from the frozen phase. Fast-rate drawing averages the ring samples in each
graph column; if the graph is narrower than the ring the trace is decimated for display only and
never feeds back into DSP modulation math. A retrigger step is shown as a discontinuity because each
sample is stored once.

## Panel and live feedback

The LFO panel is an SDK layout with the host-drawn scrolling history (`Widget::LfoScope`) and
the host-drawn mapping list (`Widget::LfoMappings`) of eight slots. The compact device panel
(560 × 168) keeps the primary performance controls: Waveform, Sync with Time or Rate
(logarithmic, as its parameter is), Depth, Offset, Phase, Hold and Retrigger; it shows the mapping
slots in two columns of four rows, 552 points wide, so the device and its mapping rows take less
horizontal space. The expanded panel adds the fade-in Delay and Attack dials and the shape Smooth and Jitter
dials (always visible in the expanded panel), and shows the mappings in one column with the percent range
fields and a Bi/Uni polarity toggle of each mapped target. Each slot has a Map button (click it
again or press Escape to cancel arming) and, when mapped, an Unmap button and its live effective
value with a clamp mark.

Every mapped parameter control on any device panel (custom canvas or generated list, compact or
expanded) keeps its real control and shows a theme-accent dot, a labeled `live <value>` readout,
and when the engine publishes live feedback, a secondary accent arc/ring plus delta bar/marker
sweeping from the base marker to the effective value, with a cap at the bound when clamped. The
arc follows the control's drawn knob or dial circle, so tall dials such as Subtractive's Filter
Freq show the same curved live indicator as Shape and Detune. The
base control, its value text and automation readouts stay anchored to the base or automated value.
Dragging, stepping with the keyboard, typing or double-click resetting a mapped control edits its
base anchor through `device.setParam` (one gesture for the whole pointer drag, with the release
frame committing the final value); the base marker and live arc use the dragged base in that frame
so the indicator shifts immediately, and no monitor feedback writes the base back. A plain click
opens the mapping menu naming the LFO and its slot, with a Delete button that unmaps it.

While a slot is armed (Map mode), every unmapped knob, dial, slider and number control of another
device on the track's own chain — built-in, `.sd` or hosted plug-in — whose
`GraphParameter::modulatable` is true takes the click as its target and shows an accent frame,
keeping its name, value and control visible; clicking it maps it to that slot. Every control
already mapped to the active LFO gets a prominent accent ring badge over its dot, while a control
mapped to another LFO gets a hollow muted ring, so the active LFO's mappings stay distinguishable.
Mapped controls are not duplicate mapping targets: clicking one in Map mode opens its mapping
menu instead of emitting another `lfo.map`, and leaving Map mode clears the Map-mode
badges (the ordinary accent mapping dot remains).

**The mapping menu.** A click on a mapped control opens its mapping's menu, and a right-click on
a mapping in the LFO's panel opens the same one. **Min** and **Max** are sliders over the
parameter's travel in whole percent, whose values can also be typed, and **Bipolar** is a check
box; each runs `lfo.setRange` with the rest of the mapping as it is, and one drag is one undo
step. **Choose another target** starts Map mode for the mapping's slot, so the next click on a
parameter moves the mapping there with its range and polarity. **Delete** runs `lfo.unmap`. The
sliders and the check box leave the menu open. A control that moves several mapped parameters
shows the rows of each, and their accessible names say the parameter and the slot.

The mapping list shows the same labeled live
effective suffix, clamp mark and delta bar for each slot and its Bi/Uni polarity toggle in the
expanded panel, and its `min`/`max` range fields stay bound to the same mapping values the base drag
leaves untouched. The panel requests new frames while a mapped value or the LFO graph moves during
playback. Host-drawn graphs and scopes in device panels (Subtractive's oscillator and mix waveform
previews, filter response, modulation/cycling/envelope graphs, and custom `Graphic` drawings and
`Handle` points such as FM Synth's operator, filter and pitch envelope graphs) likewise draw mapped
parameters from the monitor's live effective value, so Shape and similar controls visibly move
their graph in real time while the base controls and readouts remain anchored; dragging a live
handle edits its stored base value.

## Project file

Version 31 writes `project.modulations` when non-empty:
`[{ "source": id, "target": id, "slot": 1, "param": "gain", "min": 0.0, "max": 1.0 }]` (a plug-in
target's `param` is its numeric plug-in id in decimal); a unipolar
mapping adds `"bipolar": false` (the field is omitted for the default bipolar rule, and files
without it read as bipolar). Earlier files have no modulations. A malformed mapping (missing
fields, zero ids, slot outside 1 to 8, range outside 0 to 1) is refused by the reader; model
validation checks slots, ranges, device pairs and duplicates.

## Tests

- `devices/lfo/src/tests.rs` and `crates/dsp/src/lfo.rs` tests: waveforms, pass-through, synced and free
  transport, delay/attack, depth/shape, smooth/jitter, hold, retrigger, synced hold/retrigger offsets
  clearing when playback restarts from a stop with Hold off, a synced retrigger at playback
  start, the 300 Hz sample tick above the fastest synced rate, scope batches keeping the newest
  samples and clock, and scope sample batches.
- `crates/engine/src/modulation_tests.rs`, `plugin_params_tests.rs`, `scope_tests.rs` and inline
  `meters.rs` and `meters_monitor_tests.rs` tests: mapped sound, block-size independence with two mappings on one device,
  additive automation with untouched base/lane, source-LFO parameter automation, bipolar and
  unipolar rules, clamping and clamp state, hold flatline and retrigger step, scope history without
  retroactive morphing, scope capture, disabled LFO restoring the stored value, running free-LFO
  phase kept on the first mapping, hosted plug-in modulation reaching parameter events and clamping,
  plug-in modulation adding to an automated base without mutating the stored base or lane, target
  input-time span alignment across a delayed loop boundary for native and hosted targets, stopped
  hosted plug-in frame-0 modulation changes, latency-split stop tails keeping continuous
  modulation across block sizes and block-size-independent after the stop, stopped targets following
  the live display waveform and feedback (including live MIDI notes through a mapped device pan),
  stopped Hold retaining its held value, a stopped mapping's echo history expiring when held,
  modulated VST3
  span closing and full change-list retry, and live base drags shifting the effective window with
  clamps for native and hosted targets while mapped range edits stay in step.
- `crates/session/tests/modulation.rs` and session unit tests: mapping, slots, ranges and polarity,
  manual base edits staying allowed, automation lanes staying active, mapped drag gestures and
  mapped range edits staying in sync without rewriting automation points, `.sd` graph mapping
  through commands and rendering, plug-in parameter listing requirement, the `MAX_MODULATIONS`
  limit, pruning and undo, stable plug-in listed bases for driven parameters and fresh bases for
  undriven ones after a preset change, report adjustment, and sample-rate reconfigure keeping
  plug-in parameter metadata. `devices_tests.rs` covers ignoring a mapped
  plug-in's echo of its live effective value, echo-history refresh while an old graph winds down,
  and expiry of remembered echoes so manual edits are kept. `rack_tests.rs` covers resting
  listings surviving syncs, the background listing probe for frozen tracks, failed probes
  reported without retry, probes drained without a player, ordered cached bounds, and frozen
  mapping/list retries propagated. `crates/model/src/modulation.rs` and
  `crates/session/tests/modulation.rs` also cover the 64-mappings-per-channel limit and
  validation. Engine fair-share tests cover constant lanes or modulated parameters leaving
  budget to a moving parameter, and the rack tests cover the offline render retrying an empty
  listing when a mapping or lane needs it.
- `crates/ui/src/detail/detail_view_tests.rs`, `device_canvas_tests.rs`, `eq_curve_tests.rs`,
  `crates/ui/tests/detail_devices.rs` and `crates/ui/src/app_tests.rs`: map click action, slot
  display, plugin target arming and live effective feedback, scrolling ring scope, baseline
  offset, high-rate decimation, live effective indicator without base mutation, clamp display,
  dot, map-mode badges for active and other LFO mappings clearing on exit, mapped-control
  inspection/unmap without remapping, dragging mapped canvas and generated-list knobs into base
  edits, mapping list and unmap popup, separate press/release vertical-slider clicks, live
  readout layout beside base values (including stacked dual-axis and short number-field
  readouts), widget-less drawn knob arcs, live EQ selection ordering, modal Escape ownership, and
  non-blocking loading/recovery dialogs leaving shortcut actions running while owning Escape.
- `crates/project-file/src/tests.rs`: version 31 round trip, bipolar default, unipolar serialization and malformed mappings.
