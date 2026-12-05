---
description: Host AUv2 and AUv3 plug-ins on macOS out of process, with objc2-audio-toolbox directly instead of a third-party hosting crate
read_when: Audio Unit, AU, AUv2, AUv3, AudioToolbox, objc2-audio-toolbox, rack, coreaudio-rs, AU hosting, AU scanning, AU editor, AUv3 async
type: decision
status: accepted
built: partly
last_verified: 2026-12-04
covers:
  - crates/plugin-host/src/lib.rs
  - crates/plugin-host/src/hosted.rs
  - crates/plugin-host/src/au.rs
  - crates/plugin-host/src/au3.rs
  - crates/plugin-host/Cargo.toml
  - crates/plugins/src/scan.rs
  - crates/plugins/src/protocol.rs
  - crates/model/src/lib.rs
  - crates/session/src/plugins.rs
  - crates/ui/src/settings/plugin_manager.rs
  - docs/spec/plugin-hosting.md
  - docs/spec/plugin-manager.md
---

# 0041: Audio Unit hosting

- **Date:** 2026-12-04
- **Issues:** [#1075](https://github.com/suhina-daw/suhina-daw/issues/1075) (prototype and
  decision), [#1806](https://github.com/suhina-daw/suhina-daw/issues/1806) (implementation)
- **Amends:** [ADR 0006](0006-plug-in-hosting.md) › 7 and its open Audio Unit item

## Context

Suhina hosts CLAP, VST2 and VST3 plug-ins out of process ([ADR 0006](0006-plug-in-hosting.md)).
Audio Units are the remaining macOS format: AUv2 components and AUv3 app extensions. ADR 0006
and [ADR 0016](0016-scope.md) › 4 named them as open; [#1075](https://github.com/suhina-daw/suhina-daw/issues/1075)
prototypes the risky parts before this decision's work starts.

Audio Units come with macOS: `AudioToolbox` exposes `AudioComponent` discovery, the AUv2
`AudioUnit` API and the AUv3 `AUAudioUnit` API. The public headers and documentation are the
clean-room source; no third-party SDK, header copy or reverse engineering is needed. The
requirements are the same as for the other formats: out-of-process loading, planar audio, main
ports and buses, notes and controllers, stable parameters and display text, state, latency for
PDC, editors in the host's window, scanning in the plug-in manager, and crash/hang isolation.

**What was checked (2026-12-04):**

- **`rack` 0.4.8** (MIT OR Apache-2.0) has AUv2/AUv3 scanning, loading, processing, parameters,
  MIDI, presets, state and GUI. It is not a fit as the shipping host: it has no latency API, its
  parameter info has no display text, steps, list or stable `AudioUnitParameterID`, its AUv3 GUI
  asks a second `AUAudioUnit` instance for the view controller rather than the instance that
  renders audio, it calls `AudioComponentInstanceNew` without a `RequiresAsyncInstantiation`
  path, it sets element 0 only (no sidechains or further buses), it reports every AU's path as
  `<system>`, and its build script clones the VST3 SDK from GitHub on a clean build. Fixing those
  would mean maintaining a fork.
- **`coreaudio-rs` 0.14.2** (MIT/Apache-2.0) is a friendly wrapper for Apple's built-in audio
  units, not a third-party AU host: `AudioUnit::new` hardcodes `kAudioUnitManufacturer_Apple`
  and only knows Apple's own subtypes, with no public constructor from an arbitrary
  `AudioComponentDescription`, and it has no AUv3 view-controller path.
- **`objc2-audio-toolbox` 0.3.2** (MIT OR Apache-2.0 OR Zlib) exposes the `AudioComponent`,
  `AudioUnit` and `AUAudioUnit` APIs. It is already in the dependency tree through cpal, is from
  crates.io, and needs no C/C++ build. Apple's frameworks stay the only native code.

## Decision

1. **Host Audio Units on macOS only, out of process.** AUv2 and AUv3 use the same process,
   shared-memory, deadline, state, editor and restart rules as CLAP, VST2 and VST3 (ADR 0006).
   The format is `PluginFormat::Au`; there is no in-process path.
2. **Use `objc2-audio-toolbox` directly in `crates/plugin-host`.** `rack` is not a dependency.
   `coreaudio-rs` is not the host; it remains an audio-I/O helper. The AU module gives AUv2 and
   AUv3 their own code paths so each uses its own API rather than forcing one through the other.
3. **AUv2 path.** `AudioComponentFindNext` and `AudioComponentInstanceNew`; planar 32-bit float
   stream format; `kAudioUnitProperty_SetRenderCallback` and `AudioUnitRender`; parameters
   through `AudioUnitGet/SetParameter` and `kAudioUnitProperty_ParameterInfo`; state through
   `kAudioUnitProperty_ClassInfo`; editors through `kAudioUnitProperty_CocoaUI`; transport,
   tempo, beat, bar and loop through `kAudioUnitProperty_HostCallbacks`; parameter changes the
   unit makes itself through an `AUListener`; latency changes through that property's listener.
   Lifecycle calls are serialized on the host's main/control thread, as Apple's framework
   requires.
4. **AUv3 path.** Instantiate with `AUAudioUnit`'s asynchronous instantiation, including a
   component flagged `RequiresAsyncInstantiation`; render through the audio unit's render block;
   parameters through its parameter tree; state through `fullState`; editor through
   `requestViewController`. Audio and editor use the same instance, never a second one.
5. **Identity and scanning.** A unit is identified by its component type/subtype/manufacturer
   triple. Discovery goes through the `AudioComponent` registry, which is the only way to see
   AUv3 extensions inside app bundles; the standard AUv2 folders are not walked for them. The
   standard AUv2 Component folders (`~/Library/Audio/Plug-Ins/Components`,
   `/Library/Audio/Plug-Ins/Components` and `/System/Library/Components`) are listed with the
   **AU** format, and their switches turn registry discovery on and off; an added folder marked
   **AU** does the same, and no AU folder is walked. The plug-in manager gets the AU format and a
   per-component **Scan again**. A unit's install file and architecture are shown where the
   registry gives them. A unit built only for another processor is *Wrong architecture* and is
   never loaded; this decision adds no Rosetta host.
6. **Audio, parameters and state.** Every input bus is filled: the main one by the existing
   channel rule, auxiliary ones by the link's key channels. Every output bus is rendered, and
   the main one reaches the link. MIDI events keep their frame offsets and reach instruments and
   music effects. Parameters keep their stable `AudioUnitParameterID`, names, ranges,
   defaults, display text and flags, and automate like the other formats; a parameter the unit
   changes itself, as its editor does, is reported back to the session. State is opaque bytes
   in `Device::state`; a missing AU keeps its device and relinks by component triple or name.
   Latency comes from `kAudioUnitProperty_Latency` into PDC; a unit that reports a change through
   the API is restarted as the other formats are.
7. **Editors.** AUv2's Cocoa view and AUv3's view controller attach to the host's editor window;
   the host's AppKit pump serves their events. A unit without its own view gets no generic
   substitute from the host.
8. **License and `unsafe`.** Only Apple's public frameworks and `objc2-audio-toolbox`
   (MIT/Apache-2.0/Zlib) are involved; no third-party SDK is fetched or vendored. `unsafe` stays
   in `crates/plugin-host`, in small blocks with `// SAFETY:` comments, behind the safe AU
   module the rest of the host uses.
9. **The dependency decision is part of this ADR.** `rack` may be used in a throwaway prototype
   under #1075, but not in a shipped build. A later change to use a hosting crate needs a new ADR
   or an amendment that answers the gaps above and the dependency rules in
   [CONTRIBUTING.md](../../CONTRIBUTING.md).

## Consequences

- There is more AU code to write than `rack` would need: two API paths, the parameter mapping,
  the scan and the editor bridge. In return, Suhina keeps latency, stable parameter ids, buses,
  AUv3 async instantiation and an editor tied to the audio instance.
- AUv3 extensions that macOS runs out of process add a second process boundary. #1075's prototype
  measures the round trip; if it misses the block deadline, the fallback is the same
  input-or-silence rule as for every other plug-in.
- The plug-in manager's file-based view gains a component identity that may have no single
  install file; its spec and UI need that case when the work lands.
- `coreaudio-rs` stays in the audio output path only. A future use as a helper inside the AU
  module is allowed if it does not hide the `AudioComponentDescription` or the AUv3 object.
- A unit that needs Rosetta stays *Wrong architecture* for now; adding an x86 host is a separate
  decision, as ADR 0006 › 11 says for other architectures.

## Alternatives

- **`rack` as the host.** Rejected: the missing latency, stable parameter ids, same-instance
  AUv3 editor, async instantiation, buses, manager paths and the build-time VST3 SDK fetch are
  not small gaps; each would need a patch or a fork.
- **`coreaudio-rs` as the host.** Rejected: it cannot instantiate an arbitrary third-party
  `AudioComponentDescription`; it wraps Apple's built-in units.
- **An in-process AU host.** Rejected by ADR 0006: a crashing or hanging unit would take Suhina
  with it.
- **AUv2 only.** Rejected: AUv3 is the current extension model and AU-only products ship as
  AUv3; both are in this decision.
- **A Rosetta host for x86-only units.** Not now; it adds a second host architecture and its own
  testing. Such units are listed as wrong architecture.

## Sources

- Apple, Audio Unit hosting guide and AudioToolbox reference:
  <https://developer.apple.com/documentation/audiotoolbox>
- Apple, `AudioComponent` and `AudioComponentInstantiate`:
  <https://developer.apple.com/documentation/audiotoolbox/audiocomponent>
- Apple, `AUAudioUnit`: <https://developer.apple.com/documentation/audiotoolbox/auaudiounit>
- `objc2-audio-toolbox`: <https://crates.io/crates/objc2-audio-toolbox>
- `rack` and its AU sources: <https://github.com/sinkingsugar/rack>,
  <https://github.com/sinkingsugar/rack/blob/main/rack-sys/src/au_instance.cpp>,
  <https://github.com/sinkingsugar/rack/blob/main/rack-sys/src/au_gui.mm>,
  <https://github.com/sinkingsugar/rack/blob/main/build.rs>
- `coreaudio-rs`: <https://github.com/RustAudio/coreaudio-rs>
- [ADR 0006](0006-plug-in-hosting.md), [ADR 0016](0016-scope.md)
