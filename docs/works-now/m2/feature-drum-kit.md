- Drum kits play: `device.addDrumKit` adds 128 pads, one for each MIDI key, in eight scrollable banks of
  sixteen; each pad is a chain with a Sampler at its note; a pad plays only its key and velocity range, a choke group cuts the other
  pads in it, and a sample dropped on a pad fills its Sampler with the pad's note and one-shot
  playback in one undo step, and a map selection fills the pads from the one dropped on.
  `pad.loadSample`, `pad.clear`, `pad.move`, `pad.copy`, `pad.swap` and `pad.layer` edit a pad's
  chain, and `pad.setNote`, `pad.setVelocityRange`, `pad.setChoke` and `pad.setOutNote` change a
  pad's trigger key, velocity range, choke group and outgoing instrument note, and `branch.rename`,
  `branch.setVolume`, `branch.setPan`, `branch.setMute` and `branch.setSolo`
  work on a pad as on any branch. Pads drag to move, copy, swap or (Alt/Option-drag) layer onto
  another pad in a nested instrument group, take MIDI effects before their instrument and
  instrument and effect drops, edit their trigger note and velocity range in the pad menu, clear
  in one step, send post-fader to up to four shared effect returns (`pad.addReturn`, `pad.setSend`)
  that hold built-in, `.sd`, Faust and plug-in effects,
  and are mixed in a collapsible pad mixer with names, levels, pan, mute, solo and sends. A pad
  can audition a replacement sample before accepting it as one undo step, and empty pads are
  skipped by the audio engine. A kit saves as a preset from its panel and comes back from the
  browser under **Instruments › Drum Kit**, samples, returns, sends and outgoing notes all; the
  row is also in search and quick-add, and a drop on empty track space makes a MIDI track with the
  default kit. Optional MIDI pad-controller bank sync and live MIDI pad follow are off by default
  under Settings › MIDI ([spec](../../spec/drum-kit.md)).
