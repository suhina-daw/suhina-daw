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
const TOLERANCE: f32 = 1e-7;

#[test]
fn the_lowpass_impulse_matches_the_faust_reference() {
    check(SAMPLE_RATE, "svf-lowpass-impulse.f32");
    let at_192k = check(192_000.0, "svf-lowpass-impulse-192k.f32");
    for (sample_rate, name) in
        [(352_800.0, "svf-lowpass-impulse-352k8.f32"), (384_000.0, "svf-lowpass-impulse-384k.f32")]
    {
        let expected = check(sample_rate, name);
        let (at, worst) = suhina_test_support::worst_f32_error(&expected, &at_192k);
        assert!(
            worst > TOLERANCE,
            "{name} matches the 192 kHz response within {worst} at sample {at}; the scenario did not render at {sample_rate} Hz"
        );
    }
}

fn check(sample_rate: f64, name: &str) -> Vec<f32> {
    let expected = fixture(name);
    let mut filter = Svf::new(SvfCoefficients::lowpass(sample_rate, 1_000.0, std::f64::consts::FRAC_1_SQRT_2));
    let render: Vec<f32> = (0..FRAMES)
        .map(|frame| {
            let input = if frame == 0 { 1.0 } else { 0.0 };
            filter.process(input) as f32
        })
        .collect();
    assert_eq!(expected.len(), render.len(), "the fixture holds {} samples", expected.len());
    let (at, worst) = suhina_test_support::worst_f32_error(&render, &expected);
    assert!(worst < TOLERANCE, "{name} differs from the Faust reference by {worst} at sample {at}");
    expected
}

fn fixture(name: &str) -> Vec<f32> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden").join(name);
    let bytes = std::fs::read(&path)
        .unwrap_or_else(|error| panic!("{}: {error}; run python3 scripts/faust_render.py", path.display()));
    match decode_fixture(&bytes) {
        Ok(samples) => samples,
        Err(remainder) => panic!("{}: {remainder} trailing bytes after whole f32 samples", path.display()),
    }
}

fn decode_fixture(bytes: &[u8]) -> Result<Vec<f32>, usize> {
    let remainder = bytes.len() % 4;
    if remainder != 0 {
        return Err(remainder);
    }
    Ok(bytes.as_chunks::<4>().0.iter().map(|sample| f32::from_le_bytes(*sample)).collect())
}

#[test]
fn the_fixture_reader_rejects_trailing_bytes() {
    for trailing in 1..=3 {
        let mut bytes = 1.0f32.to_le_bytes().to_vec();
        bytes.extend(std::iter::repeat_n(0, trailing));
        assert_eq!(decode_fixture(&bytes), Err(trailing));
    }
}
