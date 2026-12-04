- **MIDI To:** a track that plays notes also sends them, after its MIDI effects, to a MIDI output
  port or to another track's input, on a channel or all of them; a loop between tracks is refused,
  a port's messages leave when their frame is heard, the destination track plays the notes in
  the same block, a muted track sends no new notes, and a stop or a change ends every note it
  held (`track.setMidiOutput`, `docs/spec/midi-output.md`). MIDI clock
  and CC automation out are still to come.
