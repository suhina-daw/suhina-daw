# Golden renders of the Drum Enhancer

`renders_like_the_golden_files` (in `src/golden_tests.rs`) renders every scenario listed there and
compares it, sample for sample (within 1e-5), with the file of the same name here. The unit tests
check the stage behavior; these files catch any change in how the device sounds, so an
unintended change to the DSP shows up here.

Each scenario sets some controls, feeds a signal in blocks of 256 frames, and may move controls
part way through (a change splits its block):

- `defaults`: every control at its default (Soft Drive 20 %, Damp 9.2 kHz), a 110 Hz / 165 Hz
  stereo tone at 0.4.
- `hard-comp`: Comp on, Hard Drive at 80 %, Damp wide open, the same tone.
- `all`: Comp on, Medium Drive 60 %, Crunch 50 %, Damp 5 kHz, Transients +60 %, Boom 80 % at
  50 Hz with Decay 50 %, Dry/Wet 80 %, Output −3 dB, on noise over a 55 Hz sine.
- `changes`: the drive type, drive, Crunch, Damp, transients, Boom, Dry/Wet and Output changed
  while the tone plays.

All scenarios are at 48 kHz. Each file is little-endian 32-bit floats, left and right interleaved,
every n-th frame as the scenario says, so that no file is over 32 KB.

## Making the renders again

Only when a change to the sound is intended, and the spec says so:

```sh
SUHINA_BLESS=1 cargo test -p suhina-device-drum-enhancer renders_like_the_golden_files
```

A new scenario gets its file the same way; `every_scenario_has_its_own_file` fails while a
scenario has no file or a file no scenario.
