# Faust standard libraries

Source: the Faust libraries at commit `c0af057` (2026-12-09) in
https://github.com/grame-cncm/faustlibraries, with the `dx7/` files from that commit.

Licence: LGPL-2.1-or-later with the Faust output exception, preserved in `LICENSE` and in each
file's header; the full LGPL text is `LICENSE-LGPL-2.1.txt`. The `dx7/env.lib`, `dx7/lfo.lib`,
`dx7/operator.lib` and `dx7/pitchenv.lib` files are Apache-2.0 (`licenses/apache-2.0.txt`).
`quantizers.lib` is released under the Unlicense (`licenses/unlicense.txt`). Functions derived
from STK keep their `LicenseRef-STK-4.3` declarations and `licenses/stk-4.3.0.md`.

Some functions carry their own licence in the file header: `LICENSES.md` records every
declaration by file, and `licenses/` carries the text for each (AGPL-3.0-only, GPL-3.0-only,
GPL-2.0-or-later, LGPL-2.1-only, LGPL-3.0-only, MIT, BSD-3-Clause and ISC).

Suhina ships this set so `import("stdfaust.lib")`, `import("all.lib")` and `import("sf.lib")`
work without a Faust installation. `dx7/` holds the files the aggregators import by their
installed names (`dx7.lib`, `env.lib`, `lfo.lib`, `operator.lib`, `pitchenv.lib`); the host
adds that folder to its import path, as the upstream Makefile does with `-I dx7`.

The files are verbatim except the six changed to leave out files without a file-level licence
grant, and `synths.lib`:

- `all.lib`: the imports of `aanl.lib`, `mi.lib`, `motion.lib` and `pinktrombone.lib` are
  removed.
- `stdfaust.lib`: the `aa`, `mi`, `mo` and `pt` environments are removed.
- `demos.lib`, `reverbs.lib`, `envelopes.lib` and `misceffects.lib`: the `aanl.lib` import is
  removed; `demos.lib` also loses the `motion.lib` and `pinktrombone.lib` imports. A comment where
  each line was says how a program that uses one of their functions restores it.
- `synths.lib`: `logicEFM1` and its implementation notes are removed. Upstream's own comment says
  its wavetables were read out of renders by a proprietary product, which the clean-room rules
  keep out of what Suhina ships (AGENTS.md rule 1); the rest of the file is unchanged.

The following files are not shipped:

- `aanl.lib` and `motion.lib`: no file-level licence grant (some functions carry symbol-level
  MIT declarations, but the files as a whole do not).
- `mi.lib` and `tubes.lib`: no explicit licence grant.
- `pinktrombone.lib`: MIT, but it imports `aanl.lib`, which is not shipped
  ([upstream issue](https://github.com/grame-cncm/faustlibraries/issues/250)).
- `doc.lib`: LGPL-2.1-or-later, but it imports the whole set, including the files above.
- `instruments.lib` (STK-4.3) and `tonestacks.lib` (LGPL-2.1-or-later): licensed, but not part of
  the shipped aggregators' closure. A program that needs one can add it from upstream, with its
  own import path.

A program that uses an omitted file needs an installed Faust library set or `FAUST_LIB`, and a
function in a shipped library that is built on one of them needs the program to define the missing
environment before importing the library. For example:

```
aa = library("aanl.lib");   // with an installed set or FAUST_LIB
import("stdfaust.lib");
// a function of reverbs.lib or envelopes.lib built on aa.clip resolves now
```

`sf.lib` names `old/*.lib` only inside a comment, so no shipped file imports those. A program
that imports the old libraries itself needs them from an installed set.

The set was tested with Faust 2.95.5 and the pinned faust-rs compiler. The host's
`a_faust_device_uses_the_packaged_libraries` test plays `os.osc` through `stdfaust.lib`, and
`a_dattorro_demo_plays_from_the_packaged_set` compiles and plays `dm.dattorro_rev_demo`; the unit
test `the_packaged_libraries_are_self_contained` compiles `all.lib` (now with `quantizers.lib`)
and the Dattorro demo with only this folder and `dx7/` on the import path.
