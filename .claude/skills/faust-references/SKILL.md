---
name: faust-references
description: How to use the Faust reference renders in `crates/dsp/reference` as an independent DSP oracle - writing a `.dsp`, adding a render scenario, comparing a Rust block against the fixture, and keeping Faust out of the build. Use when adding or changing a DSP block in `crates/dsp`, when checking a filter, shaper or dynamics block against a second implementation, or when a Faust reference fixture needs regenerating.
---

`crates/dsp/reference/README.md` describes the setup and the current scenarios; this skill is
the procedure. The short version: a `.dsp` is a second implementation of a block, and a rendered
`.f32` fixture is what the Rust block must match. The reference is written by hand and rendered
by a developer; it is never built, linked or run by Suhina.

## When to use it

Use it for a formula-shaped block in `crates/dsp`: a filter, a shaper, a dynamics curve, an
oscillator, a delay. The check works best when the two implementations use different
realizations of the same transfer function, because that catches coefficient and state-update
mistakes, not just transcription.

Do not use it for device graph wiring or `.sd` behaviour (device-sdk tests own that), for engine
playback (`suhina-engine` owns that), or for anything that has to run in the app. Faust is a
development tool.

## The boundary

These reference renders use an installed C++ Faust compiler that no Cargo build, test or CI job
runs. They add no Faust dependency to `Cargo.toml`, `build.rs`, `deny.toml`, CI or the app; the
test that reads a fixture may use an existing internal test-support dev-dependency. The committed
artefacts are the `.dsp`, the scenario in the render script, the `.f32` fixtures and the test that
reads them. Generated C++ and binaries go to `target/faust/`, which is ignored.

The C++ Faust compiler is the oracle for these renders. The faust-rs pinned in
`crates/plugin-host` for Faust devices is a separate use with its own decision,
[ADR 0043](../../../docs/decisions/0043-faust-devices.md); it does not move these references onto
faust-rs.

## Adding a reference

1. Read the Rust block and its tests, then write down the design in words: the transfer function,
   the state it keeps, the parameter ranges and units.
2. Write `crates/dsp/reference/<block>.dsp` from that design. Do not transcribe the Rust code line
   by line: a different realization (direct form against state space, one topology against
   another) is what makes the comparison worth having. Expose the parameters as `hslider`s so the
   scenario can set them.
3. Add the scenario to `SCENARIOS` in `scripts/faust_render.py`: input, amplitude, frequency,
   frames, outputs, sample rate and parameters. Name it `<block>-<response>-<input>`.
4. Render it:

   ```sh
   python3 scripts/faust_render.py <name>
   ```

   If Faust is not installed, do not install it as part of the build. Set `FAUST`, `CXX` or
   `FAUST_PREFIX`, or leave the fixture alone and say that it was not regenerated.
5. Write the test in `crates/dsp/tests/faust_reference.rs`, or in a new
   `crates/dsp/tests/<block>_reference.rs` when the file grows. Read the fixture directly: do not
   use `assert_golden_f32` or `SUHINA_BLESS`, because a bless would replace the reference with the
   implementation under test.
6. Compare it. For a sample golden, run the same input through the Rust block, cast the render to
   `f32`, and assert the worst absolute error against a stated tolerance. Start at `1e-7` for an
   `f32` fixture and widen only with a reason in the comment. For a nonlinear or time-varying
   block, use a measurement golden instead: render the scenario, measure the properties that
   matter (THD at each drive level, gain reduction, attack time), and compare a text table with
   tolerances. Do not demand sample equality where the topologies intentionally differ.
7. Run it and check that it can fail:

   ```sh
   cargo test -p suhina-dsp
   ```

   Move the Rust cutoff, Q or curve slightly and confirm the test fails by more than the tolerance.
   A reference test that cannot fail is not a test.
8. Record the fixture in the table in `crates/dsp/reference/README.md`, and note the Faust version
   when you regenerated it.

`crates/dsp/reference/svf.dsp` with `crates/dsp/tests/faust_reference.rs` and the
`svf-lowpass-impulse` scenario is the worked example: a direct-form biquad against the
topology-preserving Rust SVF.

## Comparing fairly

- Match precision. Render with `-double` and `-DFAUSTFLOAT=double` (the compile command in
  `scripts/faust_render.py` sets both) and cast once at the boundary; do not compare an `f64`
  filter with an `f32` one.
- Disable or match parameter smoothing. Fix the parameters for the whole render, or test the
  smoother separately.
- Handle denormals the same way. The Rust blocks flush them; Faust does not. Keep the scenario
  above the denormal range or flush both sides.
- The renderer has impulse, sine, DC, noise and silence. Add a source only when a scenario needs
  it, and keep it deterministic.
- One fixture is one scenario, not a sweep. For a response curve, render several points or use a
  measurement table.

## Never

- Commit `target/faust/`.
- Make `cargo test` invoke Faust.
- Bless a Faust fixture, or regenerate one from the Rust side.
- Copy the Rust code into the `.dsp` line by line.
- Add the C++ Faust compiler or a reference render to the dependency list, `deny.toml` or CI. If
  a generated artefact ever ships, that is a separate decision with its own licence record.

## Before finishing

The checks of `working-on-suhina` apply. For this work:

```sh
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --no-fail-fast
python3 scripts/license_header.py --check
```

No `cargo deny` unless `Cargo.lock` changed, and it does not change for a reference render.
