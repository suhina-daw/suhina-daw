# Golden renders of Drum Synth

`renders_like_the_golden_files` (in `src/golden_tests.rs`) renders every scenario listed there and
compares it, sample for sample (within 1e-5), with the file of the same name here. The unit tests
check the voice behaviour; these files catch any change in how the voices sound, so an unintended
change to the DSP shows up here.

Every scenario triggers one note at 48 kHz with the selected voice and settings, in blocks of 256
frames, and keeps every n-th frame of both channels:

- `kick-default`, `kick-tight`, `kick-deep`: the Kick at its defaults, a tight short hit with
  click and drive, and a low long hit with a wide sweep and dark tone.
- `snare-default`, `snare-crisp`, `snare-fat`: the Snare at its defaults, a bright noisy hit, and
  a low body-heavy hit.
- `hihat-default`, `hihat-tight`, `hihat-open`: the Hi-hat at its defaults, a short bright hit,
  and an open long hit with the metallic bank more prominent.
- `clap-default`, `clap-tight`, `clap-wide`: the Clap at its defaults, two close bursts with a
  narrow band, and six wider-spaced bursts with a long tail and a wide band.
- `tom-default`, `tom-high`, `tom-low`: the Tom at its defaults, a high skin-noisy hit, and a low
  long hit with a wide bend and no skin noise.
- `cymbal-default`, `cymbal-bright`, `cymbal-dark`: the Cymbal at its defaults, a brighter
  ring-modulated hit with more noise, and a dark long bank-only hit.

Each file is little-endian 32-bit floats, left and right interleaved, so that no file is over
32 KB.

## Making the renders again

Only when a change to the sound is intended, and the spec says so:

```sh
SUHINA_BLESS=1 cargo test -p suhina-device-drum-synth renders_like_the_golden_files
```

A new scenario gets its file the same way; `every_scenario_has_its_own_file` fails while a
scenario has no file or a file no scenario.
