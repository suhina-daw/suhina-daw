# Faust standard libraries

Source: the Faust libraries at commit `c0af057` (2026-12-09) in
https://github.com/grame-cncm/faustlibraries.

Licence: LGPL-2.1-or-later with the Faust output exception, preserved in `LICENSE` and in each
file's header; the full LGPL text is `LICENSE-LGPL-2.1.txt`. Functions derived from STK keep
their `LicenseRef-STK-4.3` declarations and `licenses/stk-4.3.0.md`.

Suhina ships this set so `import("stdfaust.lib")` works without a Faust installation. The files
are verbatim except two aggregators, changed so the set holds only files whose upstream copy
carries an explicit licence grant:

- `all.lib`: the imports of `aanl.lib`, `mi.lib`, `motion.lib`, `pinktrombone.lib` and
  `quantizers.lib` are removed.
- `stdfaust.lib`: the `aa`, `mi`, `mo`, `pt` and `qu` environments are removed.

The following files are not shipped, because at that commit they carry no explicit licence
grant (the upstream issue is https://github.com/grame-cncm/faustlibraries/issues/250):
`aanl.lib`, `instruments.lib`, `mi.lib`, `motion.lib`, `pinktrombone.lib`, `quantizers.lib`,
`tonestacks.lib`, `tubes.lib` and `doc.lib`. A program that uses them needs an installed Faust
library set or `FAUST_LIB`.

The set was tested with Faust 2.95.5 and the pinned faust-rs compiler; `stdfaust.lib` with
`os.osc`, `fi.lowpass` and `re.mono_freeverb` compiles, and the host's
`a_faust_device_uses_the_packaged_libraries` test plays `os.osc` through it.
