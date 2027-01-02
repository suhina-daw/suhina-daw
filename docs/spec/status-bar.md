---
description: The status bar - messages, counts, the pictures of the clip and of the device chain with their buttons, and the mixer's button with its menu
read_when: status bar, clip overview, device chain overview, clip view toggle, device view toggle, mixer button, mixer options, status-clip, status-devices, status-mixer
type: spec
status: current
last_verified: 2026-12-25
covers:
  - crates/ui/src/app/overviews.rs
---

# The status bar

Own design. A 28 px bar along the window's bottom. From the left: the last message, how many tracks
and scenes there are and when the project was backed up, then the parts below. In a window narrower
than 920 px the two pictures are left out, so the messages keep their room.

## The clip and its picture

- An **arrow button** shows the selected clip's editor in the detail area, and hides the area where
  it shows the editor already. It is lit while the editor is on show.
- The **picture** beside it is the whole clip: a MIDI clip's notes, from the lowest pitch it uses to
  the highest, or an audio clip's file as a waveform, in the clip's color. It is empty with no clip
  selected. A click on it shows the editor.
- While the editor is on show, a **frame** marks the part of the clip in view. Dragged, it scrolls
  the editor; pressed outside the frame, the frame's middle comes to the pointer.

## The devices and their picture

- An arrow button does the same for the selected track's devices, whose track is named beside it, the
  picture right after the name.
- The picture is the track's device chain as the detail area draws it, made small: every panel with
  its knobs, curves and displays in the theme's own look, the whole chain in the picture however
  long it is. A plug-in has the sliders of its panel in it, not its own window's look. It is there with
  the detail area closed too. It is drawn again when the project, the track or the theme changes or a
  plug-in starts, stops or lists its parameters, once the button of a drag is let go, and at most four times a second;
  meters and other displays of what plays stand still in it. Screen readers encounter the controls
  only in the actual device panels.
- The pointer over a device lights and names it. A click on it shows the devices, picks that one and
  brings it into view. A right-click lists every device by name.
- While the devices are on show and wider than the area, a frame marks the part in view, and a drag
  of it scrolls the chain. With the devices stacked in a column there is no frame.

## The mixer's button

- The button with three faders shows or hides the mixer of the view on show, as Shift+M does
  (`view.mixer`), and is lit while it is on. Each view has its own: the Arrangement view's is hidden
  until it is first shown (`arrangement_mixer`), the Launcher view's shows until it is hidden
  (`launcher_mixer`), and its slots have the room then.
- The arrow beside it opens a menu of what the strips of both views show: **Inputs and outputs**
  (`session_mixer_io`, as the I/O button over Main's strip), **Inserts** (`mixer_inserts`) and
  **Sends** (`mixer_sends`), and, under a line, **Insert numbers** (`mixer_insert_numbers`): the devices'
  places before their names. The fader has the room of what is left out. The menu stays open while
  its boxes are ticked.
