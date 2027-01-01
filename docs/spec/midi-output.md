---
description: A track's MIDI output (MIDI To): where a MIDI track's notes also go, to a MIDI output port or another track's input, on which channel, with what timing, and the all-notes-off on stop and on a change
read_when: MIDI output, MIDI To, external synth, hardware synth, track.setMidiOutput, MIDI out port, sequencer track driving another track, note routing between tracks, all notes off
type: spec
status: current
last_verified: 2026-12-06
covers:
  - crates/engine/src/midi_out.rs
  - crates/engine/src/midi_out_tests.rs
  - crates/session/src/track_midi_out.rs
  - crates/session/tests/midi_output.rs
  - crates/ui/src/session/mixer_io.rs
---

# MIDI output (MIDI To)

A track that plays notes has a MIDI input (what it hears from controllers, ADR 0017) and a MIDI
output: where its notes also go, to an external port and channel or to another track's input.
Sources: the behaviour of track MIDI routing as public manuals describe it, the MIDI 1.0
specification for the messages, and our own tests. No code was taken from elsewhere.

## The choice

- **To:** *No output* (the default), another track that plays notes, or a MIDI output port. The
  chooser lists *No output*, then every other track by name, then the output ports there are
  now; a chosen port that is not there is listed as *(not connected)* and gets nothing until
  it is plugged in again. A port is found the same way as the inputs: the ports are looked at
  every 2 seconds, so a device plugged in later is found within seconds.
- **Channel:** 1 to 16, or *All channels*. A port gets the chosen channel; *All* sends each
  note on its own channel, which is channel 1 for a track's own clips and its controller
  notes. A track gets the notes whatever channel its input listens to with *All*; with a
  channel, only a track whose input listens to every channel or to that one takes them.
- **The channel reaches the destination's instrument:** notes sent to a track arrive at its
  instrument (built-in or plug-in) on the channel they were sent on: the chosen channel, or
  with *All* each note's own. Note-ons, note-offs, controllers, pitch bend and channel
  pressure are all carried on it. So several tracks can each play their own part of one
  multitimbral plug-in, one channel per track. A track that sends on with *All* keeps the
  channel its notes came in on. MIDI effects on the destination keep their notes per channel
  and key and pass the channel on with each note, so two senders on different channels never
  share a note in them (Pitch, and the transposition of `.sd` MIDI effects; the key and
  velocity ranges and sustain of an `.sd` MIDI effect still keep one state per key). A
  built-in instrument plays one part and ignores the channel.
- **Senders kept apart:** the destination holds each sent note by sender, channel and key,
  apart from its own clips' notes. When two senders hold the same key on the same channel, the
  second note-on plays the key again and the key sounds until the last of them lets go: one
  sender's note-off or all-notes-off never ends another sender's note, nor a note of the
  destination's own clips, and a note-off for a key the sender does not hold is dropped. The
  destination's own loop wrap or launch never ends a sent note: only its sender, a stop or a
  change of route does. The destination's own clips and controller input play on channel 1 as
  before.
- **Mute:** a muted track sends no new notes, to a port or a track; the note-offs of notes it
  already sent still go, so nothing hangs. Only the track's own mute counts: a solo on another
  track (the destination, say) leaves what a track sends alone, since the track sounds nothing
  itself when it has no instrument.
- **A deleted destination:** deleting the track a route goes to sets the sender's *To* to *No
  output* (its channel stays); undo brings both back. A track added later, which may get the
  deleted track's id, is never sent notes by accident, and a project file whose route names a
  track it does not hold reads that route as *No output*.
- **Copies:** copied or cut and pasted together, or duplicated together, a sender's copy sends to
  its destination's copy. A sender copied without its destination sends where the original
  does, while that track is there: once that track is deleted (or undone away) the copy has *No
  output*, even if it comes back or a new track takes its id, and pasted in another project it
  has *No output*.
