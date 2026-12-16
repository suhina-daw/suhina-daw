---
description: How Suhina ships a surface program's script inside the app — where it unpacks, how the port scan runs it, and what happens to the user's copy
read_when: shipped script, bundled script, Suhina scripts folder, Scripts folder, Scripts/MIDI, unpack, starter script, controller script on first launch, APC40, Launchkey
type: spec
status: current
last_verified: 2026-12-16
covers:
  - apps/suhina/src/pack_materialize.rs
  - crates/session/src/extensions.rs
  - crates/session/src/shipped_scripts.rs
---

# Shipped scripts

- **Sources:** Suhina's own design, from [ADR 0036](../decisions/0036-library-and-shipped-content.md)
  (the library and shipped content), [ADR 0015](../decisions/0015-extensions.md) (extensions) and
  [ADR 0019](../decisions/0019-midi-controllers-and-mapping.md) › 10 (surface programs).
- **Builds on:** the extensions store and its supervisor ([extensions](extensions.md),
  [surface programs](surface-programs.md)), the pack that rides inside the executable and unpacks
  into the library (ADR 0036 › 2 and 3), and the command registry ([ADR 0002](../decisions/0002-commands.md)).
- **Status:** shipped. Built: the clean-room scripts in `packs/apc40-mkii/` (#1677) and
  `packs/launchkey-61-mk4/` (the 2x8 clip launcher, the fader bank, the encoder modes and the
  transport), the unpack into the library's `Scripts/MIDI/` folder at every start — each file
  only when it is missing — and the store install, with its tests: the shipped content installs when the
  store does not hold it, a removal is remembered, and only a copy still carrying exactly the
  recorded content is updated. The APC40 script is tested against a stand-in Suhina
  (`crates/lua-runner/tests/apc40.rs`): the dials, the bank pages (including a shrinking dial list
  clamping the bank), the switches left out, a plug-in's sliders taking the knobs in its panel's
  order, and the device arrows change the selected device (#1679); a clip pad takes the clip's
  colour, matched to the protocol's palette in linear light with a hue term, so a vivid colour
  keeps the vivid entry instead of a pale sibling and a dark purple stays purple; playing and
  recording pads use the protocol's 1/24-note blinking LED type (playing bright green against
  dark green so the pad stays bright while it blinks; the protocol's smooth pulsing type is
  faint on the pads) and queued pads its 1/24 blinking type, writing only the
  channel of the new state so a pad never leaves an off animation behind; a playing trigger pad's
  press stops its track (`track.stop`), gate and repeat pads release to `clip.release` naming the
  scene by its stable id and retrying a refused release until accepted, and a queued stop blinks
  the Clip Stop button; a scene launch button lights green while its whole row
  plays and toggles between launching and stopping it; Stop All Clips queues `launcher.stopAll`;
  the top-right controls switch the encoders, record the arrangement or a slot, set the tempo by
  tap, knob or nudge (each relative click reads the engine's current value before stepping, so
  delayed feedback cannot lose a step), set the cue level, and move the 5x8 window with the Bank
  Select arrows (five scenes and eight tracks while Bank is on), the Launcher outlines that window
  and clears it when the device is unplugged or the window is on returns; the project's mixer
  tracks follow the Launcher columns with return tracks rightmost (presentation folders take no
  strip), and the strips follow a moved track's new place in the Launcher's track order; the
  faders follow the volume fader law and sends use their -70…0 dB
  range; the device section locks its device (releasing it when the device is gone or replaced)
  and holds its bank (with Shift+Bank off a replacement at the same path starts its own bank; with
  it on the old bank is kept, clamped to the replacement's last); Shift with the device/bank
  buttons jumps to a bank, Shift+Track Select sets the global quantisation, Shift+Play returns to
  the start and Shift turns the pads into Session Overview; holding Sends and pressing a Track
  Select chooses that send; a stepped or listed plug-in parameter snaps to its panel's step; the
  send gesture names its return, so paging starts a new undo step; and Clip/Dev View and Detail
  View queue the window's actions. Their LEDs read `view.state` — whether the detail area is open
  and shows devices — so they follow the keyboard and View menu too. The Launchkey script's whole
  surface is tested against a stand-in Suhina (`crates/lua-runner/tests/launchkey_61_mk4.rs`): the
  DAW mode handshake and the mode messages, the 2x8 clips and their colors, the lower row's
  Stop/Mute/Solo pages, Scene Launch, the pad and track banks, the faders and their arm/select
  buttons, the Plugin/Mixer/Sends encoders, the transport and workflow buttons, the Launcher
  window, the selected-track and per-encoder screens, the 16-step sequencer Shift + the DAW pad
  opens on the selected clip, its steps taking the keyboard's last chord (kept until another key)
  and its Shift + step note editor (velocity, length, fine length and nudge, with the selected
  step moving), Function's clip doubling, step grid and copy/paste, the Scene Launch clip select
  page, the Launcher's slot record, the project's scale sent as CC 61/62, the track colors of the
  Select page, the fader, bank and device screen notices, the pad-mode names and the beat-synced
  queued blink, and the reset. Each whole script's run through the real supervisor — the APC40's
  mode message, clip stop, activator, solo and record arm, their LEDs, and a moved track's strip
  LEDs and controls; the Launchkey's DAW mode, mode messages, transport, screen and reset — is
  covered in `crates/lua-runner/tests/programs.rs`.

## What ships

A **surface program's script** may ride inside the executable as Suhina's own content, like the
NAM pack (ADR 0036 › 3). The first two are the Akai APC40 MkII's and the Launchkey 61 MK4's
([extensions](extensions.md) › Running one; ADR 0019 › 10).

- The script's files live in the tree under `packs/` and are embedded with `include_bytes!`
  ([ADR 0036](../decisions/0036-library-and-shipped-content.md) › 3): its `extension.json`, the
  script itself, a `README.md` carrying its provenance, and its licence text.
- A shipped script is **written from public documentation alone** — the controller's public MIDI
  implementation chart and its public communication protocol — never from another product's code
  or content, and it is Suhina content: CC0-1.0, its provenance README and licence text riding
  beside the files (ADR 0036 › 1 and 6, [CONTRIBUTING.md](../../CONTRIBUTING.md) › Shipped
  content, AGENTS.md rule 14).
- A controller's **proprietary modes** are put right by a message its public protocol document
  describes. The APC40 MkII's script sends, when its ports open, the Application/Configuration
  identifier that puts the device in the mode the document names Ableton Live (0x41): every
  button momentary, the buttons' LEDs the host's own. The knobs' rings ride the hardware, and
  the script writes a ring only for a value the knob did not just report, so a session value
  trailing a turn cannot yank it back. The Launchkey 61 MK4's script enters DAW mode with
  `9Fh 0Ch 7Fh` when its ports open, then puts the pads in the DAW layout, the encoders in
  Plugin and the faders in Volume (the document's mode messages on Channel 7), and its quit
  reset leaves DAW mode with `9Fh 0Ch 00h`. Its manifest claims only the controller's DAW
  ports, so the regular MIDI port stays with Suhina's armed tracks. The documents, and the
  behavior they describe, are cited in each script's README.

## Where it lands, and what runs

- At start, each shipped script unpacks into the library's `Scripts/MIDI/` folder
  (`Documents/Suhina/Scripts/MIDI/<id>/`), **each file only when it is missing**: a file the
  user carries is theirs, never overwritten, never moved (ADR 0036 › 3, the pack's own rule). A
  write failure is said in the start-up warnings, one line per script, and the next start
  tries again.
- What runs is the **store's copy**, as for any surface program: the app installs the script into
  the extensions store the way `extensions.add` does, and the store's port scan starts it for the
  device the manifest names ([extensions](extensions.md) › Running one). The folder in
  `Scripts/MIDI/` is the user's to read and edit; what runs is the store's copy, so editing the
  folder does not change the running program. To run an edited script, remove the extension and
  add the folder back (extensions › Adding, listing, removing).
- **A removal is remembered.** `extensions.remove` on a shipped script stops it and forgets it,
  and later starts do not install it again; adding it back from the folder is the way to want it
  again.
- **An update never overwrites the user's work.** Suhina keeps a record of the content it
  installed for each shipped script. When the app carries a newer version, the store's copy is
  replaced only while it still carries exactly the recorded content; a copy whose files the user
  has changed is left alone, and the `Scripts/MIDI/` folder copy is never overwritten either —
  deleting a file unpacks the shipped version again.

## Testing

- The unpack, like the pack's (`shipped_scripts_tests`): a fresh library gets every file, an
  existing file is not touched, a deleted file comes back, the manifest's pin holds against
  the store's own validation, and a failure is not fatal.
- The store install (`shipped_scripts_tests`): a fresh store gets every script whole and the
  store lists it as usable, a second start installs nothing, a removed script stays removed
  while adding the library's folder back is what brings it in, an edited copy — or the user's
  own extension under the id — is left alone, an untouched copy is replaced when the app
  carries a newer version, and a failure is not fatal.
- The APC40 script's device section (`crates/lua-runner/tests/apc40.rs`): the pack's script
  runs against a stand-in Suhina; the dials, the bank pages, the switches left out and the device
  arrows are driven and the commands and rings they send are checked (#1679).
- The Launchkey script's surface (`crates/lua-runner/tests/launchkey_61_mk4.rs`): a stand-in
  Suhina drives the DAW mode handshake and mode messages, the 2x8 clips and their colors, the
  lower row's pages, Scene Launch, the pad and track banks, the faders and their buttons, the
  encoder modes, the transport and workflow buttons, the Launcher window, the selected-track and
  per-encoder screens, Drum mode's DAW-controlled pads (their track colour and forwarded notes
  through `midi.play`), the sequencer's step pads and the
  pad's velocity, empty-slot clip creation (opening the mode or pressing a step on a blank slot),
  a refused capture's screen, the Arrangement keeping Play/Stop on the transport, the double-tap
  Stop and the encoder-mode screen, the zoom readouts, clip choice, pages,
  Play/Stop, Capture MIDI's command and light, Quantise's command and light, the Sends mode's
  return pages and a send made on a track that had none, the Transport encoders' scrub, zoom,
  loop, marker and tempo commands with their screens, and the reset.
- Each whole shipped script, end to end (`crates/lua-runner/tests/programs.rs`), run against the
  pack's files: the APC40's mode message goes out when the ports open, a press of clip stop,
  activator, solo and record arm sends its command, and the trigger and state LEDs follow; the
  Launchkey enters DAW mode, sets its modes, runs the transport and writes its reset.
- The start: a fresh library gets the `Scripts/MIDI/` folder and the store entry, and a removed
  shipped script stays removed on the next start.

## Not yet

- A newer version offered in the window.
- Unpacking on a machine that never runs the desktop app: the CLI and the MCP server read the
  store only, and the app is the one that unpacks.
