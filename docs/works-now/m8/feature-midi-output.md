- **MIDI To:** a track that plays notes also sends them, after its MIDI effects, to a MIDI output
  port or to another track's input, on a channel or all of them; a loop between tracks is refused,
  a port's messages leave when their frame is heard, and a stop or a change sends all-notes-off
  (`track.setMidiOutput`, `docs/spec/midi-output.md`). MIDI clock
  and CC automation out are still to come.
