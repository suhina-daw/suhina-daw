- Drum kits play: `device.addDrumKit` adds 128 pads, one for each MIDI key, in eight scrollable banks of
  sixteen; each pad is a chain with a Sampler at its note; a pad plays only its key and velocity range, a choke group cuts the other
  pads in it, and a sample dropped on a pad fills its Sampler with the pad's note and one-shot
  playback, and a map selection fills the pads from the one dropped on. `pad.setNote` and `pad.setChoke` change a pad's note and choke group, and
  `branch.rename`, `branch.setVolume`, `branch.setPan`, `branch.setMute` and `branch.setSolo`
  work on a pad as on any branch ([spec](../../spec/drum-kit.md)).
