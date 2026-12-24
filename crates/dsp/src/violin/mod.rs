// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Real-time physical-modeling bowed-string synthesis.
//!
//! This module is a reusable DSP block for `suhina-dsp` (and any low-latency Rust audio host).
//! It is separate from the profile-driven `suhina-device-violin` instrument, but shares that
//! instrument's calibrated string impedances, body-mode frequencies/Q values and rosin curve
//! constants as defaults in [`config::ViolinConfig`], so the shared engine starts from the
//! physical calibration already established for the Violin device.
//!
//! # Architecture
//!
//! - [`config`]: sample-rate validation, open-string tunings (G3, D4, A4, E5), physical defaults,
//!   smoothing constants, [`ControlFrame`] and [`StringControl`].
//! - [`fractional_delay`]: preallocated ring buffers with causal four-tap Lagrange reads, a
//!   first-order Thiran allpass delay for the torsional loop, and smoothed/crossfaded delay
//!   parameters for moving bow position and finger stops.
//! - [`string_waveguide`]: four split waveguides per string (horizontal and vertical
//!   polarizations, each split bridge <-> bow <-> nut) plus a fast, damped torsional loop.
//! - [`rosin_bow`]: nonlinear Helmholtz stick-slip friction with a precomputed rosin curve, a
//!   one-state thermal store driven by `|F * v_rel|`, finite-width contact taps, and a 1-DOF
//!   vertical bow-hair spring-damper that lifts off and bounces.
//! - [`fingerboard`]: lossy frequency-dependent nut/finger termination, a light-touch muted and
//!   firm-stop mapping, and a soft asymmetric low-string fingerboard buzz limiter.
//! - [`bridge_body`]: passive four-string coupled bridge junction with a 2x2 horizontal/vertical
//!   impedance matrix, bridge-hill bandpass around 2.4 kHz, low-frequency body modal bank
//!   (A0, corpus, B1-, B1+, B2-), nonlinear wolf-note feedback, and a zero-latency high-frequency
//!   IR hook trait ([`HighFrequencyIrStage`]) with a default direct FIR stage.
//! - [`engine`]: [`ViolinEngine`] with per-sample [`ViolinEngine::step`] and block
//!   [`ViolinEngine::process_block`], control smoothing, DC blocking and soft output limiting.
//!
//! # Hard real-time and numerical guarantees
//!
//! Every buffer is allocated in `new()` / `with_config()`. `step()` and `process_block()` only
//! operate on fixed-size arrays and preallocated ring buffers: no heap allocation, no locks, no
//! I/O, no panics. Non-finite and out-of-range controls, friction forces, bridge scattering and
//! body states are sanitized or clamped; travelling waves have an internal ceiling; the output has
//! a soft limiter with a hard ceiling. Tests cover 48 kHz and 96 kHz sweeps and hostile inputs.
//!
//! # Approximations and notes
//!
//! - **Causality:** each waveguide segment read is at least one sample. The string loop is
//!   evaluated with a one-sample-delay-like causal ordering rather than a zero-delay fixed-point
//!   (ZDF) loop solve; the bow contact and bridge junction are algebraic per sample once incident
//!   waves have been read from the delay lines. The friction contact itself is solved implicitly
//!   in the string's contact admittance by eight fixed bisection steps (no diverging fixed-point
//!   iteration on the negative-slope rosin curve).
//! - **Finite bow width:** optional 1..=5 multi-tap averaging of incident string velocity over a
//!   short span around `bow_position_beta` approximates the ~9 mm ribbon contact. Only contact
//!   velocity is averaged; force injection stays at the nominal bow point.
//! - **Torsion:** one heavily damped loop at 3x-5x transverse wave speed, coupled to dynamic
//!   friction and surface velocity at the bow; it is not a second full split waveguide.
//! - **Hair and rosin:** the bow hair is a 1-DOF mass-spring-damper integrated semi-implicitly;
//!   rosin friction uses a tabulated power-law curve with one thermal state per string tracking
//!   frictional power, rather than a multi-state contact-age model.
//! - **Body:** low-frequency modal modes are all-pole biquad-like resonators with normalized peak
//!   gain; the high-frequency body response is a replaceable zero-latency IR hook, defaulting to
//!   a short direct FIR (a host may plug in a partitioned FFT convolver with a direct first
//!   partition). The wolf note is a saturated feedback resonator near 486 Hz.
//! - **CPU hotspots to profile:** the per-active-string friction bisection (8 curve evaluations)
//!   and multi-tap width reads (Lagrange cubic × four lines × taps), the four-string bridge
//!   scattering, and body modal/HF-IR processing. A typical single-string bow at 48 kHz touches
//!   one active friction solve plus width taps only on the active string's 8 transverse lines;
//!   all four strings' lines are always read at bridge/nut/bow, so the base cost is the 4-string
//!   delay-line and bridge work even when only one string is bowed.

pub mod bridge_body;
pub mod config;
pub mod engine;
pub mod fingerboard;
pub mod fractional_delay;
pub mod rosin_bow;
pub mod string_waveguide;

pub use bridge_body::{BodyResonator, BridgeJunction, BridgeOutput, DirectHighFrequencyIr, HighFrequencyIrStage};
pub use config::{
    BODY_MODE_COUNT, BodyModeSpec, ControlFrame, DEFAULT_BLOCK_SIZE, MAX_BOW_FORCE, MAX_BOW_VELOCITY, NUM_STRINGS,
    OPEN_STRING_HZ, StringControl, ViolinConfig,
};
pub use engine::ViolinEngine;
pub use fingerboard::FingerboardTermination;
pub use fractional_delay::{DelayParameter, DelayRead, FractionalDelay, ThiranAllpass, ThiranDelay};
pub use rosin_bow::{FrictionOutput, HairOutput, RosinBow};
pub use string_waveguide::{BowForces, BowWaveState, StringProbe, StringWaveguide};

#[cfg(test)]
mod tests;
