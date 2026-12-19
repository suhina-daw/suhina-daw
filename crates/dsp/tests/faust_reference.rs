// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

#![allow(clippy::panic)] // the fixture helper is outside a #[test] function

//! The state-variable filter against the Faust reference in `crates/dsp/reference/svf.dsp`.
//!
//! Regenerate the fixture with `python3 scripts/faust_render.py`. It is deliberately not a
//! `SUHINA_BLESS` golden: blessing it from the Rust side would replace the reference with the
//! implementation under test.

use std::path::PathBuf;

use suhina_dsp::{Svf, SvfCoefficients};

const SAMPLE_RATE: f64 = 48_000.0;
const FRAMES: usize = 4_096;

#[test]
fn the_lowpass_impulse_matches_the_faust_reference() {
    let expected = fixture("svf-lowpass-impulse.f32");
    let mut filter = Svf::new(SvfCoefficients::lowpass(SAMPLE_RATE, 1_000.0, std::f64::consts::FRAC_1_SQRT_2));
    let render: Vec<f32> = (0..FRAMES)
        .map(|frame| {
            let input = if frame == 0 { 1.0 } else { 0.0 };
            filter.process(input) as f32
        })
        .collect();
    assert_eq!(expected.len(), render.len(), "the fixture holds {} samples", expected.len());
    let (at, worst) = render.iter().zip(&expected).enumerate().fold((0usize, 0.0f32), |worst, (frame, (got, want))| {
        let error = (got - want).abs();
        if error > worst.1 { (frame, error) } else { worst }
    });
    assert!(worst < 1e-7, "differs from the Faust reference by {worst} at sample {at}");
}

fn fixture(name: &str) -> Vec<f32> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden").join(name);
    let bytes = std::fs::read(&path)
        .unwrap_or_else(|error| panic!("{}: {error}; run python3 scripts/faust_render.py", path.display()));
    bytes.as_chunks::<4>().0.iter().map(|sample| f32::from_le_bytes(*sample)).collect()
}
