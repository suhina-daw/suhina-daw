---
description: How a Faust .dsp device works - effects and instruments, the declare lines that name a role, a voice's frequency, gate and expression parameters, voice allocation and note mapping, parameters, state, the sandboxed host, and Collect and save
read_when: Faust device, .dsp, faust-rs, instrument voices, declare role, voice_freq, voice_gate, voices, voice_pressure, voice_timbre, MPE, per-note expression, Faust instruments, Collect and save
type: spec
status: current
last_verified: 2026-12-12
covers:
  - crates/plugin-host/src/faust.rs
  - crates/ipc/src/events.rs
  - crates/session/src/rack/hosted.rs
  - third_party/faust-libraries
  - crates/session/src/devices.rs
  - crates/plugin-host/tests/data/faust-gain.dsp
  - crates/plugin-host/tests/data/faust-synth.dsp
  - crates/plugin-host/tests/data/faust-pitch.dsp
  - crates/plugin-host/tests/data/faust-gate.dsp
  - crates/plugin-host/tests/data/faust-all.dsp
  - crates/plugin-host/tests/data/faust-dattorro.dsp
  - crates/plugin-host/tests/data/faust-hidden.dsp
  - crates/plugin-host/tests/data/faust-rate.dsp
  - crates/plugin-host/tests/data/faust-ember.dsp
  - crates/plugin-host/tests/data/faust-groups.dsp
  - crates/plugin-host/tests/data/faust-soundfile.dsp
  - crates/plugin-host/tests/data/faust-soundfile-import.dsp
  - crates/plugin-host/tests/data/faust-soundfile-helper.lib
---

# Faust devices

A **Faust device** is a `.dsp` text file a project holds, compiled by the pinned faust-rs (its
Cranelift JIT first, the interpreter as a fallback) and run by `suhina-plugin-host` in the sandbox
(ADR 0043, #1850, › Context).
The engine never loads the compiler or the DSP: it sends the usual `faust:<path>` spec, audio
blocks and note events, and the host answers like any other hosted device.

The file is the device. It is added with `device.addFaust`, dropped from the Finder onto a track,
chosen with **File › Add Faust device…** (Ctrl+Shift+F, for the selected track), from a track's
right-click menu, or from a clip's right-click menu (the clip's track); `track.add { faust }`
makes a track with one. The project stores the
source path and the parameter values.

## What the source declares

The metadata declarations in the program name what the host does with it:

| Declaration | Meaning |
|---|---|
| `declare role "instrument";` | The program plays notes. Without it the device is an effect. |
| `declare voice_freq "freq";` | The parameter a note's frequency is written to, by path, shortname or label. Optional; default `freq`. An unpitched instrument (a bell, a drum) can leave it out and the note only operates its gate. |
| `declare voice_gate "gate";` | The parameter a note's gate is written to. Default `gate`. |
| `declare voice_velocity "velocity";` | The parameter a note's velocity (0 to 1) is written to, when the program has one. Optional; default `velocity`. |
| `declare voice_pressure "pressure";` | The parameter a note's pressure (0 to 1) is written to. Optional; default `pressure`. |
| `declare voice_timbre "timbre";` | The parameter a note's timbre (0 to 1) is written to. Optional; default `timbre`. |
| `declare voices "16";` | Voices the instrument gets, 1 to 32. Default 16. |

An instrument's gate parameter must exist in its UI tree and be writable, or the load fails with
the reason. The frequency parameter is optional: an instrument without one is unpitched and a
note only opens and closes its gate. Both are hidden from the panel and not automatable: the
notes own them. Everything else the UI tree declares is a global control, applied to every voice.

The standard metadata — `declare name "Ember Poly";`, `author`, `version`, `license`, `copyright`
and `description` — is read from the source too, when present. A declared `name` names the device
when it is added, and the source editor shows the six declarations with whether the source is
an instrument or an effect. A metadata declaration may use any whitespace between its words and
may follow another statement on the same line; a string is never a declaration.

