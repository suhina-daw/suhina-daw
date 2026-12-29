# Faust reference renders

Development-only references for `crates/dsp`: each `.dsp` is a second implementation of a
block, and `scripts/faust_render.py` turns it into the golden files under
`crates/dsp/tests/golden/`. Nothing here is built by Cargo, shipped, or required by CI.

The point is a correctness check with an independent realization. `svf.dsp`, for example, is the
direct-form biquad that the same bilinear transform gives, while `crates/dsp/src/svf.rs` runs the
topology-preserving state-space form. The two have the same transfer function, so their impulse
responses must agree sample for sample within the output f32 rounding; the render itself keeps
parameters, input and filter state in `f64`.

## Files

| File | What it is |
|---|---|
| `render.cpp` | A Faust architecture that renders one scenario to raw little-endian f32 on stdout. It is written for this folder, not copied from Faust: the architecture section of the files Faust ships may not be modified under their licence. |
| `svf.dsp` | The low-pass response of `SvfCoefficients::lowpass` as a direct-form II biquad. |
| `../tests/golden/*.f32` | The rendered fixtures. Interleaved 32-bit floats, the channels, sample rate and parameters of the scenario that wrote them. |

## Regenerating

Faust 2.95.5 from Homebrew was used for the current fixtures; the `c++` on the machine must find
the Faust headers under `$(brew --prefix faust)/include`. Set `FAUST`, `CXX` or `FAUST_PREFIX` to
use other installs.

```sh
python3 scripts/faust_render.py                       # every scenario
python3 scripts/faust_render.py svf-lowpass-impulse   # one
```

The script writes the generated C++ and binaries under `target/faust`, so they never enter git.
The scenarios live in `scripts/faust_render.py`; this table is their description:

| Fixture | DSP | Input | Outputs | Sample rate | Frames | Parameters |
|---|---|---|---|---|---|---|
| `svf-lowpass-impulse.f32` | `svf.dsp` | impulse | 1 | 48000 | 4096 | `cutoff=1000`, `q=√0.5` |
| `svf-lowpass-impulse-192k.f32` | `svf.dsp` | impulse | 1 | 192000 | 4096 | `cutoff=1000`, `q=√0.5` |
| `svf-lowpass-impulse-352k8.f32` | `svf.dsp` | impulse | 1 | 352800 | 4096 | `cutoff=1000`, `q=√0.5` |
| `svf-lowpass-impulse-384k.f32` | `svf.dsp` | impulse | 1 | 384000 | 4096 | `cutoff=1000`, `q=√0.5` |

A scenario change is a new fixture, not a blessing: render from Faust, then let the test show
what moved.

## Rules

- **Never bless these fixtures.** `SUHINA_BLESS` would write the Rust render over the Faust
  reference, and the test would then compare the implementation with itself. The tests read the
  files directly, without `golden_f32`, `assert_golden_f32` or `SUHINA_BLESS`.
- **Keep the C++ Faust compiler out of Cargo, `build.rs`, `deny.toml` and required CI.** The
  test that reads a fixture is ordinary Rust and may use the existing internal
  `suhina-test-support` dev-dependency, but no build, test or CI job runs the installed C++ Faust
  compiler. If a CI check is ever wanted, it belongs in a separate optional workflow that installs
  Faust, and the main build must still pass without it. The faust-rs pinned in
  `crates/plugin-host` for Faust devices is a separate decision:
  [ADR 0043](../../../docs/decisions/0043-faust-devices.md).
- **Pin the compiler when a fixture changes.** Record the version in the commit or pull request
  that regenerates it; a different Faust may change the last bits.
- **Keep the `.dsp` independent.** Write the algorithm from the same design, not by pasting the
  Rust code line by line. A reference copied from the code under test proves only that copying
  works.

## Licence

The `.dsp` and `render.cpp` are Suhina's own, GPL-3.0-or-later. `svf.dsp` imports
`stdfaust.lib` for `ma.PI` and reads its sampling rate through `fconstant`; the Faust libraries
are LGPL-2.1-or-later with the output exception, and nothing generated is committed or
distributed.

## Agents

Load `.claude/skills/faust-references/SKILL.md` before adding or changing a reference: it is the
step-by-step procedure, and this file is the record of what exists.
