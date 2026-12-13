- Drum kits play: `device.addDrumKit` adds 128 pads, one for each MIDI key, in eight scrollable banks of
  sixteen; each pad is a chain with a Sampler at its note; a pad plays only its key and velocity range, a choke group cuts the other
  pads in it, and a sample dropped on a pad fills its Sampler with the pad's note and one-shot
  playback in one undo step, and a map selection fills the pads from the one dropped on.
  `pad.loadSample`, `pad.clear`, `pad.move` and `pad.copy` edit a pad's chain, and
  `pad.setNote` and `pad.setChoke` change a pad's note and choke group, and `branch.rename`,
  `branch.setVolume`, `branch.setPan`, `branch.setMute` and `branch.setSolo`
  work on a pad as on any branch. A kit saves as a preset from its panel and comes back from the
  browser under **Instruments › Drum Kit**, samples and all; the row is also in search and
  quick-add, and a drop on empty track space makes a MIDI track with the default kit
  ([spec](../../spec/drum-kit.md)).
