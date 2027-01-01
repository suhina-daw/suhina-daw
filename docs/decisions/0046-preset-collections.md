---
description: Preset collections as small files that point at presets, and an exported collection as a zip of plain preset files
read_when: preset collection, .collection.suhina, .collection.zip, export presets, import presets, share presets, Presets/Collections, Presets/Imported, preset held by a device
type: decision
status: proposed
built: partly
last_verified: 2026-12-30
covers:
  - crates/session/src/presets.rs
  - crates/session/src/collections.rs
  - crates/session/src/preset_export.rs
---

# 0046: Preset collections and their export

- **Date:** 2026-12-30
- **Issue:** part of [#2031](https://github.com/suhina-daw/suhina-daw/issues/2031), points 3 and 4

## Context

A person wants to gather presets of several devices under one name, give them to someone else as one
file, and offer them to Suhina's collection. Presets live in the library in a folder for each
device ([ADR 0036](0036-library-and-shipped-content.md)), in one JSON format
([ADR 0014](0014-stock-presets.md)). A file from outside is not to be trusted: it can be too big,
name places outside its folder, or not be a preset at all. The website's form takes preset files as
plain JSON. How all of this behaves is [the spec](../spec/presets.md).

## Decision

1. **A collection points at its presets; it does not hold them.** It is one JSON file,
   `Presets/Collections/<name>.collection.suhina`, so a preset is in one place only, may be in
   several collections, and an edit to it is seen in each. Each entry gives the preset's place below
   `Presets/` with forward slashes, and its name and device, so that one which has gone missing can
   still be shown:

   ```json
   {
     "format": "suhina-preset-collection",
     "version": 1,
     "name": "Night Drive",
     "author": "Aino",
     "artist": "Kivi",
     "description": "Slow basses and wide pads.",
     "presets": [
       { "preset": "eq/User/Low Lift.eq.preset.suhina", "name": "Low Lift", "device": "eq" }
     ]
   }
   ```

   An entry whose place is absolute, has `..` or leads out of `Presets/` makes the file unreadable.
2. **An exported collection is a zip of plain files:** `<name>.collection.zip`, with the collection
   file and every preset file at its root, and nothing else. When a preset lacks an author, the
   exported copy takes the collection's author if present. All other preset files keep their
   original bytes. In the exported collection, each entry points to its file by name.
   Each exported preset can be used alone or submitted on the website.
3. **One preset is exported as its preset file,** with nothing round it.
4. **Import reads everything before it writes anything.** Entry count, each file's size and the
   total are capped while unpacking, by what is read and not by what the zip says. Only names
   without a folder, listed once in the collection file, are taken; any other entry refuses the
   file. Each preset passes the same checks as an exported one.
5. **Imported presets get a folder of their own,** `Presets/Imported/<name>/`, with their collection
   file beside them. They are not mixed with the person's own, and removing the folder removes all
   of it.
6. **A device remembers the preset it holds** in the project, as a `suhina/preset` extension of the
   device: the preset's place below `Presets/` (or a stock preset's key), its name, and a
   fingerprint of the sound. The fingerprint counts only values that differ from the device's
   defaults, so a parameter added to a device later does not make every preset look changed.

## Consequences

- A preset moved by hand in the file system is missing from its collections until it is put back or
  added again.
- Presets that need a file outside Suhina cannot be exported yet, as the zip holds presets only.
- The checks are the ones CI, the website and the submission queue use, so a file that exports is
  one they take.

## Alternatives

- **One JSON file with the presets inside it:** simpler to read, but its presets could not be used,
  sent or reviewed one by one without Suhina.
- **A folder per collection holding its presets:** a preset could then be in one collection only, or
  there would be copies that drift apart.
- **Comparing a device with its preset file to see whether it changed:** reads files while drawing,
  and gives no answer when the file is on another computer.
