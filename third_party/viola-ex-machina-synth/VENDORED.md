# Viola Ex Machina synth library

Source: the `synth` crate of [Viola Ex Machina](https://github.com/peastman/ViolaExMachina) at
commit `5ddfdaae519b062b5be6d9be662f16e388961e30` (2026-05-24).

Licence: GNU Lesser General Public License, version 2.1 or any later version, as stated in every
source file's header. The full licence text is `LICENSE` beside the crate. It is compatible with
Suhina's GPL-3.0-or-later under LGPL-2.1 § 3 and AGENTS.md rule 10.

## What is kept

- `synth/`: `Cargo.toml`, `README.md`, `src/**` (including the FLAC data files), and `tests/**`.
- The plugin wrapper, AU wrapper, build tooling and submodule are not copied. Suhina's
  `suhina-strings-fft` crate wraps the synthesis library for the Violin, Viola, Cello and Double
  Bass devices and the offline comparison example.

## Local changes (2026-12-25; playback follow-up 2026-12-28)

Upstream formatting was normalized to rustfmt, and the following local changes were made for
Suhina's real-time device path and test suite. Each modified source or test file carries a dated
modification notice in its header; the full list is here:

- `random.rs`: added `Random::seeded(u32)` and `Random::reset(u32)`; the runtime constructs
  every director, division and instrument with deterministic seeds instead of OS entropy.
  `Random::new()` keeps its upstream fresh-OS-seed behavior for callers that use it; mapped
  `get_uniform()` from the top 24 bits so the result stays strictly below 1.0, and guarded
  `get_indices()` against an empty range or zero count. `tests/test_random.rs` uses explicit
  seeds and adds a bound test.
- `director.rs`: removed the `mpsc` message queue and `Message` type; control methods are direct
  calls. `Director::new(instrument_type, instrument_count)` preplans every inverse FFT size the
  instrument can reach, parses the embedded FLAC once, and preallocates all division storage.
  Added allocation-free synchronous `Director::reset()`, immediate `choke()`, and direct control
  setters. Division transitions are bounded by a preallocated capacity, divisions reset from
  deterministic seeds, and `parse_flac` returns silence instead of panicking on malformed data.
  Reset preserves global controls including pitch bend and resets Tremolo state safely.
  Vibrato amplitude comes from the requested cents calibration without envelope scaling.
  A division keeps the articulation each note started with for its transitions, volume,
  frequency, bow position, noise and release, so changing the director articulation does not
  alter held notes. Note-off evaluates the current envelope transitions before adding the
  release, so a short bowed note between two periodic updates still sounds.
- `instrument.rs`: preallocated output, spectrum, scratch and decaying-note storage for every
  possible note period; limited decaying tails to a fixed pool of eight per instrument; clamped
  frequency and period to the preallocated capacity (2048 frames for Bass, covering its lowest
  key at -2 semitones and 130 cents vibrato); added allocation-free `Instrument::reset()`.
  Vibrato modulation is symmetric in cents and applies to every key, including the lowest.
  Pizzicato and ColLegno note-ons always start a new note, including on the same key, and hand
  off the unread output samples and spectrum to a decaying tail slot immediately so the new
  pluck starts at once while the old tail finishes naturally.
- `reverb.rs`: added allocation-free `Reverb::reset()` and replaced `println!` error paths with
  silent safe fallback.
- `resampler.rs`: replaced assertion panics in runtime conversions with safe fallbacks.
- `filter.rs`: upstream formatting normalized to rustfmt; no behavior change.
- `Cargo.toml`: added `license = "LGPL-2.1-or-later"` for Cargo's metadata and `cargo-deny`; the
  upstream manifest has no `license` field.
- `tests/`: formatting normalized to rustfmt; `test_random.rs` uses deterministic seeds and adds
  a bound test, and `test_reverb.rs` uses fixed seed input so its result is repeatable. Every
  modified test file carries the dated modification notice.

`Random::new()` still uses `getrandom` for callers that request OS entropy; no runtime path
calls it, and the vendored tests use deterministic seeds.

## Intended use and bounds

`suhina-strings-fft` is used by the Suhina Violin, Viola, Cello and Double Bass devices. The
engine always enables the upstream four-division polyphony (simple four-voice polyphony), seeds
its runtime streams deterministically, resets synchronously, and performs no allocation, locking,
logging or I/O while processing or handling events. Event handling and `generate` use the
preallocated state built by `Director::new`.

## Updating

Copy the same paths from a newer upstream commit, keep the licence headers and text, update the
commit and date above, reapply the Suhina changes listed above, and re-run the `suhina-strings-fft`
tests and comparison example.
