---
description: Instrument preset version 2 preserves the accepted modal model and one verified referenced or collected source
read_when: Instrument save preset, collected preset, preset v2, source hash, modal profile state, fitted model set in a preset, model revision
type: spec
status: draft
last_verified: 2026-12-28
covers:
  - crates/device-registry/
  - crates/session/src/devices.rs
  - crates/session/src/files.rs
  - crates/session/src/relink.rs
  - crates/model/src/lib.rs
  - crates/model/src/instrument_source.rs
  - crates/media/src/verified_source.rs
  - crates/session/src/instrument_presets.rs
  - crates/automation/src/confine.rs
  - crates/ui/src/interaction/menus.rs
---

# Instrument presets

## Document and limits

Instrument writes the existing `suhina-preset` JSON format, version 2, with its stable
`instrument` device id, role, name and parameter values. A required `instrument` object holds
an optional `profile` array of the canonical modal codec's bytes, an optional `sample`:
`scope` (`library` or `preset`), `path`, `sha256` (64 lowercase hexadecimal characters), and
`bytes` (1 through 128 MiB), and an optional `model`: `path`, `sha256` and `bytes` (1 through
4 MiB) of a fitted model set. A first version-2 preset without the `model` field has none; any
other field is an error. Profile bytes must decode through the one shared modal-profile codec.
The model state and `model_revision` agree: neither a profile nor a model for the default modal
body (revision 1, or 3 with its bar and tine bodies, which a new Instrument has), a profile for
revision 2, a fitted model set for revision 4; a profile and a model at once is an error. A
missing required field, unknown version, malformed payload or unsupported revision is an error,
never a default-model substitution.

A fitted model set (recordings with their attacks) is far larger than the document, so it is a
file of the preset's assets, `<preset-name>.assets/<sha256>/fitted-model.bin`, the set's
canonical bytes, always relative to the preset's folder.

The entire document is at most 64 KiB and carries at most one source. Paths use `/`, are at
most 1024 bytes, and contain only normal portable components: no empty, dot, parent, absolute,
drive, UNC, device, control-character or backslash form. Collected filenames retain the owner's
name. Existing version-1 preset and NAM file-reference semantics are unchanged.

## Save and collect

`device.savePreset {track, device, name, collect?}` saves into the library's
`Presets/instrument/User/`. A project whose device names a source in a preset's `.assets` folder
from before the `User` folder still finds it there ([ADR 0036](../decisions/0036-library-and-shipped-content.md)
› Amendment: the preset folders Suhina and User). `collect` defaults to false. A referenced Instrument preset requires the actually
loaded source to be inside the library; an outside source must be explicitly collected.
Collection stores the source below `<preset-name>.assets/<sha256>/<original-name>` beside the
preset and writes a `preset`-relative reference. It copies the encoded source, not decoded PCM.

A fitted model set is written to the preset's assets whether or not the source is collected,
after it decodes through the shared model-set codec. Hash the bounded source and verify its
current identity. Publish each complete asset before the preset, then publish the preset
through the shared atomic writer. An existing matching
asset is reused; a conflicting asset is not overwritten. A failed save leaves an older preset
whole. Unreferenced completed assets after an interrupted save are harmless and are not removed
by deleting unrelated files. Saving does not alter the loaded instrument or its undo history.

## Load, missing files and explicit replacement

`device.add {preset}` and `track.add {preset}` use the same prepared Instrument state and the
normal project edit/undo path, including grouped insertion. Validate the entire preset first.
Resolve inside the specified root without following a link outside it, check encoded length
and digest before decoding, and prepare source audio before project mutation. A prepared source
has at least two frames of finite PCM, matching explicit Instrument sample loading. Corruption,
unsupported revisions or invalid paths change neither the target nor its history.

A genuinely missing source remains recorded, is reported in the command result and appears in
the ordinary missing-files workflow. It does not silently select another source. The accepted
modal profile is independent of that reference. A fitted model is the preset's sound, not a
file of the project: it is read below the preset's folder without following a link out of it,
its length and digest are checked and it is decoded before the project changes, and a model
that is missing, changed or malformed refuses the preset. A located replacement for a hashed missing
source must match its identity. An intentional new source uses `device.loadSample`, which
replaces the old source identity in the same undoable edit. If the same filesystem path is
already decoded as different audio, loading refuses it; choose a new filename or reopen the
project before selecting its new bytes. Other devices never have their cached source replaced
implicitly.

Project save/reopen, collection and path rebasing preserve both the profile and source identity.
Audio preparation, file reads, hashing and copying never happen on the audio callback.
Existing caller file-access policies and the agent-origin restriction on `device.savePreset`
remain in effect; recording a digest does not authorize a file read.

For agent-originated preset loads, the existing automation read-root guard checks a collected
source's and a fitted model's canonical paths in addition to the preset. A library-scoped Instrument source is refused
with an instruction to use a collected preset inside the read root: the current guard cannot
prove the session's library root is authorized. Profile-only presets remain usable. Desktop and
CLI loads retain their library-relative semantics. Missing collected sources can be retained by
desktop/CLI; an agent's read-root validation requires an existing source. This does not change
NAM's existing policy. Preset saves remain forbidden to agent callers by the existing command
policy, including batched execution.

The Instrument device menu has **Save as preset…** for references and **Save collected preset…**
for a portable folder. Both use the same entered name and dispatch `device.savePreset`; the
second sets `collect: true`. Move the preset file together with its sibling `.assets` folder.

## Verification

CI covers codec round trips and malformed fields; unknown model versions; v1 and NAM behavior;
saving and reloading a new Instrument and a bar body at revision 3, and a fitted model set that
moves with its preset folder and is refused when its file changed or is gone;
source hash mismatch, traversal and oversize refusal; save failures; missing-source and matching
relink; one-step add undo/redo; and matching renders after relocating a collected preset folder
into a clean project. Verification never re-runs fitting.

## Not yet

This slice does not implement archive transport, multi-sample maps, future family schemas,
expression-profile packaging, automatic provenance acquisition or plug-in resource state.
Those remain in #1620, #1623 and #931. The canonical model payload comes from the coordinated
modal-profile implementation, not a private preset-only model.