`import(...)` searches `FAUST_LIB` first, then the shipped set beside the host (on macOS the
app's `Contents/Resources/faust`; release packages carry `third_party/faust-libraries` there, with
its `dx7/` folder), and the usual Faust install folders (`/opt/homebrew/share/faust`,
`/usr/local/share/faust`, `/usr/share/faust` and `~/.local/share/faust`). The shipped set is the
aggregators' closure and holds files whose
upstream copy carries an explicit licence grant: `all.lib`, `stdfaust.lib` and `sf.lib` compile
from it, and the imports of the files that are left out are removed from the files that named
them. Tubes and the other leaves without a grant need an installed set or
`FAUST_LIB`; a function of a shipped library built on one of them needs the program to define that
environment before the import, for example `aa = library("aanl.lib");` with an installed set
([vendored set](../../third_party/faust-libraries/VENDORED.md)). Some licensed files outside the
aggregators' closure (`instruments.lib`, `tonestacks.lib`) are not shipped either; `VENDORED.md`
names them and their licences.

## Effects

An effect compiles one `Dsp`. Its audio inputs and outputs meet the link by the plug-in channel
rule (a mono source reaches both sides of a stereo link, and the other way round). Its UI tree
becomes the device's parameters, with ids from their Faust paths. MIDI notes are ignored; it has
no editor window of its own. A program with no outputs, or with more than 64 input or output
channels, is a load error. A program that calls `soundfile(...)` is refused too: faust-rs has no
soundfile loader, so the call would read no sound and could take the host down on its first block.
The compiled UI tree is checked as well, so a call inside a local imported file is caught.

## Instruments

An instrument compiles one `Dsp` per voice and plays the track's notes:

- A **note-on** takes a free voice, else a released one, else the one started longest ago. An
  ordinary note first releases the ordinary voice already on its channel and key; an identified
  note is its own occurrence, even at the same key, and another channel's note at the key is
  another note. The voice's state is cleared, its **gate** is set to the gate
  parameter's maximum, and, when the program declares a frequency parameter, its **frequency**
  is set to `440 × 2^((key − 69) / 12)` clamped to the parameter's range.
- The note's **velocity**, 0 to 1, is written to the velocity parameter when the program declares
  one; otherwise it is ignored.
