---
description: The Double Bass bowed-string instrument powered by the Spectral FFT engine - articulation, pizzicato, harmonics, mute, bow noise, vibrato depth, sounding point, release, expression, pan, volume and optional room/finish
read_when: Double Bass, double-bass, bowed string, spectral, FFT, articulation, pizzicato, harmonics, mute, sounding point, bow noise, vibrato, release, expression, room, finish, device panel
type: spec
status: current
last_verified: 2026-12-24
covers:
  - devices/double-bass/**
---

# Double Bass

Double Bass is Suhina's built-in bowed-string double bass (`devices/double-bass`, `suhina-device-double-bass`). It is a thin
device wrapper around `suhina-strings-fft` (`crates/strings-fft`), which adapts the vendored
FFT bowed-string synth from [Viola Ex Machina](https://github.com/peastman/ViolaExMachina) by
Peter Eastman (`third_party/viola-ex-machina-synth`, LGPL-2.1-or-later). The device always uses
this Spectral engine; there is no engine selector. The original physical-model Waveguide core remains available in `crates/strings-core` as a library for future work.

## Parameters

The device exposes only the parameters the Spectral engine can use:

| Parameter | Range | Default | Meaning |
|---|---|---|---|
| Sounding Point | 8 to 70 mm | 55 mm | mapping onto the engine's bow position, from near the bridge to near the fingerboard |
| Bow Noise | 0 to 100% | 9% | seeded bow-hair noise during sliding |
| Vibrato Depth | 0 to 80 cents | 0 | vibrato amount (the mod wheel adds up to 50 cents) |
| Bow Lift / Decay | 0.02 to 1.5 s | 0.30 s | mapped onto the engine's release rate |
| Mute | toggle | off | practice mute |
| Pizzicato | toggle | off | plucks notes started while on instead of bowing them |
| Articulation | choice | Auto | Auto, Detache, Martele, Spiccato, Tremolo or Retake; Auto/Detache/Retake map to Arco, Martele to Marcato |
| Harmonic | choice | Off | Off or natural/artificial octave, twelfth or 15th; any on state enables the engine's harmonics |
| Expression CC | choice | CC11 | CC11, CC1 Mod Wheel or Aftertouch source for the engine's dynamics |
| Pan | -1 to 1 | 0 | stereo balance |
| Volume | -36 to +12 dB | 0 dB | output gain |
| Mic Blend | 0 to 100% | 35% | near/far microphone blend in the finish stage |
| Room | 0 to 100% | 25% | early/late reflection room level |
| Finish | 0 to 100% | 50% | dark-to-bright tone tilt |
| Room / Finish | toggle | off | enables the optional finish stage |

New devices added to a project receive the smart `NEW_DEVICE` Spectral defaults in
`devices/double-bass/src/params.rs` for every parameter: Sounding Point 55 mm, Bow Noise
9%, Vibrato Depth 10 cents, Bow Lift 0.30 s, Mute/Pizzicato
off, Articulation Auto, Harmonic Off, Expression CC11, Pan 0, Volume 0 dB, Mic Blend 35%, Room
28%, Finish 51% and Room / Finish on. Existing projects keep
the values stored with their device.

## Behavior

- The engine maps MIDI keys within C1–G4 (MIDI keys 24–67); notes outside that range are ignored.
- Note-on sends the note to the Spectral engine; note-off releases it. Pitch bend bends sounding
  notes within the engine's range; CC11, CC1 and channel pressure drive dynamics according to
  **Expression CC**, and CC1 also adds vibrato depth.
- The device applies **Sounding Point**, **Bow Noise**, **Vibrato Depth**, **Bow Lift / Decay**,
  **Mute**, **Articulation**/**Pizzicato** and **Harmonic** to the engine when they change.
- Output passes through the shared **Pan**, **Volume** and optional **Room / Finish** stage
  (near/far mic blend, reflections and tone tilt). The finish stage's delay storage is allocated
  in `prepare`; `reset` and parameter updates allocate nothing.
- `reset` clears the Spectral engine and finish state. CC 120 and panic reset the engine
  immediately; CC 123 and all-notes-off release every sounding note. A transport stop is treated
  as a panic boundary. FTZ/DAZ flushing runs at each process block.
- Identified-note (`NoteInstanceEvent`) note-on/off/choke events are supported as ordinary key
  events; per-note expression values are not represented by the Spectral engine and are ignored.

## Panel

The compact panel is a 408 × 140 performance page: Bow dials (Point, Noise, Bow Lift), a Vibrato
Depth dial, Output dials (Pan, Volume, Mic, Room, Finish), two compact control rows (Mute,
Pizzicato, Articulation, Harmonic; Expression CC and Room / Finish), and a green Expression value
graph showing 0 to 100% with a live bar. The expanded 428 × 204 editor lays out the same
controls with larger dials, an Expression value graph in the control row, and roomier controls. All 15 parameters are bound in both canvases and
listed in `hidden_parameters`; the panel is built in Rust by `devices/double-bass/src/panel.rs`
(`suhina_device_double_bass::layout`).

## Limits

- The Spectral engine is the only engine on this device for now; the older physical-model
  controls and profiles are not exposed.
- The upstream FFT engine uses an `mpsc` queue, allocates in `generate`, and seeds from the OS;
  it is not yet real-time safe or deterministic.
- The panel does not show an expression readout or per-note expression; only the controls above
  are exposed.

## Sources

Original Suhina device wrapper, parameter table and panel. The synthesis engine is open-source
code from Viola Ex Machina (Peter Eastman, LGPL-2.1-or-later), vendored with its licence and
provenance in `third_party/viola-ex-machina-synth/` and recorded in `NOTICE` and `ATTRIBUTION.md`.
