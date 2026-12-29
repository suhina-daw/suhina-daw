---
description: The Double Bass bowed-string instrument powered by the Spectral FFT engine - always-on simple polyphony, articulation, pizzicato, harmonics, mute, bow noise, vibrato depth, sounding point, release, expression, pan, volume and optional room/finish
read_when: Double Bass, double-bass, bowed string, spectral, FFT, polyphony, articulation, pizzicato, harmonics, mute, sounding point, bow noise, vibrato, release, expression, room, finish, device panel
type: spec
status: current
last_verified: 2026-12-28
covers:
  - devices/double-bass/**
  - crates/strings-fft/**
  - crates/strings-core/src/finish.rs
---

# Double Bass

Double Bass is Suhina's built-in bowed-string double bass (`devices/double-bass`, `suhina-device-double-bass`). It is a thin device wrapper around `suhina-strings-fft` (`crates/strings-fft`), which adapts the vendored FFT bowed-string synth from [Viola Ex Machina](https://github.com/peastman/ViolaExMachina) by Peter Eastman (`third_party/viola-ex-machina-synth`, LGPL-2.1-or-later). The device always uses this Spectral engine; there is no engine selector. Simple four-voice polyphony is always on. The instrument is labeled **Double Bass (experimental)** in Suhina. The original physical-model Waveguide core remains available in `crates/strings-core` as a library for future work.

## Parameters

The device exposes only the parameters the Spectral engine can use:

| Parameter | Range | Default | Meaning |
|---|---|---|---|
| Sounding Point | 8 to 70 mm | 55 mm | mapping onto the engine's bow position, from near the bridge to near the fingerboard |
| Bow Noise | 0 to 100% | 9% | seeded bow-hair noise during sliding |
| Vibrato Depth | 0 to 80 cents | 10 cents | peak vibrato depth in cents (the mod wheel adds up to 50 cents, capped at 130) |
| Bow Lift / Decay | 0.02 to 0.23 s | 0.23 s | release time after note-off |
| Mute | toggle | off | practice mute |
| Pizzicato | toggle | off | plucks notes started while on instead of bowing them |
| Articulation | choice | Arco | Arco, Martele, Spiccato or Tremolo; Pizzicato overrides the stroke for notes started while it is on |
| Harmonic | toggle | off | enables the engine's harmonic filter, emphasizing every fourth partial |
| Expression CC | choice | CC11 | CC11, CC1 Mod Wheel or Aftertouch source for the engine's dynamics |
| Pan | -1 to 1 | 0 | stereo balance |
| Volume | -36 to +12 dB | 0 dB | output gain |
| Mic Blend | 0 to 100% | 35% | near/far microphone blend in the finish stage |
| Room | 0 to 100% | 28% | early/late reflection room level |
| Finish | 0 to 100% | 51% | dark-to-bright tone tilt |
| Room / Finish | toggle | on | enables the optional finish stage |

New devices start with these defaults (`NEW_DEVICE` in `devices/double-bass/src/params.rs`); existing projects keep the values stored with their device. Projects before version 33, device presets before version 3 and drum kit presets before version 2 move the old articulation and harmonic choices onto these controls by what they played: Auto, Detache and Retake become Arco, and any harmonic interval becomes Harmonic on; a device group macro mapping saved with them stays on the old choice scale (`legacy_controls: true`).

## Behavior

- The engine maps MIDI keys within C1–G4 (MIDI keys 24–67); notes outside that range are ignored.
- Always-on simple polyphony: up to four notes sound at once. A new note takes an idle or releasing voice; when all four are held, further note-ons are ignored until one releases.
- Note-on sends the note to the Spectral engine; note-off releases it. Pitch bend moves sounding notes within ±2 semitones; CC11, CC1 and channel pressure drive dynamics according to **Expression CC**, and CC1 also adds up to 50 cents of vibrato depth.
- **Bow Lift / Decay** maps monotonically to the engine's release time (the control range matches the engine's ~0.021–0.229 s release range); larger values give longer release tails. Pizzicato and Spiccato decay naturally and ignore note-off.
- The device applies **Sounding Point**, **Bow Noise**, **Vibrato Depth**, **Bow Lift / Decay**, **Mute**, **Articulation**/**Pizzicato** and **Harmonic** to the engine when they change.
- Output passes through the shared **Pan**, **Volume** and optional **Room / Finish** stage (near/far mic blend, reflections and tone tilt). **Mic Blend** and **Room** use a square-root taper so the stage's moderate defaults make a clear audible difference when switched in. All audio-path storage and FFT plans are prepared when the device is built or prepared; `process`, events, parameter updates and `reset` allocate nothing.
- `reset` clears the Spectral engine, polyphonic voices, tails and finish state synchronously, before the next sample. CC 120 and panic reset the engine immediately; CC 123 and all-notes-off release every sounding note. A transport stop is treated as a panic boundary. FTZ/DAZ flushing is applied at each process block.
- Identified-note (`NoteInstanceEvent`) note-on/off/choke events are supported as ordinary key events; per-note expression values are not represented by the Spectral engine and are ignored.

## Panel

The compact panel is a performance page: Bow dials (Point, Noise, Bow Lift), a Vibrato Depth dial, Output dials (Pan, Volume, Mic, Room, Finish), two compact control rows (Mute, Pizzicato, Articulation, Harmonic; Expression CC and Room / Finish), and a green Expression value graph showing 0 to 100% with a live bar. Toggle buttons (Mute, Pizzicato, Harmonic and Room / Finish) keep their names in both states and light with the accent when on. The expanded editor lays out the same controls with larger dials and the Expression value graph in the control row. All 15 parameters are bound in both canvases and listed in `hidden_parameters`; the panel is built in Rust by `devices/double-bass/src/panel.rs` (`suhina_device_double_bass::layout`). Panel dimensions live in [components](../design/components.md).

## Limits

- The Spectral engine is the only engine on this device for now; the older physical-model controls and profiles are not exposed.
- At most four notes sound at once; the panel's Expression value graph follows the expression source, while per-note expression is ignored.
- The vendored engine's Suhina changes (allocation-free lock-free processing, deterministic seeds, synchronous reset and bounded voice tails) are recorded in `third_party/viola-ex-machina-synth/VENDORED.md`.

## Sources

Original Suhina device wrapper, parameter table and panel. The synthesis engine is open-source code from Viola Ex Machina by Peter Eastman, LGPL-2.1-or-later, at commit `5ddfdaae519b062b5be6d9be662f16e388961e30`; it is vendored under `third_party/viola-ex-machina-synth/` with its license and provenance in `VENDORED.md`, `NOTICE` and `ATTRIBUTION.md`.
