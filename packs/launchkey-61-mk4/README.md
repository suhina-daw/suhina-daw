# Launchkey 61 MK4 — Suhina's surface program

The Launchkey 61 MK4 as a Suhina surface program: the 2x8 pad grid as a clip launcher or the
selected clip's 16-step sequencer, the pad bank and Scene Launch buttons, the Function button's
Stop/Mute/Solo pages for the lower pad row, the eight faders and their buttons, the ninth fader
and its button, the Track buttons and Shift banking, the eight encoders in Plugin, Mixer, Sends
and Transport modes, the transport and workflow buttons, the selected track and each encoder's
name and value on the screen, and feedback on every LED.

Suhina ships it: the manifest, the script, this README and `LICENSE-CC0.txt` ride inside the
executable and unpack into the library's `Scripts/MIDI/launchkey-61-mk4/` folder, and the app
installs the program into its extensions store so the port scan starts it for the device it
names (`docs/spec/shipped-scripts.md`).

## Where the knowledge comes from

Suhina's own, written from public documentation alone — the repository's clean-room rules:

- **Novation's public *Launchkey MK4 Programmer's Reference Guide*, Version 3.0**: the DAW mode
  handshake (Enable DAW Mode `9Fh 0Ch 7Fh`, Disable DAW Mode `9Fh 0Ch 00h`), the Control Change
  map of the buttons, encoders and faders, the pad notes and their color channels, the color
  palette and the custom-color SysEx, the screen's configure and text messages, the mode reports
  on Channel 7, the DAW/standalone Drum mode routing (CC 84) with the Drum pads' report channel
  and LED indices, and the buttons' and fader buttons' Control Changes on Channel 1.
- **Novation's public *Launchkey 61 User Guide***: the physical layout, the default DAW control
  modes (pads DAW, encoders Plugin, faders Volume, fader buttons Arm), the Track buttons and
  their Shift banking, the Faders and their ninth main fader, the fader buttons' Select and Arm
  modes, the transport and workflow semantics, the pad bank buttons, Scene Launch, the Function
  button's lower-row pages, the encoder modes, and the Shift + DAW pad Clip/Sequencer pad modes
  with their 16-step, Pad Up/Down-paged layout.

The pads' notes in DAW layout are 96–103 on the upper row and 112–119 on the lower, on MIDI
channel 1; the encoders are CC 21–28 and the faders CC 5–13 on MIDI channel 16; the buttons,
the fader buttons among them, are CC on MIDI channel 1. The script claims only the controller's
DAW interface:
the `*Launchkey MK4*DAW*` names on macOS and Linux, and the second `MIDIIN2`/`MIDIOUT2`
interface (including the `LKMK4` name) on Windows, so the keyboard and the regular MIDI port
stay with Suhina's armed tracks. The Drum pads take the DAW Drum layout (`B6 54 01`), so the
script owns their colors and forwards their notes to the armed track (and the capture buffer)
through `midi.play`.

No part of it comes from another product's code, content or script. Suhina's own content:
**CC0-1.0** (the SPDX line in `script.lua`; `license` in `extension.json`; the full text in
`LICENSE-CC0.txt`). Suhina has no affiliation with Novation or Focusrite, and the name says what
hardware the script is for — no endorsement.

## What it wires, and what it does not yet

On its ports opening the script enters DAW mode, sets the pads to the DAW layout, the encoders to
Plugin and the faders to Volume, and reports the 2x8 Launcher window (`surface.setWindow`);
unplugging clears the outline (`surface.clearWindow`), switching to another project reports the
new project's window, and quitting sends the controller's own reset and leaves DAW mode. When
two controllers are connected, each one's feedback goes to the output paired with the input that
sent the last message.

- **Pads**: the upper row launches the upper scene of the two-row window, the lower row the
  lower one, and a second press on a playing or queued clip stops its track. A slot with a clip
  shows the clip's exact color through the pads' custom-color SysEx; a queued clip blinks green on
  the beat, a playing one pulses green, and a slot whose take records pulses red. The Pad Bank buttons move
  the window one scene at a time, and Scene Launch launches (or stops) the upper scene; Shift +
  Scene Launch stops every clip.
