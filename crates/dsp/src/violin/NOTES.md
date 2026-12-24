# Bowed-string engine notes

These notes accompany `crates/dsp/src/violin/` (`ViolinEngine` and its modules). They record the
physical approximations and the work to profile when embedding the engine in a real-time host.

## Approximations

- **Causal waveguide loop:** each segment read is at least one sample. The bow junction and
  the 4-string bridge scattering are solved algebraically per sample from already-delayed
  incident waves rather than with a global zero-delay feedback (ZDF) fixed-point iteration. The
  friction contact is solved implicitly in the contact admittance by fixed-count bisection
  (with a turning-point check for the upper slip branch).
- **Finite bow width:** a 1-to-5 tap average of incident string velocity over a short span
  around `bow_position_beta` approximates the ~9 mm bow ribbon. Only the contact velocity is
  averaged; the friction force is still injected at the nominal bow point.
- **Torsion:** one heavily damped loop at 3x-5x transverse wave speed, coupled through dynamic
  friction and a small surface-velocity term, rather than a second full split waveguide.
- **Bow hair and rosin:** a 1-DOF vertical mass-spring-damper with unilateral contact models
  lift-off, spiccato and ricochet. Friction uses a tabulated power-law rosin curve and one
  thermal state per string tracking `|F * v_rel|`; there is no multi-state contact-age model.
- **Loss and tuning:** string damping is lumped into one first-order lowpass plus a DC blocker
  on the bridge-return path per polarization. Low-frequency filter group delay is subtracted
  from the segment delays to keep the open string in tune; the compensation is approximate at
  extreme pitches and under very light finger pressure.
- **Fingerboard:** the stopped/open termination is one lossy lowpass reflection with an
  asymmetric soft limiter for low-string buzz, not a contact-mechanics model. The bridge is a
  passive algebraic 2x2 impedance matrix with a bridge-hill bandpass; the body is a five-mode
  low-frequency bank (A0, corpus, B1-, B1+, B2-) plus a saturated wolf resonator near 486 Hz
  and a replaceable zero-latency high-frequency IR stage (short direct FIR by default).
- **Calibration:** default string impedances, body-mode frequencies/Q values and rosin curve
  constants are aligned with the existing `devices/violin/profiles/violin.json` calibration,
  but the engine is a standalone shared DSP module and does not depend on the device crate.

## CPU hotspots to profile

1. **Rosin friction solve:** per active string, 8 bisection steps for the slip root plus a
   turning-point search when a contact continues sliding. Each step evaluates the kinetic
   friction curve lookup and slope. Consider reducing iterations or caching static/kinetic
   evaluations if many bowed strings run per voice.
2. **Multi-tap bow-width reads:** each extra tap performs two interpolated reads on four
   transverse delay lines (cubic Lagrange = 4 taps each). Default 3 taps adds 2 extra taps per
   bowed string; `ViolinConfig::bow_width_taps = 1` disables it.
3. **All-string delay work:** every sample reads bow, bridge and nut incident waves for all
   four strings and both polarizations, even for unplayed strings, because sympathetic energy
   must propagate through the bridge. A host with many voices can gate idle string groups or
   sleep strings below an energy floor if allocation-free.
4. **Bridge and body:** one 2x2 solve per sample, five all-pole body modes, one wolf mode, one
   biquad bridge-hill filter, and the high-frequency IR stage (always kept warm; default 24-96
   direct FIR taps).
5. **Per-sample control smoothing:** eight one-pole updates for global controls plus three per
   string (pitch, finger pressure, bow activity). All are simple multiply-adds, but cache the
   smoothed state layout if profiling shows cache pressure.

## Rendering the examples

```text
cargo run -p suhina-dsp --example violin_render -- /tmp/violin-renders
```

Writes 48 kHz mono 16-bit WAV files for the open-string swell, sul ponticello, sul tasto,
spiccato bounce and sympathetic bloom scenarios.
