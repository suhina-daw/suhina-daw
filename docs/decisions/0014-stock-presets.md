---
description: Presets for built-in and SDK-authored devices - where stock presets live, their licence (CC0), contribution rules and the shared format
read_when: preset, preset author, artist name, preset description, preset tags, preset version 4, stock preset, preset submission, web form, factory preset, preset contribution, CC0, presets folder, preset format, preset licence, DX7 bank, .sd preset
type: decision
status: accepted
built: partly
last_verified: 2026-12-28
covers:
  - presets/**
  - .github/workflows/preset-submission.yml
  - scripts/preset_submission.py
  - scripts/test_preset_submission.py
  - .github/PULL_REQUEST_TEMPLATE/preset.md
  - .github/ISSUE_TEMPLATE/5-preset.yml
  - crates/device-registry/build.rs
  - crates/device-registry/src/lib.rs
  - crates/device-registry/src/preset_details.rs
  - crates/device-registry/src/stock_files.rs
  - crates/device-registry/src/stock_preset_tests.rs
---

# 0014: Presets for devices

- **Date:** 2026-10-16

## Context

Built-in effects and instruments ([ADR 0004](0004-built-in-devices.md)) and SDK-authored `.sd`
devices need starting points: presets that ship with Suhina and presets users save themselves.
The only preset Suhina reads today is a DX7 voice for the FM synth
(`device-registry::preset`). The shared preset loader and user preset saving are not implemented.

Presets are data, not code: a device id and parameter values, a name and a few tags. Whether a
contributor made a preset themselves cannot be checked, any more than for code. A plain list of
parameter values has thin protection, if any; what can carry rights is a whole bank, its names
and descriptions, and the files themselves.

## Decision

1. **Stock presets live in this repository under `presets/<device id>/`**, one file per preset,
   so a device and its presets can change in one pull request and be tested by the same checks.
   User-saved presets use the same format in the library's folder ([ADR 0036](0036-library-and-shipped-content.md)). The files can move to a
   repository of their own later without changing the format.
2. **Licence: CC0-1.0.** Everything under `presets/` is dedicated to the public domain, so music
   and presets people make from them carry no conditions. GPL fits data like this badly.
   `presets/README.md` says so and every pull request that adds a preset agrees to it.
3. **What a contribution needs:**
   - the contributor's sign-off ([DCO](../../CONTRIBUTING.md#developer-certificate-of-origin)),
     which states they have the right to submit it under CC0;
   - names, tags and descriptions that do not name or imitate commercial products or their
     presets ("warm bass", not "<product> bass");
   - no banks or files from commercial products, for example the factory voice banks of a
     hardware synthesizer, even when Suhina can read their format;
   - parameter values inside each parameter's range, with every declared parameter given.

   There is no clean-room review for presets: making a sound is not reimplementing a product. If
   a report says a preset infringes, [`IP.md`](../../IP.md) applies like for code.
4. **Format:** one versioned JSON format (at most 64 KiB) applies to built-in and `.sd` devices.
   It stores a device id, role (`effect`, `midi_effect` or `instrument`) and plain values keyed by
   stable parameter ids. For an `.sd` device, `device` is the graph's stable device id and
   `device_version` is its revision; the preset does not contain or replace the `.sd` graph. Only
   declared graph parameters are preset values; graph nodes and their internal state are not
   exposed as preset controls.

   A preset applies only to an existing device with the same id and role. For `.sd` devices, the
   target must also have a revision equal to or newer than `device_version`. Applying an older
   `.sd` preset uses the graph's declared parameter-id migrations from that revision. If there is
   no migration, loading is refused. Unknown parameter ids are ignored and newly added parameters
   take their defaults. Presets do not create a device on an empty track; resolving or installing
   the `.sd` graph is a separate feature.

   ```json
   {
     "format": "suhina-preset",
     "version": 1,
     "device": "org.example.filter",
     "role": "effect",
     "device_version": 2,
     "name": "Soft filter",
     "author": "github-handle",
     "tags": ["gentle", "filter"],
     "file": "Sounds/NAM/Cabinets/Mine.wav",
     "params": { "cutoff": 1800.0, "resonance": 0.7 }
   }
   ```

   `device_version` is required for `.sd` presets and omitted for built-in devices. Readers check
   known parameter ids and ranges; submitted presets include every parameter declared by their
   device revision. Missing values use the target parameter's default so a preset remains usable
   when a device adds parameters.

5. **Tests:** every preset file is read and checked against the device's parameter descriptions
   (known parameter ids, values in range). Loading a built-in preset with `device.add {preset}`
   gives the same values; applying an `.sd` preset to a matching existing device gives its migrated
   parameter values. Every stock preset is rendered too, and must be heard and stay under full
   scale ([Amendment: a stock preset is only a file](#amendment-a-stock-preset-is-only-a-file-2026-12-30)).

## Amendment: established style names (2026-10-29)

A name that several products use for a style of sound, and that no one holds as a mark for audio
software, is a style name rather than an imitation of a product, as "Opto" or "Vari-mu" name a kind
of compressor. Such a name may be a preset's or a quick preset's name. "OTT" (heavy upward and
downward compression on three bands) is one: other multiband compressors offer an "OTT" quick
setting, the name was checked in TMView on 2026-10-28 and is held by no one for audio software,
and it is not Suhina's branding. The preset's values are still Suhina's own, and a style name is
never a product's or a device's name.

## Amendment: a preset's file name and the loader (2026-11-03)

A preset file is named `<preset name>.<device id>.preset.suhina`, as in
`Warm FM Bass.fm-synth.preset.suhina`, following `.theme.suhina`: the name says in a folder what the
sound is and what it is for, and the file can be dropped where any preset can. The `.preset` is what
makes it one: a file is known by its name alone, so `Song.reverb.suhina` stays a project, and the
device the preset applies to is the one the file names inside. A file keeps the JSON format above.

The stock presets are built into the executable from `presets/`, so nothing beside it is needed.
`device-registry` reads them and a preset file by the same code, and they are added with
`device.add {stock}` and `track.add {stock}`, or `{preset}` for a file. A preset holds one device's
values: what a sound gets from effects after it is not in the preset. A test keeps every stock
preset naming every parameter of its device.

## Amendment: a preset may name a file (2026-11-08)

A preset's format gains one optional field, `file`: a text, the file the preset's device runs,
left out when the device runs none ([ADR 0036](0036-library-and-shipped-content.md) › 5). It is
what `device.setNamFile` set on the device the preset was saved from: a shipped file's key
(`builtin:<device id>/<file name>`) or the file's library-relative path ([ADR 0036](0036-library-and-shipped-content.md)
› 4). Presets are the format people share, so an absolute, a UNC or a `..`-carrying text is
refused at the read and the write (2026-11-10, the starter pack's review): a device added from
a preset must not read another machine's — or another share's — file the moment the preset
lands, and a preset saved from a device that runs a file outside the library is refused until
the file is brought in. A preset of a device that runs no file names none, and a file that is
another device's shipped key is refused at the read and the write. Adding a preset that names a
file loads it — a stock preset's from the pack, a user's from their file — and when the user's
file is not there, the device is still added without one and the answer says so.
`device.savePreset` writes the field from the device's state; the names of a preset and its
file's own page say what a preset may carry, the commands and the library's folders are
[ADR 0036](0036-library-and-shipped-content.md)'s.

## Consequences

- `.github/PULL_REQUEST_TEMPLATE/preset.md` and the *Preset contribution* issue form ask for the
  points in 3; [`CONTRIBUTING.md`](../../CONTRIBUTING.md) links them.
- The browser lists the stock presets under *Stock presets*, in All and Presets.

## Not decided yet

- `.sd` preset application to an existing device.
- Where the user's own presets save is [ADR 0036](0036-library-and-shipped-content.md)'s:
  the library's `Presets/<device>/User/`, which `device.savePreset` writes.
- CLAP preset discovery and VST3 presets for plug-ins.

## Amendment: preset version 2 (2026-11-29)

A preset file is written as version 2 from the built-in EQ's cut slopes on (#1745), and a reader
takes versions 1 and 2. Only the EQ's values differ between them: its cuts were four types of
fixed steepness, and an EQ preset of version 1 holds those types, which the reader moves onto
the types as they are now and the cuts' `Slope` (`docs/spec/eq.md` › Projects saved before the cut
slopes). Every other device's preset reads the same in either version; the stock presets of
version 1 stay as they are.

## Amendment: preset version 3 (2026-12-28)

A preset file is written as version 3 from the bowed-string devices' compact articulation and
harmonic controls on, and a reader takes versions 1 to 3. A Violin, Viola, Cello or Double Bass
preset before version 3 holds the old articulation and harmonic choices, which the reader moves
onto the compact controls by what each choice played (`docs/spec/violin.md` › Parameters). Every
other device's preset reads the same in either version; the stock presets of version 1 stay as
they are.

## Amendment: a stock preset is only a file (2026-12-30)

Adding a stock preset is adding its file to `presets/<device id>/`: no line of code, no test and no
list in a document (#2031). `crates/device-registry/build.rs` finds the files, sorts them by key and
builds them in, so every system builds the same list; Cargo runs it again when anything in
`presets/` changes.

- **The key comes from the file's name:** the device id, a slash, and the preset's name in lower
  case with one hyphen for each run of characters other than a to z and the digits, none at the
  ends (`Mid-Side Widening.eq.preset.suhina` is `eq/mid-side-widening`). Pins and recent items keep
  the key, so a preset that has shipped keeps its file's name. The presets listed by hand until now
  have the same keys.
- **A file that cannot be a stock preset fails the build**, which names it: one outside its device's
  folder or not named `<preset name>.<device id>.preset.suhina`, one whose name gives no key, and
  two that give the same key. Hidden files are passed over.
- **What a file holds is checked by the registry's tests**
  (`crates/device-registry/src/stock_preset_tests.rs`), the same for every preset of every device,
  and reported by file and field: it reads, its device is the folder's and its name the file's, it
  passes the check every shared preset passes ([preset rules](../spec/preset-rules.md)), and its
  render is heard (a peak over -50 dBFS) and stays under full scale. An effect gets four seconds of
  noise and a low tone at -13 dBFS, an instrument a held middle C, and a MIDI effect every key, of
  which it must play at least one.
- **A golden render of a preset is optional.** The EQ's first eight keep theirs, which guard its
  sound against an unmeant change; a new preset needs none.

## Amendment: preset version 4, who made it and what it is for (2026-12-30)

A preset file is written as version 4 from the details on (#2031), and a reader takes versions 1
to 4. The parameters read the same as in version 3. Four optional fields describe the preset:

| Field | Holds | Limit |
|---|---|---|
| `author` | who made it | 64 characters |
| `artist` | a name shown in the author's place | 64 characters |
| `description` | what it is for and what to play through it, on one line | 500 characters |
| `tags` | words to find it by | 8 tags of 32 characters |

The preset's `name` is at most 64 characters too. A character is a Unicode character, not a byte.
A field that is empty is left out of the file.

- **The writer is strict, the reader is not.** `device.savePreset` and `device.setPresetDetails`
  refuse a text over its limit and say which. A reader cuts such a text to its limit instead: a
  preset is never refused for its words. Control characters, and characters that show nothing or
  turn the text's direction, are taken out on both sides.
- **Every version's details are read.** The stock presets of versions 1 and 2 carry `author` and
  `tags` already, and keep their files as they are.
- **Saving again under the same name keeps the details** unless the save gives new ones.
- **The author is asked once.** Saving does not ask who made the preset. A preset of a new name
  gets the author the person last gave one of their presets, kept in `browser.json`; one whose
  author they last took away gets none.
- **`device.setPresetDetails`** changes the details of one of the person's own presets and
  nothing else in it. A file of an earlier version is written as version 4, with its values moved
  as a reader moves them. Stock presets are read only.
- **A drum kit preset** ([device groups](../spec/device-groups.md) › Presets) has the same four
  fields with the same limits. Its format had `author` and `tags` from the start, so its version
  stays.

`library.search` finds a preset by these texts, `library.info` gives them, and the browser shows
them for the selected preset.

## Amendment: presets sent through the website (2026-12-30)

A preset sent through the form on suhina.org waits for a maintainer's approval on the project's
admin site. An approved submission becomes a pull request with only its files, which CI checks like
any other (#2031). The admin site's App gets no access to code for this: it writes an issue, and
[`preset-submission.yml`](../../.github/workflows/preset-submission.yml) makes the pull request as
`suhina-bot`.

- **The issue:** the App opens it with the label `from-web-form` and the line
  `<!-- preset-submission: N -->` in its text, N being the number of presets, 1 to 20. It adds one
  comment for each preset: the file's name in backticks on the first line, then one `json` code
  block with the file as it is. It adds the label `presets` last, which starts the workflow. The
  label says the comments are there, and the number shows if one is missing.
- **Who wrote it** is checked by the App's user id. Other people's comments are passed over, and a
  comment of the App's that was edited is refused, since anyone with write access can edit it.
- **The path** is made from the device and the name in the file, once both are checked, not from the
  comment's first line. A name whose key a stock preset has, or another one in the submission, is
  refused.
- **The checker** ([`suhina-cli preset check`](../spec/preset-rules.md)) runs in a job without secrets. The job that has the
  App's key gets only the files that passed, and tries their paths again.
- **All or nothing:** one faulty preset refuses the submission. The workflow says why in the issue
  and opens nothing. A corrected preset is a new submission.
- **One pull request for an issue:** the branch is `feature/preset-submission-<issue>`. A run that
  finds its pull request, closed ones too, stops. A branch without one is used only when it holds
  exactly the checked files. Two submissions with the same new name each get a pull request, and
  the second cannot merge: its file or its key is taken by then.
