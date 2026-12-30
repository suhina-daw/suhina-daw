---
description: The NAM Amp Modeler and NAM Cab Loader devices: what a .nam model file and a .wav impulse response are to Suhina, the devices' parameters and signal paths, gain staging, the model and IR files' folders, the commands and the device panels
read_when: NAM, Neural Amp Modeler, nam, amp modeler, cab loader, neural amp, .nam file, impulse response, IR, cab, model file, device.setNamFile, nam models folder, IR folder
type: spec
status: draft
last_verified: 2026-12-21
covers:
  - devices/nam-amp-modeler/**
  - devices/nam-cab-loader/**
  - crates/dsp/src/delay.rs
  - crates/dsp/src/resampler.rs
  - crates/dsp/src/convolver.rs
  - third_party/nam-rs/**
  - crates/device-registry/src/lib.rs
  - crates/engine/src/chain.rs
  - crates/session/src/devices.rs
  - crates/session/src/commands.rs
  - crates/ui/src/detail/**
  - crates/ui/src/settings/settings_rows.rs
  - crates/project-file/src/tests.rs
---

# The NAM Amp Modeler and NAM Cab Loader

Own design. A **NAM Amp Modeler** is a built-in effect (`DeviceKind::Builtin("nam-amp-modeler")`)
that runs a trained **NAM model** — a Neural Amp Modeler capture of an amplifier, preamp or
pedal, saved as a `.nam` file. A **NAM Cab Loader** is a built-in effect
(`DeviceKind::Builtin("nam-cab-loader")`) that convolves the sound with a **cab capture**, an
impulse response (an IR) of a speaker cabinet and its microphone, saved as a `.wav` file. With
the two on one track, the Amp Modeler first and the Cab Loader after it, a guitar plays through
a modelled amp into a captured cabinet.

Built because [issue 489] asks for a NAM device; its UI sketch describes the two panels' layout,
which this spec follows. The devices are Suhina's own throughout — their behaviour is written
here first (clean-room, [ADR 0004](../decisions/0004-built-in-devices.md)).

- **Builds on:** [ADR 0004](../decisions/0004-built-in-devices.md) (the `Device` trait,
  parameters, real-time rules), [ADR 0011](../decisions/0011-preview-and-added-audio.md) (the
  session decodes a project's files and hands them to the engine), the `.sd` devices (their file
  in `Device::state`, their device rebuilt when the file changes) and the settings' folder rows
  ([ui-settings](ui-settings.md)).
- **Inference:** the `.nam` forward pass runs through `nam-rs` (crates.io, MIT; a from-scratch
  Rust port of Neural Amp Modeler's inference, parity-tested against the reference and
  allocation-free on the audio path), which the two device crates and the registry depend on.
  Suhina reads the format, it does not train models.

## Terms

- **Model:** a `.nam` file — JSON with the file's `version`, its `architecture`
  (`WaveNet`, `LSTM` or `SlimmableContainer`, NAM's "A2"), the architecture's `config`, the
  trained `weights`, the `sample_rate` the capture ran at and a `metadata` block whose name,
  gear and loudness the panel shows. The model runs on **one channel**; the device keeps one
  running instance per side. While both sides feed the model the same frames (a mono source),
  only the left instance runs and its output stands for both; the first span whose frames
  differ hands the right instance the left one's state, and both run from then on. The sound is
  the same, bit for bit, as two instances running all along ([§ Cost](#cost)).
- **IR:** a `.wav` impulse response. Its first samples answer "what the cabinet plays after a
  click"; convolving a signal with it plays the signal through the cabinet. The device keeps one
  convolution per side.
- **The model's rate:** `sample_rate` from the file, 48 000 Hz when it omits one. A model must
  be fed audio at that rate; feeding it another rate silently mistunes its response. When the
  project's rate differs, the device resamples around the model ([§ Sample rates](#sample-rates)).
- **Calibration numbers:** the file's `metadata` may record `input_level_dbu` and
  `output_level_dbu` (the analog level a 0 dBFS signal stands for at the capture's input and
  output) and `loudness` (the model's output level in dBFS RMS). They are shown nowhere yet;
  they exist in the file for a later auto gain-staging ([§ Limits](#limits)).

## The devices' parameters

Both devices are effects (`Role::Effect`). A parameter's index is its slot in the info the
registry and the automation carry; ids are stable — projects store values by them.

### NAM Amp Modeler (`nam-amp-modeler`)

| Index | Id | Name | Kind | Range | Default | Unit |
|---|---|---|---|---|---|---|
| 0 | `inputGain` | Gain | continuous, linear | −24…+24 | 0.0 | dB |
| 1 | `eqBass` | Bass | continuous, linear | −12…+12 | 0.0 | dB |
| 2 | `eqMid` | Mid | continuous, linear | −12…+12 | 0.0 | dB |
| 3 | `eqTreble` | Treble | continuous, linear | −12…+12 | 0.0 | dB |
| 4 | `eqMidFreq` | Mid Freq | continuous, log | 200…2000 | 600.0 | Hz |
| 5 | `eqOn` | EQ | toggle | — | on | |
| 6 | `delay` | Delay | continuous, linear | 0…0.02 | 0.0 | s (shown in ms) |
| 7 | `hq` | HQ | toggle | — | off | |
| 8 | `outputVolume` | Volume | continuous, linear | −24…+24 | 0.0 | dB |
| 9 | `mono` | Mono | toggle | — | on | |

Per side, the signal runs: the **Mono** sum when it is on, the input gain (smoothed, 20 ms like the utility's), the EQ, — when
the project's rate differs from the model's — the resampler into the model's rate, the model, a
DC blocker, the resampler back, the delay line and the output gain (smoothed). With no model,
or one that cannot run, the chain is the same with the model as a pass-through, so the trims,
EQ and delay still work.

- **Gain** trims what the model is fed around its calibrated input; the capture mapped 0 dBFS
  to the file's `input_level_dbu`, so 0.0 dB plays the capture as it was trained.
- **EQ** — when **EQ** is on: a low shelf at 100 Hz (`Bass`), a peak band at `Mid Freq` with
  Q 0.8 (`Mid`) and a high shelf at 4 kHz (`Treble`), all gentle biquads. When it is off, the
  bands pass the signal through unchanged. Turning it back on clears the three biquads' state,
  so they start from the signal there rather than from before the bypass.
- **HQ** — NAM "A2" models (`SlimmableContainer`) carry a set of complete sub-models, widest =
  highest quality, most CPU; HQ runs the widest one. The file's own name for this is the width
  dial, and switching is real-time-safe with a short warm-up transient in the newly selected
  sub-model. A WaveNet or LSTM model has no quality levels; **HQ** then has no effect and the
  panel's hint says so.
- **Delay** holds the output back by 0…20 ms, a straight delay line per side. It is part of the
  sound and is **not** latency-compensated: set it by ear against a parallel path.
- **Volume** sets the output level, after the model.
- **Mono** (on by default) feeds both sides the mean of the two, `(left + right) / 2`, so the
  model hears one signal and one instance runs: half the cost of a stereo source. A model is a
  mono capture, so nothing of it is lost; a mono source plays bit for bit as it does with Mono
  off. Off, each side runs through the model on its own, two instances once the sides differ.
  Switching it off mid-stream hands the right instance the left one's state, so the model
  carries on without a jump; switching it on runs the left instance for both again.
- **No bypass of its own** (decided 2026-10-18, #645): a device has one on/off state, the
  header's power symbol and the 0 key (`device.setEnabled`), which turns the whole device off.
- **Latency:** the model adds none. The device reports its 512-frame chunk in `latency()`, plus
  the resamplers' holdback when they run (about a millisecond), so the engine's compensation
  keeps parallel chains in phase. The **Delay** knob's frames are not reported.

### NAM Cab Loader (`nam-cab-loader`)

| Index | Id | Name | Kind | Range | Default | Unit |
|---|---|---|---|---|---|---|
| 0 | `phase` | Phase | toggle | — | off | |
| 1 | `hpOn` | HP | toggle | — | on | |
| 2 | `cutBass` | Bass | continuous, linear | −24…0 | 0.0 | dB |
| 3 | `cutMid` | Mid | continuous, linear | −24…0 | 0.0 | dB |
| 4 | `cutTreble` | Treble | continuous, linear | −24…0 | 0.0 | dB |
| 5 | `cutMidFreq` | Mid Freq | continuous, log | 200…2000 | 600.0 | Hz |
| 6 | `delay` | Delay | continuous, linear | 0…0.02 | 0.0 | s (shown in ms) |
| 7 | `volume` | Volume | continuous, linear | −24…+24 | 0.0 | dB |

Per side: the phase invert, a 2nd-order high pass at 100 Hz (when **HP** is on), the tone cuts —
a low shelf below 100 Hz (`Bass`), a dip at `Mid Freq` (`Mid`) and a high shelf above 4 kHz
(`Treble`), each 0…−24 dB, a cut only, as the mock shows them at 0.0 dB — then the convolver,
the delay line and the volume (smoothed). An IR convolution is entirely wet: the convolved
signal replaces the input, and the convolver's first output is the input through the IR's start,
not a mix.

- **Phase** (Ø) inverts the output's polarities.
- **HP** takes the rumble out that a close mic records. Turning it back on clears its biquad's
  state, so it does not click from samples from before the bypass.
- **No bypass of its own**, as the Amp Modeler: the device's on/off turns it off.
- **Latency:** the convolver reports its one partition (512 frames, 5.3 ms at 96 kHz) in
  `latency()`; the engine's compensation aligns a chain with the IR's start against parallel
  paths, as with the limiter's look-ahead. Longer IRs are handled inside the same delay with the
  partition's tail buffers. The **Delay** knob is not reported.

The Amp Modeler builds what its rate and its model need (the resampler legs, the staging and the
two running model instances) when it is made and when `prepare` moves it to another rate; the Cab
Loader builds its convolutions, filters and delays when it is made and when `prepare` moves it to
another rate. If an IR reaches a device at another rate than its own (for example a render at a
rate other than the session's), the loader resamples it when building its convolutions. `reset`
only clears all of it (the running models' state, the convolutions' memory, the filters, delays
and positions) and allocates nothing.

Both devices run their stages on the frames each call brings, as they arrive: the Amp
Modeler's model, its DC blocker and the resampler legs, and the Cab Loader's convolution
(whose convolver buffers to its own 256-frame partitions, so its input chunking — and its
output — stay fixed) and tail stages. All keep streaming state whose output never depends on
how a stream is divided into calls, and spreading the work over the call keeps its cost even
(a whole chunk's convolution or model run inside one small block leaves the render thread no
room for anything else, and cracks as an underrun while the track is armed). Either way
the output never depends on how a stream is divided, whatever the host's buffer size or the
conformance tests throw at them, and nothing on the audio path allocates
([ADR 0004] › rules 3 and 6). Both pass the contract tests (`device_api::conformance`),
which run hostile parameter values, hostile buffers, every block size and 8…384 kHz.

## Model and IR files

- `device-registry` knows which devices take files and the two device crates own their formats:
  `suhina-device-nam-amp-modeler::model` reads and parses `.nam` files (`serde_json` on capped
  bytes; the parse and the running model's construction are off the audio thread), and
  `suhina-device-nam-cab-loader::ir` reads and decodes `.wav` IRs (hound, as the audio pool's
  wav path does, with its own reader for 64-bit float files that hound does not decode). File
  sizes are capped: a `.nam` at 256 MiB and a `.wav` at 64 MiB are the
  largest read; larger, unreadable, malformed or unsupported files fail with a message that
  names what went wrong. A `.wav` IR is read as 16/24/32-bit PCM or 32/64-bit float with one or
  two channels and a sample rate in Suhina's 8–384 kHz range; a file outside those limits is
  refused with a message. A model that parses but uses a feature `nam-rs` refuses (a layer width
  the runtime does not run) is kept and its device passes the audio through; the panel says why
  ([§ States](#states)).
- An IR is resampled to the project's rate **once, when it is loaded** (off the audio thread, in
  the session), and again by the Cab Loader if a device is built or prepared at another rate:
  the convolver always convolves at its own rate. The IR keeps its length in time (its frames
  times the ratio of the rates, rounded, and at least one frame), tail included, up to the
  convolver's 400,000-frame limit. The conversion's output is sized for the actual rate ratio
  before any input is fed, and the resampler's lossless contract keeps every intended frame,
  including the kernel tail, at any supported ratio. A model is **not** resampled at load —
  samples are its language; see [Sample rates](#sample-rates).
- The file's path is stored in the project: `Device::state` holds the **absolute path** as
  UTF-8 — the same slot plug-ins and `.sd` devices use, saved and read with the project
  ([suhina format](suhina-format.md)), round-trip tested. The panel's dropdowns read the folder,
  not the project, so a project moved to another machine finds the same models if the folder
  setting says where they are, and says **Model missing** when it does not
  ([§ States](#states)); joining the missing-files view and relink is later work
  ([§ Limits](#limits)).
- A project's stored path is read only from where its audio may be
  ([missing-files.md › Project file boundaries](missing-files.md#project-file-boundaries)): inside
  the project's folder, or trusted outside it (in the desktop app any local disk). The library's
  folder is Suhina's own: a path in it is read, and a relative path is read there when the
  library's base holds it ([ADR 0036](../decisions/0036-library-and-shipped-content.md) › 4), otherwise from
  the project's folder, never from the working folder. A shipped file's `builtin:` key is always
  read. A network share or a device path is not even looked at, and the panel's note says to
  choose the file again; a file chosen with `device.setNamFile` or added with `device.add`'s
  `file` is read wherever it is, also when the device named that path already,
  and runs at once. Saving the project trusts the files its devices name, not one a removed
  device or an earlier choice left, also a save in `suhina-cli play --launcher`; a trust that
  reads a file the old one did not lets a playing engine run it without waiting for an edit. A
  device or a track copied from one open project and pasted into another runs the file the
  person chose there: the copy carries only the chosen files its devices name, and only the
  paste makes them chosen in the other project, so a copy alone lets no other project read
  them. Only a plain file is read: the file is opened without waiting for a pipe's writer and
  the opened file is checked, so a file swapped for a named pipe after it was looked at cannot
  block the session.

## Sample rates

A model runs at `expected_sample_rate()`. A model whose rate the project cannot share with it
is kept but refused: a rate that is not a number, outside Suhina's own rate range (8–384 kHz)
or more than sixteen times the project's on either side asks for staging that grows with the
ratio (unbounded vs the audio thread's rules) and outgrows the delivery ring, so the device
plays as if switched off and the note row says why — checked when the file is chosen and again
whenever the project's rate changes. When the project runs at another rate, each side's
signal is resampled into the model's rate before the model and back after it, by a windowed-sinc
polyphase resampler (`crates/dsp::resampler`, a fixed kernel table, no allocation): its streaming
process call reports consumed input and preserves pending work when output room is short, its
flush drains the tail losslessly through any output slice, and the input under-runs nothing and
the output is not silent when the project starts mid-stream. At the same rate, both resamplers
pass through untouched. The device holds the stream back its 512-frame
chunk plus the resamplers' holdback — a few dozen frames, about a millisecond — and reports that
sum in `latency()`: the legs' produced frames trail the chunked feed by that much, and a delivery
that ran any sooner would read slots the legs had not reached yet, as loud crackle. The offline
render and the live engine run the same code, so a render of a 44.1 kHz project with a 48 kHz
model is what playback sounds like.

## Folders

[ui-settings](ui-settings.md) gains two folder rows on the General page, drawn like the
Projects folder row (a field on the right, the default shown when the setting is empty):

| Section | Row | Note | Key |
|---|---|---|---|
| NAM | **Amp models folder** | The folder the NAM Amp Modeler lists its amp models from | `nam_models_folder` |
| NAM | **Cabinet sounds folder** | The folder the NAM Cab Loader lists its speaker cabinet recordings from | `irs_folder` |

- **Defaults:** `Suhina/Sounds/NAM/Amp models` and `Suhina/Sounds/NAM/Cabinets` in the user's
  documents folder — the library's Sounds folders ([issue
  1279](https://github.com/suhina-daw/suhina-daw/issues/1279)). The desktop app makes both
  default folders at start when they do not exist, so a user's first step is only to drop
  files in; a chosen (non-default) folder is left as the user's, and the device panels' list
  of a folder that is not there is empty, with the path and a note to put files in it. The
  *old* defaults `Suhina/NAM models` and `Suhina/IRs` move into these folders at start — a
  pack carried whole, a name moved only where it is missing, a moved-empty old folder
  removed, leftovers kept, and the move told in the start-up warnings. An old folder a
  setting names, or one holding a folder a setting names (`NAM models/My captures`), stays as
  it is: the panels list from it, and a move would empty and remove a folder the lists go on
  reading. A setting typed relative is read from the working folder, as the panels read it.
- The pick bridge gets two fields (`PickField::NamModelsFolder`, `PickField::IrFolder`) so the
  system dialog opens for them like for the Projects folder (macOS waits on the main thread, as
  those already do).
- **Listing:** the folder holds **packs** — a device's dropdown lists the folder's files
  ending in `.nam` (amp) or `.wav` (cab), non-recursive, name-sorted without regard to case, at
  most 2000 entries (past that, the first 2000 and a "2000 of N, showing 2000" note). The list
  is read when the dropdown opens or a panel first shows it — never while drawing.
- Changing the setting does not retune what devices already point at: their stored path stands.
  A project that points into the setting's folder picks up a changed folder the next time its
  file is chosen or the project reopens.

### Packs

The folders the users keep are an everyday thing: a NAM capture drop usually arrives as one
**pack** — a subfolder with several `.nam` files (one amp, many captures of it). So the lists
are two levels deep, the same for both devices:

```text
NAM models/
├── Live Amp Modeler/                        ← a collection grouped by source
│   ├── Albion Chime (Slammin Captures)/     ← its captures list as their own packs
│   │   ├── Bright Cranked.nam
│   │   └── …
│   └── British Classic (Slammin Captures)/
├── Suhina/                                  ← a pack-sized folder, files right in it
│   └── …
└── Loose capture.nam                        ← files beside the packs
```

- A **pack** is a folder directly under the folder in Settings whose `.nam` or `.wav` files
  sit right in it (a pack-sized capture, like the shipped pack's unpacked folders), its name
  the subfolder's (case-insensitive sorted); or a **capture folder** one level deeper, inside
  a group a collection was fetched with, its name the group's ending in the capture's, joined
  ` / ` (`Live Amp Modeler / Albion Chime (Slammin Captures)`), name-sorted inside its group.
  Each pack's files are its `.nam` or `.wav` files, name-sorted, same 2000 cap per pack.
- The check reads the listing again when the folder in Settings, its top-level folders or a
  pack folder changed. A capture folder made inside a collection lists with the next read; a
  file added inside an existing capture folder lists after any other folder change (a start,
  the next capture dropped anywhere), not before.
- Files that sit beside the packs form a pack of their own, shown as **(entered directly)**.
- The panels show the pack and the file at the two dropdown rows:
  - **The pack row** (the name row): a folder icon before it (the design system's folder
    artwork, so a theme supplies its own) and the current file's pack's name (the file's parent
    folder;
    **(entered directly)** for a loose file), "No model" / "No IR" when none is set; a capture
    folder's pack shows as `Group › Capture`. Its dropdown lists every pack: a collection's
    capture folders under their group's name as a heading, a line between one group and the
    next, each by its own name; the Cab Loader's ◀ ▶ steppers step through the packs (the Amp
    Modeler has none).
  - **The file row**: the current file's own name, its dropdown lists the current pack's files
    by their shown names, its ◀ ▶ steppers step through that pack, wrapping.
  - Every dropdown row is one line: a long name is cut short, and the whole name shows on hover.
  - Labels: the pack row is `Amp Modeler: pack`, the Cab Loader's steppers `previous pack` /
    `next pack`;
    the file row is `Amp Modeler: model file` with `previous file` / `next file` (the Cab
    Loader likewise, with `cab file`). Choosing a pack loads its **first** file; both choices
    run `device.setNamFile`, one undo step each, as everything else on the panel.
- **The shipped pack first:** the top of every device's pack row lists the pack the executable
  carries — "Suhina", a handful of files each, inside the build with nothing on disk
  ([issue 1279]). Its files load anywhere, offline, with no folder set: a fresh install picks a
  model and a cabinet from there before anything else is arranged. Its file rows show the
  files' names the same way a folder's rows do.
- The shown name is the file's own, without the extension — for a model, its `metadata` name
  ("Fender Super Reverb 1965") in place of the file's name — and never the folder's, so a file
  whose name shares its folder's reads apart from the pack row. The pack row itself always
  shows the pack's folder name, with the folder's icon before it.
- The scan reads the folder's and each pack's write time, re-reading the folder when its own
  writes change and a pack when its writes change — the app reads it once per frame, and file
  loading stays on the session thread (the session re-reads at open or by command only).

## Commands

Everything the user does is one of the existing device commands plus one new `Edit` command:

- `device.add{id, position?, file?}` — a file-backed device added **with** a `file` runs it at
  once, as `device.setNamFile` gives it: the path passes the extension check, the parsed model
  or decoded IR goes into the session's assets and the device's state becomes the file's
  library-relative or absolute path ([ADR 0036] › it), all inside the add's own undo step. A
  wrong extension, a device that runs no file, and a file that cannot run are refused, changing
  nothing. Without `file`, a fresh NAM Amp Modeler has no model: it passes the audio through
  and its panel says to choose a file. (There is no `device.addNam`; `file` is how a device
  starts on one.) `track.add` takes the same `file` with its `device`/`preset`/`stock`.
- **The file a device starts on**, from the app: a drag from the browser's device folders and a
  quick-add choice of a device give it `file` — the first pack's **first** file of the folder
  the device lists from (the setting's or the default's, the same one the pack row reads), so a
  new Amp Modeler or Cab Loader lands loaded when that folder holds any, and without files
  lands empty as above. A stock preset that names a file brings that one
  ([ADR 0036] › **A preset may name a file**); a stock preset that names none — the trims —
  lands on the same first file, its values beside, so a placed Cab Loader is heard. A user's
  preset file decides its own: a preset is values, the file the device runs is its state
  ([ADR 0014] › the loader), and the add's `file` would write over what the preset's own named.
- `device.setNamFile{track, device, path}` — the file a device runs:
  — a pack's file by its library key (`builtin:<device id>/<file name>`), or a path.
  - The device must be one of the two; the path must end in `.nam` for an Amp Modeler and
    `.wav` for a Cab Loader (message otherwise). A key of the other device's pack is refused.
  - The reading, parsing or decoding and the running model's construction run at command time,
    off the audio thread, bounded by the caps above. The command errors with what the file's
    fault is ("…is not a NAM model", "…is unreadable", "…is more than 256 MiB"). The parsed
    model or decoded IR goes into the session's cache.
  - The device's `state` carries what the project opens elsewhere from: a shipped file's key;
    a file inside the library — library-relative ([ADR 0036] › 4, for example
    `Sounds/NAM/Amp models/Suhina/<file>.nam`), resolved against the library's base wherever
    the project opens, with the pack's file of the same name standing in when this machine's
    disk (and its unpacked copy) is not there; a file outside the library — its absolute path,
    recorded when it is all there is. A relative text the pack stands in for stores as the
    relative text it was read by, so a caller that hands it back keeps the same reference
    ([ADR 0036] › 7), but only when the pack carries that name and the text names no file from
    the working folder: a file of the user's own in a folder shaped like the pack's place is
    stored by its absolute path. One undo step, as `device.setParam` takes.
- `device.savePreset{track, device, name}` — the device's values, and the file it selects, into
  the library's `Presets/<device id>/User/<name>.<device id>.preset.suhina`
  ([ADR 0036] › 5, [ADR 0014]'s format with its `file` field). A same-name preset is replaced.
  A state the library's move carried — the file in the library now, the state still naming the
  old folder — saves by the file's library-relative place ([ADR 0014] › Amendment); a file
  outside the library is refused. Not a project change: no undo step, nothing to save; the
  panel's menu runs it. A preset's file is read only where the preset names it: one that names
  a file in an old default folder that is no longer there (a file the move kept there because
  the library held its name) is reported missing when the preset is added, never read through
  the old-folder mapping, which would run the library's other file of that name.

The session keeps the parsed models and decoded IRs keyed by path — the same road the decoded
audio files take ([ADR 0011](../decisions/0011-preview-and-added-audio.md); the session fills a
pool, the engine reads from it, and `Player::provide_audio` hands a new file to a running
engine): a new `Player::provide_device_asset` and the same map at constructor time, so an offline
render (`render_offline…`) and a live player see the identical assets. Loading runs where the
audio pool's does — at command or project-open time, in the session's thread (as `.sd` graphs
are read and validated at command time) — never on the audio thread.

## Stock presets

The two devices' stock presets live under `presets/nam-amp-modeler/` and `presets/nam-cab-loader/`
([ADR 0014](../decisions/0014-stock-presets.md)), built into the executable and named
`<preset name>.<device id>.preset.suhina`. The browser lists them under *Stock presets*, by device,
and the search finds them; they are also added with `device.add {stock}` and `track.add {stock}`,
or dragged from the browser onto a track — one undo step each.

A preset of the shared preset format holds the device's parameter values — the controls
([§ The devices' parameters](#the-devices-parameters)) and, since
[ADR 0036] › **A preset may name a file**, the file the device runs in its optional `file` field.
A stock preset's `file` names a shipped file by its key (`builtin:<device id>/<file name>`), and a
user preset's may name the user's own file. Adding a preset adds a separate device named after
the preset, with the preset's values; it changes no device that is already there, and the file
such a one runs stays as it is. A preset that names a file starts the new device on it — a stock
preset's from the pack, the user's with a file that does not load leaving the device without one
(the add says so). A preset without `file` starts the new device with none through `device.add {stock}`; from
the app it lands on the folder's first file ([§ Commands](#commands) › The file a device starts
on). The Amp Modeler's five; four of them pair a shipped model, which
the file's key carries alongside the trimming values ([issue 1279]; the pack's files
[§ Limits](#limits)):

- **NAM Amp Modeler:** Bright Clean (with the pack's Tim R Fender TwinVerb Vibrato Bright model),
  Tight High Gain (with the pack's Helga B 5150 model), Warm Crunch (with Tim R JCM2000 Crunch),
  Dark Lead (with Tudor N Driftwood Low Gain, a darker top and a short rise in the delay),
  Clean Boost (the gain up, the EQ off, no file of its own).
- **NAM Cab Loader:** Bright Cabinet and Dark Cabinet (with the pack's synthetic cabinets of the
  same names), Rumble Cut, Mid Dip (a dip at 900 Hz), Second Cab (the phase reversed and the
  volume a step down, to blend under a first cabinet) — the last three name no file: they are
  cuts around whatever impulse response the user loads.

`device.savePreset{name}` ([ADR 0036] › 5) saves one device's values — and, with the file it
selects, one file reference — into the library's `Presets/<device id>/User/` as
`<name>.<device id>.preset.suhina` ([ADR 0014]'s format), a preset of the same name replaced.
The device panel has **Save as preset…** on it; the name is typed into the panel's menu field.
The browser lists them under *My presets*, and beside the stock ones under their device.

## The panels

Both panels are `devices/<name>/panel.json` layouts ([ADR 0021] › Amendment: device panels):
the device-SDK's UI system draws them from the layouts and the device's parameters — the host's
`DeviceFiles` and `DeviceNote` widgets for the body's state, its `Dial` dials and `Button`
toggles for the parameters, a drawn control for the Mid Freq ([sdk-custom-ui.md](sdk-custom-ui.md)
› Reusable functional widgets). The existing header (the power symbol that switches it on and off, the name,
"Suhina") is unchanged and is the only on/off switch. Everything interactive is `device.*`
commands; labels are as a user reads them, and the tests find the panels by them. Each canvas
is 428 × 168: the panel the chain row draws is 440 points wide (the canvas plus its padding) and
200 tall, and everything fits a detail area of its default height, no control over another.

### The Amp Modeler

The Amp Modeler's canvas draws an amp head: its artwork (`devices/nam-amp-modeler/panel/`, the
frame, the grille with the dark slots its controls sit in, the logo and the brushed plate under
the knobs) is an image layer under the controls, at three times the canvas's points so it stays
sharp on a high-DPI screen; the folder's `README.md` records its author and licence. What the
artwork does not hold follows the panel's own sheet: the texts, the dropdowns and the steppers
sit in the panel's own colors, in light and dark. The knobs keep the device's own face, which no theme's knob artwork replaces;
their pointer line takes `knob-pointer { color }` where the theme gives one. EQ, HQ and Mono are
the canvas's buttons, styled by the panel's own sheet (`ui.style`,
[sd-device-format.md](sd-device-format.md) › Panel style sheets): a dark bezel with a cream
label, lit in the theme's accent while on (`button[checked]`, `var(--accent)`), and
`image: none`, so no theme's button artwork replaces that look. The knobs' value arcs take the
theme's accent (`accent-color`) and the rest of the track the sheet's warm grey `border-color`.
The dropdowns and the Mid Freq field sit in boxes of the panel's own colors; the file steppers
take the buttons' bezel. The sheet sets every text's `font-size`, so a theme with larger text does
not push the captions past their boxes. The head has two looks, chosen by the color scheme the
theme variant declares
([theme-skins.md](theme-skins.md)): black tolex with dark boxes, cream text and dark grey buttons
for a dark theme; cream tolex, a light grille and a bright plate with cream boxes, dark text and
light metal buttons for a light one. The sheet hides the other look's artwork and boxes with
`display: none` under `@media (prefers-color-scheme: …)` and gives each color its two values with
`light-dark()`; the lit buttons and the knobs' arcs follow the theme's accent in both. Top to
bottom:

1. **The file row** — in the grille's top slots, left to right:
   - **The pack**: a dropdown over the folder's packs ([Folders](#packs) › Packs: a subfolder of
     the folder in Settings, each one an amp with several files; **(entered directly)** when
     files sit beside the packs). The shown text is the current file's pack's name — the file's
     parent folder; "No model" when `state` is empty or the stored path is not a pack's file.
     Choosing a pack loads its first file (`device.setNamFile`, one undo step). Label:
     "Amp Modeler: pack". The pack has no steppers: it is chosen from its dropdown.
   - **The model file**: the file's own name without its folder or extension ("FNDR BFSR VB
     Edge WRM2 CAB FREE", #644) in a dropdown listing the current pack's files by their shown
     names; "Choose a model file…" when none is set. Label: "Amp Modeler: model file".
   - **Previous model** and **next model** steppers (◀ ▶), stepping through the pack's files and
     wrapping. Labels: "Amp Modeler: previous file", "Amp Modeler: next file".
2. **The buttons' row** — **EQ**, **HQ** and **Mono**, lit when on (the theme's accent), then
   **Mid Freq**: its name in a box of its own, and its value in the
   box beside it, which a vertical drag sets (logarithmic, Shift for precision, a double click
   resets), whole Hz (kHz from 1000).
3. **The knobs** — on the plate, one row, left to right: **Gain**; **Bass / Mid / Treble**;
   **Delay**; **Volume**; each with its name over it and its value under it. A knob's face is the
   device's own knob (`Dial { image }`, a dark body with a grey rim), its value's arc around it and its pointer over it;
   a drag up or down turns, a double-click returns to the default, arrow keys step when a knob
   has focus. Values read as the SDK's formats write them: dB with one decimal, milliseconds two
   decimals. Labels: "Amp Modeler: gain" … "Amp Modeler: volume".
4. **A note row** on the frame under the plate when the device's file does not run, one line,
   plain text: "Model missing: <path>" (the name row falls back to the file's name), or what a
   file faulted with, from the command's error; nothing while it runs and nothing when no file is
   set — the pack and the file rows say that in their own texts. A device inside a group's
   branch reads its name and note as one on the chain does. An A2 model without quality
   levels notes "This model has no quality levels" when **HQ** is on.

### The Cab Loader

The Cab Loader's canvas draws the speaker cabinet its IR captures: its artwork
(`devices/nam-cab-loader/panel/`, the frame, the grille, the plate and the wordmark; the folder's
`README.md` records its author and licence) is an image layer under the controls, at three times
the canvas's points. It is the Amp Modeler's panel in a cabinet: black tolex with a dark grille and
cream text and dark bezels in a dark theme, cream tolex with a light grille and dark text and light
metal in a light one; the sheet hides the other look's artwork and boxes with
`@media (prefers-color-scheme: …)` and `light-dark()`. The pack and file boxes are the panel's own
drawings; the Phase and HP buttons, the knobs and the Volume lane follow the Amp Modeler's sheet
rules: `image: none` keeps a theme's button artwork off, a lit button is `button[checked]` in the
theme's accent (`var(--accent)`), the knobs keep the device's own face and draw their value arcs in
that accent, and the Volume lane's dark rail carries a handle in that accent. A panel's sheet is
scoped to its device, so the Cab Loader's sheet repeats the Amp Modeler's rules; the two are kept
in step. Top to bottom:

1. **The file row** — in the grille's top slots, left to right:
   - **The pack**: a dropdown over the folder's packs with **previous pack** and **next pack**
     stepper buttons beside it; the shown text and the choice as the Amp Modeler's pack ("No IR"
     when none). Labels: "Cab Loader: pack", "Cab Loader: previous pack" (next pack).
   - **The IR file**: the IR's own name in a dropdown with **previous file** and **next file**
     steppers at the right; labels "Cab Loader: cab file", "…previous file", "…next file".
2. **The buttons' row** — **Phase** and **HP**, lit in the theme's accent when on.
3. **The knobs** — on the plate, one row, left to right: **Delay**; **Bass / Mid / Treble**;
   **Mid Freq**; and a vertical **Volume** lane at the right, whose handle a drag moves and a
   click jumps, its centre meeting the pointer to the lane's ends; the value under. Each knob
   has its name over it and its value under it; a drag up or down turns it, a double click
   returns to the default, arrow keys step when it has focus. Labels name the device:
   "Cab Loader: delay" … "Cab Loader: volume".
4. **A note row** on the frame under the plate, as the Amp Modeler's.

The rows use the Amp Modeler's slots: the pack and file dropdowns and their steppers at the top,
the Phase and HP buttons under them, five dials and the Volume lane in one row on the plate, and
the note on the bottom frame.

## States

| | The panel shows | The audio |
|---|---|---|
| No file chosen | No model / No IR, the file row's note | Pass-through: the amp's trims and EQ, or the cab's phase, HP, cuts and delay, at unity |
| File chosen, running | Name and file, knobs alive | Through the model or the IR |
| The file is gone | Model missing: <path> | Through the trims and EQ, no model or IR |
| The file cannot run (feature refused, malformed after all) | The fault, the name of the file | Pass-through |

A mono IR is heard on both sides; a mono model hears the mean of the sides with **Mono** on, and
captures both sides' moves through two instances with it off.

## Cost

A model is nearly the device's whole cost; the EQ, the resampler legs and the DC blocker take
under 1 % of one core. The vendored `nam-rs` (`third_party/nam-rs/VENDORED.md`) runs the
WaveNet's convs register-blocked with AVX2 picked at run time and NeuralAmpModelerCore's fast
tanh, and the LSTM's gates vectorised with near-exact activations. On an AMD Ryzen 5 5600X, the
share of one core for the Amp Modeler with one instance running (a mono source, or **Mono** on),
in 1024-frame calls:

| Model | 48 kHz project | 44.1 kHz project (resampler legs) |
|---|---|---|
| Tim R JCM2000 Crunch (standard WaveNet) | 3.9 % | 4.7 % |
| Suhina Clean (LSTM 40 × 2) | 6.2 % | 6.9 % |

A stereo source with **Mono** off runs two instances, about twice that. A wider WaveNet costs more
in the same proportion as in NeuralAmpModelerCore: Phillipe P LaneyGH100S (24 channels against
the standard 16) takes 6.5 % alone at 48 kHz in 512-frame calls, against the standard's 4.0 %. Calls of 64 frames cost a little more per
frame (the WaveNet at 44.1 kHz: 5.7 %), and a moving automation lane splits a call into 64-frame
steps. Before the vendored changes the WaveNet took about 38 % per stereo device and Suhina
Clean 57.6 % per instance.

## What the project stores

`Device::state` round-trips (project-file tests read a project with both devices and get back
the paths), and a project whose device names a file that moved opens with the state kept and
the panel's Model missing note.

## Limits

- The missing-files view and relink do not read the NAM and IR paths yet; a library-relative
  state opens against this machine's library root, with the pack's file standing in by name,
  and the panels' note says when a load missed — but the *relink* story (a fetched file, a
  one-click relink, the missing-files view listing the NAM and IR paths) is its own issue.
- A2's width dial is run at its widest by **HQ**; a graduated quality choice (a knob over the
  sub-models) comes with a model that shows the trade-off, not with this pair.
- Browsers and libraries do not list `.nam` files yet; the folders and the pick dialog are the
  whole surface. Drag-and-drop of a `.wav` from the browser onto a Cab Loader is a natural
  follow-on (the file row's dropdown lists it all the same).

[issue 489]: https://github.com/suhina-daw/suhina-daw/issues/489
[ADR 0004]: ../decisions/0004-built-in-devices.md
[ADR 0021]: ../decisions/0021-device-graph-files.md
[ADR 0036]: ../decisions/0036-library-and-shipped-content.md
[ADR 0014]: ../decisions/0014-stock-presets.md
