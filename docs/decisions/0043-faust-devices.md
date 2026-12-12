---
description: How a user-authored Faust DSP becomes a Suhina device - the .dsp source's path as the project artifact, a pinned faust-rs compiling in a sandboxed host, parameters from the Faust UI tree, voices for instruments, the spike's measurements, and the questions still open
read_when: Faust device, .dsp, faust-rs, user-authored DSP, text device, DSP language, Faust compiler, faust host, voice allocation, faust parameters
type: decision
status: accepted
built: yes
last_verified: 2026-12-12
covers:
  - crates/plugin-host
  - crates/session
  - crates/model
  - crates/project-file
  - crates/ui
  - crates/dsp
  - crates/device-sdk
  - third_party/faust-libraries
---

# 0043: Faust devices

- **Date:** 2026-12-10
- **Task:** Job 2 of the Faust exploration: a text device language, after the reference-render
  work in #1849

## Context

A Suhina device is either native code (a built-in, ADR 0004) or a data-only `.sd` graph of fixed
native nodes (ADR 0021). The graph is safe, versioned and opens years later, but it cannot express
everything: sample-accurate feedback inside an algorithm, tables, arbitrary state, a topology the
node set does not have. That is the gap a text DSP language fills.

Faust is the strongest candidate for it:

- it is a text language with algebraic composition, recursion, tables and delays, and it compiles
  to a bounded, non-Turing-complete program: no infinite loop, a finite cost per sample;
- its output is deterministic and its UI tree declares parameters with ranges, units and groups;
- it is open source (compiler LGPL-2.1-or-later; generated code is not covered by the compiler's
  licence; the libraries are LGPL-2.1-or-later with an output exception), and it is used widely in
  audio research and products;
- it is written well by agents, and the reference-render work in #1849 already uses it as a
  development oracle for `crates/dsp`.

faust-rs is a Rust port of the compiler with a supported Rust API (`Factory`, `Dsp`, `Param`),
an interpreter and a Cranelift JIT. It is explicitly experimental: its APIs may change and its
supported Faust subset is a living document. A spike on 2026-12-10 (faust-rs 0.9.8, commit
`10e58b7`) measured what a device would cost; the numbers are below.

AGENTS.md rule 5 decides the process model: a `.dsp` is user code and never runs in the engine.
The existing plug-in host (ADR 0006) already provides the right boundary — shared-memory audio
blocks, a deadline, crash and hang detection, restart — so a Faust device should use it, not a
second in-process runtime.

## Decision

1. **A Faust device is a `.dsp` source by its path, not a compiled blob.** The project stores the
   source's path and the parameter values; the compiled program is derived and disposable, never
   part of the project format. Editing the source is editing the device, the same way a code view
   edits it. The source's standard metadata (`name`, `author`, `version`, `license`, `copyright`,
   `description`) names the device and is shown in its source editor, together with whether it is
   an instrument or an effect.
2. **faust-rs is pinned in the workspace and runs in the existing sandboxed plug-in host.**
   `suhina-plugin-host` gains a `faust:<path>` instance kind and speaks the protocol it already
   speaks: audio blocks, parameter and note events, the transport, the deadline, and a restart
   after a crash or a hang. The engine and the UI process never load the compiler or the DSP.
