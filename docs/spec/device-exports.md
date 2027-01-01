---
description: Native-device CLAP and VST3 export identities, host conversion, state and verification contracts
read_when: native device export, stock CLAP, stock VST3, plugin factory, export state
type: spec
status: draft
last_verified: 2027-01-01
covers:
  - crates/plugin-host/src/exports/
  - crates/plugin-host/tests/device_exports.rs
  - scripts/device_exports.py
  - scripts/test_device_exports.py
---

# Native device exports

The architecture is [ADR 0040](../decisions/0040-native-device-exports.md).
This work belongs to issues 931 and 1579.

## Status

The shared adapter and CLAP/VST3 entry points are implemented. Both factories list
parameter-only native audio devices; sample sources, external-file devices and
MIDI effects are excluded until their complete state and output contracts exist.
The adapter has stock render parity, sample-offset automation/key-input and
malformed-state tests. Windows tests load the actual CLAP file and VST3 bundle
through the sandbox host, compare all supported devices with stock rendering,
restore non-default state, send instrument notes and check reported latency.
State is saved back through each format before rendering and must match the
loaded parameter envelope exactly. Synced DSP is compared at a non-default
tempo and musical position. Bundle layout tests check both CPU architectures
on Windows, Linux and macOS without loading foreign code.
No release is yet advertised as covering every native device, resource state,
MPE, editor or supported desktop platform.

## Stable identity and parameters

A CLAP id is `org.suhina.device.<native-id>`. A numeric parameter id is the
32-bit FNV-1a hash of the UTF-8 native parameter id, masked to 31 bits; registry
validation rejects collisions within a device. Display names and ordering may
change without changing automation identity. CLAP values are plain values;
VST3 normalized values use `ParamInfo::to_normalized` and `from_normalized`.
The bowed-string devices' articulation and harmonic parameters keep their old
host-facing range (0..5 and 0..6) and their old choice labels. The adapter keeps
each parameter's host-facing plain value separately from its compact device
choice: every old step, including collapsed aliases such as Detache or Retake,
reads back as the plain or normalized value the host set, and host automation
and normalized conversions stay in the old domain.
VST3 class ids use the words `0x53554849`, `0x44535021` (processor) or
`0x4354524c` (controller), followed by two 32-bit FNV-1a hashes of the native
id with seeds `2166136261` and `0x9e3779b9`. The VST3 binding's `uid` function
provides the platform's canonical byte layout. These identities do not contain
a registry index, display name or application version.

## Audio and events

The prepared adapter accepts at most 32,768 frames per host block. It rejects
larger blocks and invalid channel lengths before touching the native device.
Events must be sorted by frame and fall within the block; equal-frame events
retain host order. Each event is applied before that frame is rendered. A beat
position advances with frame offset only while transport is playing. Devices
receive context before frame-zero notes. A separate stereo key input calls the
same `process_keyed` implementation as stock sidechains.
Invalid blocks/events silence validated output buffers and return an error
before changing parameters. VST3 parameter queues precede note events at equal
offsets; a bounded ordinal makes this order explicit without an allocating sort.
Zero-frame VST3 parameter flushes are validated before any value is applied.
A parameter change that changes the device's latency, such as Bus Compressor's Oversampling,
updates the latency reported to the host and asks the active host to restart the plug-in (CLAP
`request_restart`, VST3 `restartComponent` with `kLatencyChanged`). Non-automatable parameters
are not offered as automatable to either format.

VST3 continuous parameter queues describe linear segments in normalized space.
The implicit first point is the applied audio value at sample -1; an explicit
point at sample zero changes it immediately. After the final point the value
is held. Discrete parameters instead change only at their explicit points.
Control-point storage is bounded to 4,096 points/events, and all queues, finite
values and offsets are validated before applying state or changing DSP. State
is synchronized once per host block before deriving ramp starts, never again
inside that block. Rendering uses the shared native processor, without expanding
ramps into an event per parameter per sample.

