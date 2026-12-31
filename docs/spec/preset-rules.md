---
description: What a preset file must be to be shared with others - the rules `suhina-cli preset check` applies, and preset-rules.json, the same limits exported for the website's form
read_when: preset check, preset-rules.json, sharing a preset, submitted preset, preset form on the website, untrusted preset file, hidden characters, preset limits, maxFileBytes
type: spec
status: current
last_verified: 2026-12-30
covers:
  - crates/device-registry/src/preset_check.rs
  - crates/device-registry/src/preset_check_tests.rs
  - apps/suhina-cli/src/cmd/preset.rs
  - apps/suhina-cli/tests/preset.rs
  - docs/guide-data/preset-rules.json
---

# Rules for a shared preset

A preset someone else made is a file from a stranger. Before one becomes a stock preset or a
submission from the website goes on, it passes one check, `check_shared_preset` in the device
registry. `suhina-cli preset check` runs it, and so does the test of the stock presets, which also
renders them ([ADR 0014](../decisions/0014-stock-presets.md)). The app's own reader is more lenient
with a person's own files: it gives a missing parameter its default and passes over an unknown one.

## The command

```sh
suhina-cli preset check <file or folder>...
```

- It prints one line on standard output for each fault, `<file>: <field>: <reason>`. The field is
  `file` when the fault is in the file as a whole. After 20 faults of one file, one line says how
  many more there are.
- It exits with 0 when every file passes, 1 when one has a fault and 2 when it is used wrong: no
  file given, one that does not exist, an unknown option, or a folder with no preset in it.
- A folder is searched with the folders in it for files that end in `.preset.suhina`. Other files
  are passed over. A link is a fault, whatever it is called and also when it is given itself. A file
  given by its own path is checked whatever it is called.
- More than 20 files at once are refused, since that is the most one submission holds.
  `--no-file-limit` lifts this, for a folder of presets that are already in, such as `presets/`.

A line is safe to print and to put in a comment as plain text. It repeats at most 40 characters of
any text in the file, and writes a control or hidden character, also in the file's own name, as its
number (`\u{202e}`).

## What is refused

- **The file:** over 60,000 bytes, not UTF-8 JSON, a key given twice in one object, or nested
  deeper than a preset can be.
- **Its fields:** one a preset does not have, another format (a drum kit is told as such), an
  unknown version or device, or a role that is not the device's.
- **Instrument:** every preset of it. One can bring a sample or a fitted model of the sender's own,
  and such files are not shared yet.
- **Parameters:** one missing, one the device does not have, or a value that is not a number in the
  parameter's range. So is a value from before the device changed that Suhina now reads as another:
  the preset has to be saved again.
- **`file`:** anything but the key of a file that ships with the preset's own device,
  `builtin:<device id>/<file name>`.
- **Texts:** a missing name or author, no tag, the same tag twice, a text over its limit, and in any
  text a control or hidden character, a web address or a file's path. A slash alone is not a path,
  so the tag "mid/side" and the word "/pad" pass, and "/take.wav" does not. The name must also be
  good for a file's name on every system and have a letter from a to z or a digit, which its key is
  made of. It is not a device's own name in any letter case, since the two would look the same in a
  list; the website takes the names from the rules file's devices.

Lengths are counted in Unicode characters, with any spaces at the ends. The hidden characters are
listed by number in `HIDDEN_RANGES`, the same list as the website's, because each program's own
Unicode tables differ. It holds every character that saving a preset takes out of its texts, and
more, such as private-use ones.

The check does not look at a file's own name or its place, and does not render it. The build and
the stock presets' test do that for the files in `presets/`.

## The rules file

[`docs/guide-data/preset-rules.json`](../guide-data/preset-rules.json) gives the website the limits
and every device's id, name, role, shipped files and parameter ranges. The website reads the
committed file from `main`, as it reads the settings. Schema 1:

```json
{
  "schema": 1,
  "presetVersions": [3, 4],
  "maxFileBytes": 60000,
  "maxFiles": 20,
  "text": { "name": 64, "author": 64, "artist": 64, "description": 500, "tag": 32, "tags": 8 },
  "devices": [
    {
      "id": "example",
      "name": "Example",
      "role": "effect",
      "files": ["builtin:example/A file.wav"],
      "params": [{ "id": "mix", "min": 0, "max": 1 }]
    }
  ]
}
```

- `presetVersions` holds the versions whose values are all read as they are. An older file can hold
  values that Suhina moves to others, which the website cannot tell, so its sender saves the preset
  again. The command takes older versions too, as some stock presets have, and refuses only a value
  that would be moved.
- The EQ's `audition`, `auditionLevel` and `auditionKind` have the range 0 to 0. They are what is
  heard while a band is dragged, and Suhina never saves them.
- Instrument is listed though its presets are not shared, because no preset may have its name.

A test compares the file with the device registry, so a change to a device's parameters, name or
shipped files fails until the file is written again:

```sh
SUHINA_BLESS=1 cargo test -p suhina-device-registry the_websites_rules
```

A new preset does not change it: the file does not list the stock presets, so adding one stays
adding its file.

## Not yet

- Instrument presets, and presets that bring a sample, an amp model or a cabinet of their own.
- Drum kits and collections of presets.