- **Drum mode**: Shift + the Drum pad puts the pads in the controller's Drum layout, and the
  screen says `Pad Mode` / `Drum`. The script takes the DAW Drum layout (`B6 54 01`): the pads
  light in the selected track's color (or the first armed track's when the selection has no
  color) and brighten under a press, and their notes go to the
  armed track's instrument and the capture buffer through `midi.play`, so they play and record
  like the keyboard. Polyphonic aftertouch is not forwarded yet. The other pad choices name
  themselves the same way: `User Chord`, `Custom 1` to `Custom 4`, `Arp Pattern` and `Chord
  Map`. The device's own pad-mode display takes the DAW page's name too, `Clip` or `Sequencer`.
- **Sequencer**: Shift + the DAW pad (the bottom-left pad, pad 9) turns the 16 pads into the selected
  clip's 16-step editor, and each further Shift + DAW press returns to the launcher or the editor
  again. The device reports the DAW pad on Channel 7 as its pad-mode report (CC 29, value 2) on
  every press, and the script toggles its two pages on that report (it accepts the pad's own note
  too, if a firmware sends it). Each pad is a step of the chosen grid, a sixteenth of a beat at
  first; a step with a note takes the clip's color, an empty step is dark, and Pad Up and Pad
  Down page through a clip longer than a page, and a step past the clip's end stays unwritten. A
  press takes out the notes that
  start at that step, or adds the last chord played on the keyboard (the keys still down at its
  newest press, even after they are let go) on the selected track with the pad's velocity and
  sounds it through that track's instrument; the chord stays the entry key until another key is
  played, so a drum note or a chord can be placed on several steps, and with no key played yet
  the step takes the nearest note's key (C3 for a clip with no notes). A note the session refuses
  is not sounded, and the screen says why. A step pressed while a blank slot's clip is being made
  waits for it at the beat and length of the grid it was pressed on. Shift + a step selects it
  for the note editor instead of toggling it: encoders 1 to 4 change the step's velocity, its
  length in steps, its fine length in tenths of a step, and its nudge from -20% to +70% of a
  step, and Shift + Pad Up/Down moves the selected step; a length stops at the clip's end from
  the note's own beat. Releasing Shift ends the editor, and another clip starts it cleared.
  Function + a step copies the notes that start there (`Copied`) and the next step presses
  paste them (`Pasted`), keeping their length, key and velocity; releasing Function ends the
  copy. Function + Pad Up doubles the clip's length and extends its loop and writes its notes
  again in the second half, with the Transport encoders too; Function + Pad Down cycles the step
  grid through 1/16, 1/8, 1/4 and
  1/2 of a beat, and the screen names the grid. Scene Launch opens the clip select page: the pads show the window's
  clips in their colors and empty slots red, a pad picks a notes clip (or an empty slot) and
  returns to the step editor, and Scene Launch again goes back without choosing; an audio clip
  is left alone. The selected clip opens in
  Suhina's piano roll. An empty selected Launcher slot gets a new clip when the sequencer opens;
  selecting a blank slot later leaves it empty until a step pad is pressed, which makes the clip
  and writes that step in; deleting the clip does not make another.
  With no slot or clip selected, the selected track's first clip is taken. An audio clip or slot
  is left alone. In the Launcher, Play launches that clip and Stop stops its track; in the
  Arrangement, Play and Stop keep the transport's meaning even while the pads show the
  sequencer. The screen says `Pad Mode` and `Clip` or `Sequencer`.
- **Lower-row pages**: Function cycles Clip, Stop, Mute and Solo. Stop stops the track's clip,
  Mute and Solo toggle the track, and the pads show the state in red, yellow and blue; the
  Function button takes the page's color, and the screen says `Lower row` with `Clip`, `Stop`,
  `Mute` or `Solo`. In the sequencer it says `Lower row` / `Step editor`, as the lower row is
  the step editor then, and holding it gives Pad Up the clip doubling, Pad Down the step grid
  and the step pads the copy and paste.