The macOS VST3 module exports the case-sensitive `bundleEntry`, `bundleExit`
and `GetPluginFactory` entry points required by the public SDK loader.

The first CLAP note port advertises ordinary MIDI, not native per-note expression.
VST3 accepts ordinary note-on/off events. Per-note identity, channel expression,
pedal/controller mapping for VST3 and key buses in the format adapters remain
incomplete; the common adapter's stereo key path is already tested separately.

## Building and checking

`python scripts/device_exports.py build` builds the opt-in CDylib and sandbox
host, then prints a CLAP path and VST3 bundle path below Cargo's target directory.
It does not install files in system plug-in folders. `python scripts/device_exports.py
test` builds the integration test with the workspace's test profile and dependency
features. It packages the library Cargo reports for that test and runs the artifact
tests through the matching sandbox host. `cargo test -p
suhina-plugin-host --lib --features device-exports` checks the safe runtime,
state and native parity without a packaged artifact. Use a build directory
belonging to the current checkout when building parallel worktrees.
The macOS CI job also builds the MIT-licensed official VST3 SDK validator at
commit `3cdf9ca5d1f5b1b21e0a86832aa4abe55607bd96`, including its pinned
submodules, and runs it against the packaged bundle. This is an external test
tool only, not a shipped dependency. The SDK loader requires the exact module
entry symbols; the sandbox host's permissive optional-entry handling alone is
not a test of that requirement. A validator build failure is reported separately
from a plug-in validation failure.

## State

State uses a bounded binary envelope with magic `SHDV`, version 1, UTF-8 device
id and a count of stable UTF-8 parameter ids with little-endian f64 host-facing
plain values. The bowed-string articulation and harmonic values are stored as
their old host choices, which this build reads back through its host-facing
value table and maps onto the compact controls; a state written here is
therefore still read correctly by an older binary, and an older state is read
correctly here. The whole envelope is limited to 1 MiB, parameter count to
4,096 and each id to 256 bytes. Invalid lengths, duplicate ids, mismatched
devices, non-finite values, unknown versions and trailing bytes are rejected
before any live value changes. Unknown parameter ids are ignored for forward
compatibility; absent parameters retain their current values. DSP delay lines
and sounding voices are transient and are reset when the audio processor
accepts a state at a block boundary. The control thread publishes a validated
transaction to its own fixed atomic bank. The audio thread reads one bounded
snapshot, checks its generation once and defers if publication intervenes. It
never waits or allocates. The pending bank has one writer; audio-thread
automation writes a separate current-value bank. Accepted state is immediately
visible to host value/save queries, including while stopped. State is applied
before the next block's ordered automation events. After a successful CLAP
state load, the main thread requests a host parameter rescan with
`CLAP_PARAM_RESCAN_VALUES`; a rejected load sends no notification.

## Not yet

- The shared SDK editor with portable themes and assets.
- Asset-backed sample/model/impulse response state and missing-resource handling.
- Canonical per-note expression (ADR 0039), MIDI-effect output and full bus parity.
- VST3 pedal/controller mapping and continuous parameter modulation.
- Cross-platform packaged releases and all-device host round-trip CI gates.

## Sources

The public format and binding sources are recorded in ADR 0040. No proprietary
implementation, assets or binary analysis is used.

- [VST3 normalized queue segments](https://github.com/steinbergmedia/vst3_pluginterfaces/blob/4f547e8e102b47de4a8b8aaf343c73b700786372/vst/ivstparameterchanges.h).
- [VST3 macOS loader entry points](https://github.com/steinbergmedia/vst3_public_sdk/blob/586dc5e6c8012c3e4b01c79389375cbe96bdb1da/source/vst/hosting/module_mac.mm).
- [CLAP state-loading parameter notification](https://github.com/free-audio/clap/blob/a47f6badb49d948fd009998f28309cdab78979c9/include/clap/ext/params.h).
