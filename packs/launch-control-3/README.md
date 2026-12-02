# Launch Control 3 — Suhina's surface program

The Novation Launch Control 3 (sixteen encoders in two rows, eight buttons, Function, Shift,
Track < >, Page up/down and a screen) as a Suhina surface program. It follows the layout the
controller's user guide describes for Ableton Live: the controller's two DAW modes, DAW Mixer
and DAW Control, the eight buttons as Solo, Arm, Mute or Select, and Track and Page for the
selection, the banks and the devices.

Suhina ships it: the manifest, the script, this README and `LICENSE-CC0.txt` ride inside the
executable and unpack into the library's `Scripts/MIDI/launch-control-3/` folder, and the app
installs the program into its extensions store so the port scan starts it for the controller's
DAW port (`docs/spec/shipped-scripts.md`).

## Where the knowledge comes from

Suhina's own, written from public documentation alone — the repository's clean-room rules:

- **Novation's public *Launch Control 3 Programmer's Reference Guide* v1.1**: the DAW mode
  switch (note 12 on channel 16), the DAW port's message map (the encoders on channel 16,
  absolute CC 13–28 and relative CC 77–92; the buttons on CC 37–44, channel 1; Shift on CC 63
  and the mode report on CC 30, channel 7), the feature controls that make each encoder row
  relative (CC 69 and 72) and select the mode, the RGB colour message, and the display's
  configuration and text messages.
- **Novation's public *Launch Control 3 User Guide* v1.1**, the chapter on Ableton Live: what
  each control does in DAW Mixer and DAW Control, the four button meanings and their colours,
  and the Shift combinations.
- **Observation**: the guide's message map is a picture that does not number Function, Track
  and Page. Their numbers (Function CC 66, Track right / left CC 102 / 103, Page up / down
  CC 106 / 107, all on channel 1) were read from the controller's DAW port, and match the
  numbers Novation's *Launch Control XL 3 Programmer's Reference Guide* prints for the same
  buttons.

No part of it comes from another product's code, content or script: Ableton's and Novation's
control-surface scripts are closed and were not read. Suhina's own content: **CC0-1.0** (the
SPDX line in `script.lua`; `license` in `extension.json`; the full text in `LICENSE-CC0.txt`).
Suhina has no affiliation with Novation or Ableton, and the name says what hardware the script
is for — no endorsement.

## What it wires

When its ports open the script puts the controller in DAW mode, makes both encoder rows
relative (a turn reports clicks, so nothing jumps and a parameter can have more than 128 steps)
and starts in DAW Mixer. The controller's Mode + Function switches between DAW Mixer and DAW
Control, as on the hardware; the script follows the mode the controller reports.

- **DAW Mixer.** The lower encoders set the volume of eight tracks (`track.setVolume`, silence
  to +6 dB, one gesture per track). The upper encoders pan them (`track.setPan`); Shift + Page
  down takes the upper row to the sends and Shift + Page up back to pan, and in the sends Page
  up/down picks the send (`track.setSend`). The upper lights are blue left of centre, dim white
  at the centre and yellow right of it, or the send's colour; the lower lights take the track's
  colour, brighter for a louder track.
- **DAW Control.** The sixteen encoders turn the selected device's dials (`device.setParam`,
  the panel's order, as the APC40 MkII script reads them), sixteen at a time; Page up/down pick
  the bank and Shift + Page up/down the previous or next device (`device.selectPrevious`,
  `device.selectNext`). A light's brightness follows its dial.
- **Buttons.** Function cycles the eight buttons through Solo (blue), Arm (red), Mute (bright
  orange while the track is heard, dim yellow while muted) and Select (the track's colour, full
  for the selected track). The screen says which.
- **Track < >** select the previous or next track (`track.selectPrevious`,
  `track.selectNext`); Shift + Track jumps eight. The eight tracks the controls show are the
  Launcher's columns, and the bank follows the selection: selecting a track outside it moves
  the bank to the eight it is among.
- **Screen.** The stationary display shows the mode, the selected track and the device or the
  buttons' meaning; a turned encoder's pop-up shows the control and its new value.
- **Quitting** darkens the lights and takes the controller out of DAW mode.

## Not yet

- **Track colours.** No reading reports a track's own colour; the script takes the colour of
  the track's first clip (`project.launcher` gives a clip its track's colour when it has none),
  and white for a track without clips.
- **Send colours.** Live colours a send by its return track; Suhina's readings carry no return
  colour, so each send has a fixed colour.
- **Cue mode for Solo**, which Live's integration has, needs a cue-solo command Suhina does not
  have.
- Not tried on the hardware yet: whether the Track and Page lights take the host's colour, and
  the screen layouts' exact look.