3. **Compile in the host, off the audio thread.** Compilation happens when the device loads and
   when the source changes; there is no compile cache in the project. The Cranelift JIT runs
   first and the interpreter only takes a
   program the JIT refuses, because a polyphonic instrument's voices must fit the block
   ([Which backend](#which-backend-2026-12-11)). A compile error is a device state shown to the
   user, never a panic and never audio-thread work.
4. **An effect is one `Dsp`; an instrument is one `Dsp` per voice.** Faust has no MIDI, no voice
   allocation and no stealing, so the host owns them: a voice count from 1 to 32 (16 when the
   source says nothing), note-on to a free voice, else a released one, else the oldest, one
   output mix. A voice is a `Dsp` instance created at preparation; the audio thread only calls
   `compute`. A stolen voice fades out over 256 frames on its old `Dsp` while the new note starts
   on a spare, so the steal does not click.
5. **Parameters are the Faust UI tree.** Each `hslider`, `vslider`, `nentry`, `button` and
   checkbox becomes a device parameter with an id from its path, its range and step, and its
   label and group. A label that repeats in another group is shown with its group, so two
   controls of one name stay apart. Bargraphs are read-only readouts. Automation, undo, presets
   and the panel are Suhina's, not Faust's; the panel is the generated parameter list. A
   parameter change applies at its frame in the block, not only at the block boundary.
6. **Compile in the engine's sample format.** The audio path is f32, so a device is compiled in
   f32 and `compute` receives f32 buffers; this keeps the conversion scratch out of the first
   audio block. A `-double` device is allowed but pays the conversion explicitly.
7. **Never in the engine process, even though Faust output is bounded.** The rule is not only
   about hangs: a compiler or runtime bug, an allocation, a panic or a bad `compute` must cost the
   host process, not the session. The bounds Faust gives are a performance guarantee, not a
   sandbox.
8. **The `.sd` tier stays.** Faust is a third tier for DSP the graph cannot express, not a
   replacement for native devices or data-only graphs. A device does not silently change tier.
9. **The constraints come with the source.** The compiler is pinned by the application; the
   project keeps the source's path, so the same text is compiled by the app that opens it. A
   later compiler upgrade is a visible change in the app, not silent content in the project.
   Imported files and Faust libraries are part of the device's collected content where Collect
   and save copies a source; the shipped library set rides the app.

## The spike

A throwaway crate outside the workspace linked the `faust` crate by path and rendered fixed
scenarios on macOS (Apple silicon), 48 kHz, 256-frame blocks, f32 buffers, release build. Each
run compiled once, created one instance, rendered 5–10 seconds and reported the process's CPU
time relative to one core. The programs were a one-pole with two parameters, a four-comb graph, a
freeverb and eight oscillators.

| Program | Backend | Compile | Instance | CPU of one core |
|---|---|---|---|---|
| one-pole, 2 parameters | interpreter | 18 ms | 0.1 ms | 0.38 % |
| one-pole, 2 parameters | Cranelift | 7 ms | 0.0 ms | 0.04 % |
| four combs and a low-pass | interpreter | 19 ms | 0.1 ms | 1.30 % |
| four combs and a low-pass | Cranelift | 6 ms | 0.0 ms | 0.04 % |
| eight oscillators | interpreter | 22 ms | 3.8 ms | 4.39 % |
| eight oscillators | Cranelift | 35 ms | 0.3 ms | 0.21 % |
| freeverb | interpreter | 42 ms | 1.6 ms | 4.21 % |
| freeverb | Cranelift | 35 ms | 0.1 ms | 0.13 % |

Both backends produced identical peak and RMS for the one-pole, the comb graph and the reverb; the
eight-oscillator runs used different lengths, so their RMS differs. Setting a parameter costs
22–38 ns; re-initialising at a new sample rate is below 0.1 ms for these programs; building the
`faust` facade and its compiler dependencies took 2 min 23 s with two jobs.

The measurements say the interpreter is usable for a first version (single-digit percent of one
core for these graphs, with parameter changes at tens of nanoseconds) and that Cranelift is
about 9.5 to 32 times cheaper per sample at a modest compile-time cost. They do not cover a large
polyphonic instrument or many devices at once; that is the next measurement.

### Which backend (2026-12-11)

The next measurement is a user-authored eight-voice subtractive synth (`ember.dsp`: 34
parameters, two band-limited oscillators, a sub, noise, a state-variable filter, an amp ADSR and
per-note expression). The file is `crates/plugin-host/tests/data/faust-ember.dsp`; the test
`the_ember_sixteen_voice_instrument_plays` loads and plays it. Measured on the same macOS Apple
silicon machine as the spike, release build, 48 kHz, 64-frame blocks, through
`suhina-plugin-host`. With the interpreter, eight
voices took 2.45 ms for a 64-frame block, and 10.5 ms when eight note events shared the block; at
48 kHz a 64-frame block is 1.33 ms, so the host's blocks went late and the engine dropped them,
and the sound cut out as a chord filled the voices. With the Cranelift JIT, the eight voices took
93.5 µs and the whole 64-frame block through the host 0.71 ms (2.3 ms for 512 frames against a
10.7 ms block). The host compiles with the Cranelift JIT and falls back to the interpreter when
the JIT refuses a program, so the JIT's moving lowering subset cannot make a device unloadable.
Both backends run in the same `suhina-plugin-host` process; the JIT compiles Faust's own lowering,
not arbitrary code, and the sandbox boundary is unchanged.

Two gaps the spike found shaped the implementation, and one is still open:

- the supported `faust` API returns only a one-line compile error, while the typed diagnostics
  with machine-applicable fixes exist in the C API (`ffi-common`); an agent-facing device would
  show the latter in the editor, which is still open;
- `import("stdfaust.lib")` fails unless `CompileOptions::import_dirs` points at a library set;
  Suhina ships a pinned, licensed set and still searches `FAUST_LIB` (the library set above);
- `Dsp::set_param_value` takes `&mut self`, so a parameter change cannot be written from the
  control thread while the audio thread computes. The host stores values in atomics and applies
  them at the change's frame in the block.

## Still open

- **Diagnostics.** Upstream a typed error in the `faust` crate, or have the host call the C API's
  diagnostics entry points; the UI would show source ranges and fixes, not a summary.
- **The panel.** The generated parameter list ships; a panel from the UI tree's groups and
  metadata, and whether the source can carry Suhina-specific layout hints, remains open.
- **Compiler upgrades.** The compiler is pinned per application. Whether a project should pin
  the version that made its sound is a support question for a later format version.

## Consequences

- faust-rs becomes a workspace dependency (LGPL-2.1-or-later, allowed by rule 10) with its
  compiler, interpreter and Cranelift dependencies; it needs `cargo deny check` and a licence
  record. Its experimental status is a real risk: an upstream API change is a Suhina change.
- The workspace grows in build time and binary size, and a second host process needs the same
  scan, restart, deadline and state treatment the plug-in host already has.
- The host must sanitize what it sends back: a Faust program can produce NaN, infinity or a very
  loud signal. The engine's guard rules do not cover a foreign process's output, so the host
  clamps non-finite samples and reports a peak, like a plug-in.
- A `.dsp` is text, so agents can write and edit devices and the UI can show a diff. The same
  property makes a shared device executable content: it runs in the sandbox, with the same
  permissions and collect rules as an extension.
- The first implementation runs in the existing plug-in host (#1852), so it shares the host's
  round trip, deadline, restart and state handling; a separate host stays possible if the
  compiler's memory or build shape demands one.
- The reference renders from #1849 give the built-in blocks a second implementation; the same
  idea can check the example devices that ship with the feature.
