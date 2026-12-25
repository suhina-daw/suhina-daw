# Viola Ex Machina synth library

Source: the `synth` crate of [Viola Ex Machina](https://github.com/peastman/ViolaExMachina) at
commit `5ddfdaae519b062b5be6d9be662f16e388961e30` (2026-05-24).

Licence: GNU Lesser General Public License, version 2.1 or any later version, as stated in every
source file's header. The full licence text is `LICENSE` beside the crate. It is compatible with
Suhina's GPL-3.0-or-later under LGPL-2.1 § 3 and AGENTS.md rule 10.

## What is kept

- `synth/`: `Cargo.toml`, `README.md`, `src/**` (including the FLAC data files), and `tests/**`.
- The plugin wrapper, AU wrapper, build tooling and submodule are not copied; Suhina's
  `suhina-strings-fft` crate wraps the synthesis library directly for offline A/B evaluation.

## Local changes

- `Cargo.toml`: added `license = "LGPL-2.1-or-later"` for Cargo's metadata and `cargo-deny`; the
  upstream manifest has no `license` field. No Rust source or data file is changed.

## Intended use and known gaps

`suhina-strings-fft` is used by the Suhina Violin, Viola, Cello and Double Bass devices. The
upstream engine is not yet suitable for Suhina's audio callback: `Director` polls an `mpsc`
channel and allocates/resizes buffers inside `generate`, and its `Random::new` seeds from the
OS, so renders are not deterministic. These are known limitations of this vendored copy.

## Updating

Copy the same paths from a newer upstream commit, keep the licence headers and text, update the
commit and date above, and re-run the `suhina-strings-fft` tests and comparison example.
