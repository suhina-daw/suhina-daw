# strings-fft

Adapter around the vendored FFT bowed-string synthesis library from
[Viola Ex Machina](https://github.com/peastman/ViolaExMachina) by Peter Eastman, vendored under
LGPL-2.1-or-later at `third_party/viola-ex-machina-synth` (see its `VENDORED.md`, `LICENSE`,
`NOTICE` and `ATTRIBUTION.md`).

The Violin, Viola, Cello and Double Bass devices use this engine directly as their only engine.
The Suhina changes in the vendored source preallocate the audio-path buffers and FFT plans, seed
the noise and drift streams deterministically, make reset synchronous, and keep simple four-voice
polyphony enabled. See `third_party/viola-ex-machina-synth/VENDORED.md` for the complete list.

Render the same phrase through both engines for comparison:

```sh
cargo run -p suhina-strings-fft --example compare -- /tmp/strings-fft-ab
```

This prints peak/RMS levels and writes `strings-core.wav` and `strings-fft.wav` for listening.
The tests cover finite, non-silent output at 48 kHz and resampled host rates, deterministic
rendering, synchronous reset silence and polyphony.
