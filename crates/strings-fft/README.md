# strings-fft (experimental evaluation)

An offline-only adapter around the vendored FFT bowed-string synthesis library from
[Viola Ex Machina](https://github.com/peastman/ViolaExMachina) by Peter Eastman, vendored under
LGPL-2.1-or-later at `third_party/viola-ex-machina-synth` (see its `VENDORED.md`, `LICENSE`,
`NOTICE` and `ATTRIBUTION.md`).

This crate exists to compare the FFT engine with `suhina-strings-core` before deciding whether to
replace anything. It is wired into `devices/violin`, `devices/viola`, `devices/cello` and `devices/double-bass`
through each device's Engine parameter (`Spectral` is the default for now, `Waveguide` selects
the physical core), with an engine switch resetting sounding state.
The upstream engine still allocates, uses an `mpsc` queue and seeds from the OS, so it is not
audio-thread safe yet.

Render the same phrase through both engines:

```sh
cargo run -p suhina-strings-fft --example compare -- /tmp/strings-fft-ab
```

This prints peak/RMS levels and writes `strings-core.wav` and `strings-fft.wav` for listening.
The tests cover finite, non-silent output at 48 kHz and resampled host rates.
