# Golden render of Subtractive

`default.f32` is a self-authored Suhina reference render: a fixed MIDI phrase through the default
Subtractive patch at 48 kHz, kept every 16 frames as interleaved little-endian f32 samples. It
contains no audio from another product.

The test in `src/golden_tests.rs` compares with a tolerance of 1e-6 per sample. To record the
reference again after an intentional sound change, run:

```sh
SUHINA_SUBTRACTIVE_BLESS=1 cargo test -p suhina-device-subtractive golden_tests
```
