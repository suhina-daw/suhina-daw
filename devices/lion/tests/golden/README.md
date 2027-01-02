# Golden renders of Lion

`renders_like_the_golden_files` (in `src/golden_tests.rs`) renders every scenario and compares it,
sample for sample (within 1e-6), with the file of the same name here. The device's tests check
what Lion must do; these catch any unintended change in how it sounds.

Each scenario sets some controls, feeds a signal in blocks of 256 frames, and may move a control
part way through (a change splits its block):

- `defaults`: every control at its default (Multi Band, Soft Sine at Amount 0), at 48 kHz.
- `single-soft-sine`: Single routing with Soft Sine at Amount 50 %, Drive +12 dB, Tone +30 % and
  Color Compensation on.
- `filter-morph`: the stage's Morph filter at 20 % over noise.
- `feedback`: the Single path with Feedback 50 %, a 20 ms delay, its gate off, and a short impulse.
- `modulated`: an LFO driving Output through the modulation matrix.
- `changes`: the shaper type, Amount, Dry/Wet and Output changed while a tone plays.

`every_stock_preset_renders_like_its_golden_file` also renders the twenty stock presets in
`presets/lion/` through a tone-and-noise bed for 0.6 s at 48 kHz, one `preset-<name>.f32` file
each (ADR 0014 › 5).

Each file is little-endian 32-bit floats, left and right interleaved, every n-th frame as the
scenario says, so no file is too large.

## Making the renders again

Only when a change to the sound is intended, and the spec says so:

```sh
SUHINA_BLESS=1 cargo test -p suhina-device-lion renders_like_the_golden_files
SUHINA_BLESS=1 cargo test -p suhina-device-lion every_stock_preset_renders_like_its_golden_file
```

A new scenario gets its file the same way; `every_scenario_has_its_own_file` fails while a
scenario has no file or a file no scenario.
