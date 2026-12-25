# Golden render of Double Bass

`default.f32` is a self-authored Suhina reference render: a fixed MIDI phrase through the
Double Bass on the Waveguide engine at 48 kHz, kept every 16 frames as interleaved little-endian f32 samples. It contains no
audio from another product; the model synthesizes every sample.

The test in `src/golden_tests.rs` compares with a tolerance of 1e-5 per sample, so small
differences between platforms' math libraries do not fail it while an intentional or accidental
change to the sound does. To record the reference again after an intentional sound change, run:

```sh
SUHINA_DOUBLE_BASS_BLESS=1 cargo test -p suhina-device-double-bass golden_tests
```
