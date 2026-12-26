# APC40 MkII — Suhina's surface program

The Akai APC40 MkII as a Suhina surface program: the 5x8 clip grid and its Session Overview, the
scene launch and Stop All Clips buttons, the per-track stop, activator (mute), solo, record-arm
and select buttons, the transport's play and metronome buttons, the device control section — the
eight knobs on the selected device's dials in banks of eight, Device and Bank left/right, Device
On/Off, the eight bank jumps Shift gives the device buttons, and the master select — and the
mixer, the crossfader and each track's A/B button, the eight track faders with the return tracks
as the rightmost strips, the master fader and the pan encoders with their LED rings, with
feedback on every button.

Suhina ships it: the manifest, the script, this README and `LICENSE-CC0.txt` ride inside the
executable and unpack into the library's `Scripts/MIDI/apc40-mkii/` folder, and the app installs
the program into its extensions store so the port scan starts it for the device it names
(`docs/spec/shipped-scripts.md`).

## Where the knowledge comes from

Suhina's own, written from public documentation alone — the repository's clean-room rules:

- **Akai's public *APC40 Mk2 Communication Protocol v1.2*** (January 19, 2015): the assignment
  of note numbers and controller numbers to the controls and LEDs, the RGB colours by velocity,
  the place of the per-track buttons (notes 48–52 on the track's own MIDI channel), and the
  **Application/Configuration message** the script sends when its ports open — the one that puts
  the device in the mode the document names (0x41): every button momentary, a press always
  note-on 127 with note-off on release, and the buttons' LEDs the host's. The
  knobs' rings ride the hardware; the script writes a ring only for a value the knob did not
  just report, so a session value trailing a turn cannot yank it back. The device wakes in its
  Generic mode, where the activator, solo and record-arm buttons latch and drive their own
  lights; the message is sent at every start, as the document prescribes.
- **Akai's public APC40 MkII user guide**: Stop All Clips, the return tracks as the rightmost
  strips, the Shift functions (global quantization, the bank jumps, return to the start and
  Session Overview), and the clip pad states the RGB LED types show.
- **Akai's public APC40 MkII MIDI implementation chart**: the control map the notation follows.

No part of it comes from another product's code, content or script. Suhina's own content:
**CC0-1.0** (the SPDX line in `script.lua`; `license` in `extension.json`; the full text in
`LICENSE-CC0.txt`). Suhina has no affiliation with Akai, and the name says what hardware the
script is for — no endorsement.

## What it wires, and what it does not yet

Wired: the clip grid (`clip.launch`; a playing trigger clip's pad press stops its track with
`track.stop`, a toggle pad sends `clip.launch`, and a gate or repeat pad's release sends
`clip.release` for its scene's stable id, retrying a refused release until accepted; a slot's
stop button for an empty slot; each pad shows its clip's own or its
track's colour, matched to the protocol's palette in linear light with a hue term that keeps a
vivid colour on its vivid entry and a dark purple off the blue beside it, blinks between bright
and dark green at the 1/24-note rate while it plays, blinks yellow while it is queued, blinks
red while its take records and dims when it is disabled; its LED type writes only the channel its
new state needs, so returning to the clip colour stops an animation cleanly), the scene buttons (`scene.launch`,
and `scene.stop` on a lit one — a button lights green while every clip in its row plays and goes
blank when stopped), and Stop All Clips (`launcher.stopAll`). The track stop, the activator
(`track.setMute`), solo
(`track.setSolo`), record arm (`track.setArm`), the track select buttons and master select
(`track.select`) work, and a stop queued at the next boundary blinks the track's Clip Stop
button. Play/stop and the metronome work, and Shift+Play stops and returns to 1.1.1 without
starting. The crossfader (`mixer.setCrossfader`, one gesture) and each track's A/B button
(`track.setCrossfadeAssign`) work, the eight faders and the master fader follow the window's
volume fader law (`track.setVolume`, `mixer.setMainVolume`, one gesture each), and the eight
encoders with their rings take Pan (the track's pan), Sends (a return's send, paged with another
Sends press or by holding Sends and pressing a Track Select) and User (left alone; Suhina's MIDI
mapping is not built yet, so the mode has no effect yet), each button lighting its mode. The
project's remaining mixer tracks (groups and returns, not presentation folders) follow the
Launcher columns, with the return tracks as the rightmost strips, so their faders, pan, mute,
solo, crossfade, track select and device section work; return clip pads stay dark, and their Stop
and Arm buttons do nothing. The strips follow the Launcher's track order, so moving a track in
Suhina moves its strip, pads, buttons, fader and encoder with it; the return tracks stay on the
rightmost strips. Record records the arrangement (`transport.record`) and lights while
it does; Session Record arms empty pads on armed tracks to record (a second press on the recording
slot ends its take), and lights while armed or a slot take runs; Tap Tempo takes its taps'
spacing, the tempo encoder turns a BPM a click, and Nudge −/+ step it. The cue level knob sets the
cue's volume (`output.setCueVolume`, one dB a click), and the four Bank Select arrows move the
5x8 window one scene up or down and one track left or right; Bank makes them jump five scenes or
eight tracks, and its LED shows that mode. Shift+Bank holds the parameter bank across devices
(Suhina's own; while Shift is held, the Bank LED shows that lock). The Launcher outlines the
slots the APC40 sees with its `control-surface[kind]` color (red for the first surface), and the
outline follows the arrows (`surface.setWindow`), covering only the Launcher columns still in
view. Unplugging the controller
clears the outline (`surface.clearWindow`); plugging it back in reports the window again.

The device control section follows the selection the window, commands and agents share
(`project.selection`, #1679): the eight knobs turn the selected device's dials — the page its
panel shows, left to right and top to bottom, then the dials that stay on every page, then the
other pages' (for Subtractive, the remaining dial and numeric controls of its expanded panel
quadrant by quadrant in its eight-section grid, row-major inside each quadrant) unless the user
has mapped it on the device, in which case its enabled mapped dials come in their saved order, then
the continuous parameters the panel leaves unplaced — in banks of eight
(`device.setParam`, one gesture each), Device left/right step
along the chain (`device.selectPrevious`, `device.selectNext`), Bank left/right take the next or
previous eight dials, and Device On/Off switches the device (`device.setEnabled`). A knob sends
its dial's normalized position, so a logarithmic time or frequency moves with the panel's dial,
and a page or operator change in the window moves the bank with it, clamping to the last bank when
the page shrinks. While a knob turns, the script leaves its ring to the knob: a host ring write
resets the encoder's own value, and the next report would jump. The ring goes to the dial's
position when the bank or device changes, or when a value comes from elsewhere. Switches and
choices stay on the device's panel; a plug-in's generated panel gives its sliders to the knobs the
same way, in the panel's order, and a stepped or listed slider snaps to the step its panel draws.
The bank arrows light where there is another page, each device arrow while the selected device
has a neighbor in that direction (also while Device Lock holds the knobs and buttons on another
device, since the arrows step the selection), the track select buttons for the selected track and
Master for the main channel.
Device Lock (`device.read`) holds the device section on its device while the selection moves
elsewhere, and lets go when the device is removed or replaced, or its reading is gone; Shift+Bank
holds the parameter bank across devices (Suhina's own). With Shift+Bank off, a replacement at the
same path starts its own bank; with it on, the old bank is kept, clamped to the replacement's last.
Shift with a device or bank button jumps to that bank of the hardware's eight, Shift+Track Select
1-8 sets the global launch quantization, and Shift turns the pads into Session Overview — off,
green while a matrix plays, amber for the matrices the window covers and red for clips elsewhere;
a pad press selects that 8x5 matrix. The Clip/Dev and Detail View buttons queue the window's own
actions (`view.devices`, `view.detail`), and their LEDs follow the window's `view.state`: Detail
while the area is open, Clip/Dev while its devices show, including changes made by the keyboard or
the View menu. Relative tempo and cue clicks read the engine's current value
before stepping, so delayed feedback or an edit elsewhere cannot add the wrong step. Quitting
Suhina turns every LED off before the MIDI output closes, so the controller is dark when the app
is gone.

Not yet: User mode's MIDI mappings, which wait for MIDI mapping and for a running program to share
or release its claimed ports. A pad's state takes over its colour: blinking green while it plays,
blinking yellow while it is queued and blinking red while it records.