- **No loops:** a track cannot send to itself, and a track whose own MIDI To leads back to this
  one (A to B to A, or through more tracks) is grayed out in the chooser and refused by
  `track.setMidiOutput`. A project file with such a loop is refused when it is opened.
- Where: the track's menu (*MIDI To*), in the Arrangement header's I/O row beside the MIDI
  input (*To*), and in the Launcher mixer's I/O section (*MIDI To* and its channel, two
  drop-downs; [UI](ui-session-view.md) › I/O section). A list longer than the window scrolls, with
  the wheel or the arrow keys (#1998). Saved with the project (`midi_output`: `{ "to": "none" | { "port": name } |
  { "track": id }, "channel": 1–16 or null }`, left out while it is *No output*); undo takes a
  change back.

## What is sent

- The notes the track plays after its MIDI effects: its clips' notes (arrangement and
  launcher), and the notes played through it from a controller while it is armed or monitoring,
  with controllers, pitch bend and channel pressure. Note-ons, note-offs (with the release
  velocity), control changes, pitch bend and channel pressure become MIDI 1.0 messages.
- A track with an instrument keeps playing it; its notes also go out. A track without an
  instrument and with an output sounds nothing itself (also with *Tone without instrument* on):
  the notes are for the destination.
- **Stop:** every held note gets its note-off, then an all-notes-off (controller 123) on the
  channel, so an external synth never hangs on a stop.
- **A change:** when a track's output changes (another port, track or channel, or none), where
  it went lets go of what it held: a port gets a note-off for each note the track still holds
  there, then an all-notes-off on the route's channel (with *All* on all 16), after the
  messages already sent to it; a track's instrument gets a note-off for each key the sender
  held on it (unless another sender holds it too). The same happens when the project is
  switched away from while it plays. When a port is closed because no track sends to it any
  more, or because it went away, each of its 16 channels gets an all-notes-off first.

## Timing

- The engine places every message on the frame of the block where its note falls, as for an
  instrument. A port's message is stamped with the time that frame is heard: when the block was
  rendered, on the live clock, plus the output's measured latency. A thread of the session's
  holds each message until its time and writes it then (it looks every half millisecond while
  a track sends to a port; it starts with the first such port and sleeps without waking while
  none is wanted), so
  the notes keep the spacing of their frames whatever the block size, and come out together with
  the audio of the same block. What is left is the port's driver and cable.
- A track's notes for another track play on that track in the same block, at the same frame:
  the sending track is one more of the tracks the destination waits for in a block, as a
  track waits for what plays into it, so the destination's chain starts once the sender's is
  done. A render is the same in every block size, and the destination sounds as if it played
  the notes itself. Messages on the same frame keep the order they were sent in, so a note-off
  and the same key's next note-on never swap; they come after the destination's own events
  of that frame.

## Commands

- `track.setMidiOutput` `{ track, to?, channel? }`: `to` is `"none"`, a port's name, or
  `"track:<id>"`; `"port:<name>"` names a port exactly as written, also a port called `none`,
  one whose name starts with `track:` or has spaces at its ends. `channel` 1 to 16 or 0 for
  every channel. A part left out stays.
- `midi.inputs` also lists the output ports there are (`outputs`: `name`, `id`, `sent` when a
  track sends to it, `open` when opening it for that worked).
- `project.tracks` shows each track's `midi_output`: `{ "to": "none" | port | { "track": id },
  "channel" }`.

## Not yet (TODO)

- **MIDI clock** in and out (start, stop, song position, 24 pulses a quarter note): the next
  order.
- **Automation and CC lanes out:** a track's automation of MIDI controllers sent to the port.
- Program changes and system exclusive out; a per-port latency offset.
- **A clip note's own channel:** notes in a clip carry a channel in the model, but a track's
  own clips play on channel 1 (with *All channels* too); only notes routed in keep theirs.
- **Ports a running program claims:** a track's MIDI To does not yet leave out an output port a
  running program (a controller's surface program) holds, so a track can be sent to a
  controller's light port.