- **Faders**: the first eight set the eight tracks' volume, the ninth the main output, and a
  move shows the track's name and its level in dB on the screen (Main for the ninth). The fader
  buttons are in Arm mode at first: they toggle record arm and light red. The ninth fader button
  switches them to Select mode, where they select tracks and light each in its track's color,
  the selected one white, and the screen says `Fader buttons` with `Arm` or `Select`. Each move
  is one undo step.
- **Track buttons**: previous and next select tracks; Shift + Track moves the eight-track bank
  by eight and shows the new range (`Tracks`, `9-16`). The pad window and the mixer bank follow
  the selected track.
- **Encoders**: Plugin turns the selected device's panel dials in banks of eight, the Encoder
  Bank buttons page the bank (the screen says `Bank` and the range), and Shift + Encoder Bank
  steps to the previous or next device (the screen names the track and the new device). Mixer
  paging says `Mixer` with `Volume` or `Pan`, and Sends paging `Sends` with the return's name.
  A device's switches and lists follow its dials in the same banks, so a toggle is turned past
  the middle and a list or stepped value rounds to its steps.
  Mixer pages track volume and pan, and Sends pages the eight tracks' sends to each return; the
  Encoder Bank buttons page the returns, and a track with no send to the shown return gets one
  when its encoder turns. Each return's turns make one undo step, so another send is another.
  Transport gives the eight encoders the Arrangement: playhead scrub (the screen shows bar and
  beat), horizontal zoom, vertical zoom of the selected track, loop start, loop end, marker
  selection, and tempo; each scrub detent adds its beat even before the engine publishes the
  one before, and Pad Up adds a marker at the playhead unless the sequencer's Function turned it
  into the clip doubling. Each encoder's screen shows its
  value; the zoom screens show points per beat and the selected track's height, with In or Out
  until the window reports them.
- **Screen**: the selected track's name and volume, with M/S/R for mute, solo and record arm,
  on the stationary two-line display; a track change brings it up as a temporary display.
  Each encoder's own three-line display shows the track's name, an abbreviated parameter name and
  the value as the knob turns; Mixer and Sends page the tracks, and Transport shows the tempo on
  its eighth encoder.
- **Transport and workflow**: Play, Stop, Record and Loop act on the transport — except in the
  sequencer, where Play launches the selected clip and Stop stops its track; in the Arrangement
  the sequencer's Play and Stop still act on the transport. In the Launcher, Record records the
  selected empty slot (`clip.record`), and pressing it again once that take is running launches
  the take, as a pad on the slot would; in the Arrangement it records the arrangement. Shift +
  Play pauses where it is and
  Play resumes; a quick second Stop returns to the start. Metronome toggles the click; Undo and
  Shift + Undo run undo and redo. Changing an encoder mode names it on the screen. Capture MIDI makes a clip in the selected empty Launcher slot of the selected
  MIDI track from the notes the keyboard played in the last eight bars, keeping their played
  timing; its light is on while there are notes to take, and a refused capture says why on the
  screen.
  Quantise quantizes the selected MIDI clip's notes to a 1/16 grid at 100%, starts only, as the
  piano roll's default does; its light is on while a MIDI clip is selected, and a refused
  quantise says why on the screen. The Play, Stop,
  Record, Loop, Metronome, Undo, Capture and Quantise lights follow the session.
- **Scale**: when the project's scale is major, minor, dorian, mixolydian, lydian, phrygian or
  locrian, the script sends its root and type to the device (Channel 7, CC 61 and 62), so Chord
  Map and Arp follow the project's key. The device's own scale switch is left where the player
  put it, and a mode outside those seven is left to the device until its protocol values are
  confirmed.
- **Encoder bank order**: the device's own Plugin, Mixer, Sends and Transport modes are followed
  through its Channel 7 report; Custom modes are left to the user.

Not yet: the Custom encoder and pad modes, and aftertouch. Scene Launch is green while its scene
plays and white when it has clips, rather than the scene's own color.
