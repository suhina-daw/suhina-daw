# strings-fft

Adapter around the vendored FFT bowed-string synthesis library from
[Viola Ex Machina](https://github.com/peastman/ViolaExMachina) by Peter Eastman, vendored under
LGPL-2.1-or-later at `third_party/viola-ex-machina-synth` (see its `VENDORED.md`, `LICENSE`,
`NOTICE` and `ATTRIBUTION.md`).

The Violin, Viola, Cello and Double Bass devices use this engine directly; it is their only
engine for now. The upstream engine still allocates, uses an `mpsc` queue and seeds from the OS,
so it is not yet audio-thread safe or deterministic.

Render the same phrase through both engines for comparison:

```sh
cargo run -p suhina-strings-fft --example compare -- /tmp/strings-fft-ab
```

This prints peak/RMS levels and writes `strings-core.wav` and `strings-fft.wav` for listening.
The tests cover finite, non-silent output at 48 kHz and resampled host rates.
