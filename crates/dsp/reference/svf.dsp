// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later
//
// The low-pass response of `crates/dsp/src/svf.rs`, written as the direct-form biquad that the
// same bilinear transform gives. The Rust filter runs the topology-preserving state-space form;
// this is the same transfer function in a different realization, so its impulse response is an
// independent check of the coefficient math and the state update.
//
//   python3 scripts/faust_render.py svf-lowpass-impulse

import("stdfaust.lib");

process = _ : (+ ~ fir2(0 - a1, 0 - a2)) : fir3(b0, b1, b2)
with {
    cutoff = hslider("cutoff", 1000.0, 20.0, 20000.0, 1.0);
    q = hslider("q", 0.7071067811865476, 0.01, 1000.0, 0.01);

    // The analog prototype 1 / (p^2 + p / Q + 1), prewarped at the corner and bilinearly
    // transformed: the coefficients of the cookbook low-pass. Read the actual sampling frequency
    // passed to init; `ma.SR` is capped at 192 kHz in Faust 2.95.5 while the Rust filter accepts
    // rates up to 384 kHz.
    g = tan(ma.PI * cutoff / fconstant(int fSamplingFreq, <math.h>));
    k = 1.0 / q;
    d = 1.0 + g * (g + k);
    b0 = g * g / d;
    b1 = 2.0 * b0;
    b2 = b0;
    a1 = 2.0 * (g * g - 1.0) / d;
    a2 = (1.0 - g * k + g * g) / d;

    // A direct-form II biquad, `B(z) / A(z)`, with the denominator fed back one sample late.
    fir2(c0, c1, x) = c0 * x + c1 * x';
    fir3(c0, c1, c2, x) = c0 * x + c1 * x' + c2 * x'';
};