- An **identified note** (the engine's MPE and per-note path) keeps its occurrence id over the
  plug-in protocol, so one note among several at its key has its own voice. Its **pitch** in
  semitones recomputes the frequency from the note's key, and its **pressure** and **timbre**
  (0 to 1, neutral 0.5) are written to their parameters when declared. The initial state comes
  with the note-on as expression events at the same frame.
- A **note-off** names its voice by id for an identified note, or the ordinary voice on its
  channel and key; otherwise it sets that voice's gate to the parameter's minimum and marks it
  released. A released voice is let go after its output has been silent for four rendered
  segments (a short release), or after ten seconds. A voice a new note needs while it still rings
  fades out over 256 frames on its old Dsp while the new note starts on a spare, so the steal
  does not click.
- The block is rendered in segments at the events' frames, so a note starts on its frame, not
  the block's.
- Channel-wide pitch bend and pressure are ignored; a note's velocity and identified per-note
  expression are applied. Voices are mixed in the host; the DSP's own output is not clipped, but a
  non-finite sample becomes zero.

The session sets `Device.instrument` from the source's `role` declaration when the device is
added (a source without one is an effect), so the engine routes the track's notes to it. A Faust
instrument goes on a MIDI track, after its MIDI effects, and replaces the instrument already
there; a Faust effect goes on an audio track after the instruments. The track's built-in voices do
not play while it is the instrument.

## Parameters, state and the host

Each parameter is listed by its own label, not by its full Faust path. When two controls share a
label, each shows its group with the label, so they stay apart in the panel and its automation
lanes. A control the program marks `[hidden:1]` (a design control such as a flute's bend or
sustain) is reported hidden too, like the voice parameters, so the generated panel leaves it out.
The UI tree's values cross as atomics: the control thread writes a value and the audio thread
applies every global parameter at the start of a block; automation and a parameter event apply at
their frame in the block. The voice frequency and gate are written when a note starts or ends. The
audio thread allocates nothing and takes no lock. A sample-rate change re-initialises every `Dsp`
on the audio thread at a block boundary and clears the voices. An audio reset (a project tab
switching away from a retained renderer) clears the effect or every voice, its tail and its host
note id, and puts the parameter values back; the session starts its host note ids at 1 again.

The state is a versioned envelope: a format version, the `.dsp` source's 64-bit FNV hash, the
parameter count and each value as an `f64`. A state from another source is refused, and a value
that is not a finite number or is outside its parameter's range is brought to the default or the
range when the state loads. The compiler runs on the control thread when the device loads. It
starts with the Cranelift JIT, whose per-sample cost keeps a polyphonic instrument's voices
inside the block, and falls back to the interpreter when the JIT refuses a program
([ADR 0043](../decisions/0043-faust-devices.md) › Which backend). A compile error is a
load error, not a crash.

## Editing the source

A Faust device's menu has **Edit Faust source…**, and its panel button says **Edit source**
(the **Open editor** button is for a plug-in with a native editor): its `.dsp` text in a dialog,
with the declared name, author, version, license, copyright and description above it, and a small
highlighter (comments, strings, numbers, keywords, the key after `declare`, and operators), **Save
and reload** and **Revert**. `device.faustSource` reads the file with the device's id and declared
metadata and `device.setFaustSource` writes it, so the CLI edits the same text as the app; an MCP
agent cannot run either command, because the `.dsp` path comes from the project, not from a path
the agent named, so its roots cannot check it. The editor keeps the project it was opened from
and sends the id it read: saving stays on that project, and a chain changed meanwhile cannot
write a different device. Saving clears the saved
state and restarts the device when it runs; the state the host kept for a restart and the
parameter edits since it are forgotten first, since they belong to the old source, and every
device that names the same file loses its state and restarts. Saving text the file already holds
changes nothing: no state is cleared and no restart is asked for. Closing the editor, its title
row's × or Escape with unsaved text asks whether to discard it before the editor goes. The role
is fixed for the device's life, since an effect turning into an instrument would change where its
notes go, so a role change is refused and the device is added again. Undo cannot bring back the
old file text: the `.dsp` is the person's file, not part of the project.

## Files

The project file stores the device as `{"type": "faust", "path": …}` and `instrument` (the
generic device field). A path inside the project folder is saved relative to it and resolved when
the project opens; a path outside stays absolute. **Collect and save** copies the source into
`Samples/Collected` beside the audio and points the device at the copy
([missing files](missing-files.md) › Collect and save). It copies a `.dsp` of at most 1 MiB and
refuses any other file. A relative source path that climbs out of the project folder stays as
written when the project opens; that device reports its source missing, the host refuses a relative
source path (so a render cannot load it either), and Collect refuses it. It
copies the device's own `.dsp`, not files that source imports in its
folder; keep those inside the project folder yourself until collection follows them. The release
puts the shipped Faust libraries in `faust/` beside `suhina-plugin-host` (on macOS in
`Suhina.app/Contents/Resources/faust`), where the host finds them. Backups keep the source
absolute, since a backup lives in another folder; saving the project writes it relative again.

## Not in the first version

- Some Faust libraries (tubes and the other files without an upstream licence grant) are not in
  the shipped set; they need a Faust installation or `FAUST_LIB`. Licensed
  files outside the aggregators' closure are not shipped either. The shipped aggregators load
  without them, but a function of a shipped library that was built on one needs the program to
  define that environment first.
- **Collect and save** copies a device's own `.dsp`, not files it imports from its folder. A
  project that uses a local import keeps that file inside the project folder itself; collection
  does not follow it yet.
- An instrument group hands its branches ordinary notes, not identified ones; a Faust instrument
  inside a group plays without per-note expression ([device groups](device-groups.md) ›
  Instruments in a group).
- Channel-wide pitch bend and pressure are not mapped; identified per-note expression is.
- Recording expression into editable note curves, and note expression for VST3, CLAP and AU
  devices, remain separate work.
- No graphical sound editor: parameters are the generated values the host reports.
- The source path of a device outside the project folder stays absolute until Collect and save.
