// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

const SR: f32 = 48_000.0;

fn sine(hz: f32, frames: usize, channels: usize) -> Vec<f32> {
    (0..frames)
        .flat_map(|i| {
            let s = (std::f32::consts::TAU * hz * i as f32 / SR).sin() * 0.5;
            std::iter::repeat_n(s, channels)
        })
        .collect()
}

/// Zero crossings per second of channel 0 over the middle half.
fn frequency(out: &[f32], channels: usize) -> f32 {
    let left: Vec<f32> = out.iter().step_by(channels).copied().collect();
    let middle = &left[left.len() / 4..left.len() * 3 / 4];
    let ups = middle.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
    ups as f32 / (middle.len() as f32 / SR)
}

fn rms(out: &[f32]) -> f32 {
    let middle = &out[out.len() / 4..out.len() * 3 / 4];
    (middle.iter().map(|s| s * s).sum::<f32>() / middle.len() as f32).sqrt()
}

/// A synthetic vowel: harmonics of `f0`, shaped by resonances near 600 Hz and 1.5 kHz.
fn vowel(f0: f32, frames: usize) -> Vec<f32> {
    let mut out = vec![0.0; frames];
    let mut k = 1;
    loop {
        let f = k as f32 * f0;
        if f >= 6_000.0 {
            break;
        }
        let first = (-0.5 * ((f - 600.0) / 140.0).powi(2)).exp();
        let second = 0.65 * (-0.5 * ((f - 1_500.0) / 220.0).powi(2)).exp();
        let amplitude = 0.03 + first + second;
        for (i, sample) in out.iter_mut().enumerate() {
            *sample += amplitude * (std::f32::consts::TAU * f * i as f32 / SR).sin();
        }
        k += 1;
    }
    out
}

/// The power-weighted mean frequency of `samples` (a Hann-windowed spectrum, up to 6 kHz).
fn spectral_centroid(samples: &[f32]) -> f32 {
    centroid_below(samples, 6_000.0)
}

fn centroid_below(samples: &[f32], limit: f32) -> f32 {
    use rustfft::FftPlanner;
    const N: usize = 16_384;
    let start = (samples.len() - N) / 2;
    let mut buffer: Vec<Complex> = samples[start..start + N]
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let window = 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / (N - 1) as f32).cos();
            Complex::new(*s * window, 0.0)
        })
        .collect();
    FftPlanner::<f32>::new().plan_fft_forward(N).process(&mut buffer);
    let (mut power, mut weighted) = (0.0f32, 0.0f32);
    for (k, value) in buffer.iter().enumerate().take(N / 2).skip(1) {
        let hz = k as f32 * SR / N as f32;
        if hz < limit {
            let p = value.norm_sqr();
            power += p;
            weighted += hz * p;
        }
    }
    weighted / power
}

/// The fundamental of a periodic `samples`, by normalized autocorrelation between 60 and
/// 200 Hz.
fn fundamental(samples: &[f32]) -> f32 {
    let middle = &samples[samples.len() / 4..samples.len() * 3 / 4];
    let energy: f32 = middle.iter().map(|s| s * s).sum();
    let (low, high) = ((SR / 200.0) as usize, (SR / 60.0) as usize);
    let mut best = (low, f32::NEG_INFINITY);
    for lag in low..=high {
        let correlation: f32 = middle[..middle.len() - lag].iter().zip(&middle[lag..]).map(|(a, b)| a * b).sum();
        let score = correlation / energy;
        if score > best.1 {
            best = (lag, score);
        }
    }
    SR / best.0 as f32
}

/// A tolerance for the formant tests: the spectral centroid of the kept vowel stays within
/// this fraction of the untransposed vowel's. Without formant handling the centroid rises by
/// about the pitch ratio (a factor of 1.5 here).
const FORMANT_CENTROID_TOLERANCE: f32 = 0.12;

fn transposed_vowel(formant: Option<(f32, bool)>) -> Vec<f32> {
    let input = vowel(110.0, 96_000);
    let mut output = vec![0.0; 96_000];
    let mut stretch = Stretch::new(1, SR);
    stretch.set_transpose_semitones(7.0, 0.0);
    if let Some((factor, compensate)) = formant {
        stretch.set_formant_factor(factor, compensate);
    }
    assert!(stretch.exact(&input, &mut output));
    output
}

#[test]
fn formant_keeping_keeps_the_spectral_envelope_where_it_was() {
    let input = vowel(110.0, 96_000);
    let reference = spectral_centroid(&input);
    let moved = spectral_centroid(&transposed_vowel(None));
    let kept = spectral_centroid(&transposed_vowel(Some((1.0, true))));
    assert!(moved > reference * 1.25, "the plain transpose moves the envelope up: {moved} from {reference}");
    assert!(
        (kept / reference - 1.0).abs() < FORMANT_CENTROID_TOLERANCE,
        "kept centroid {kept} against {reference} (moved: {moved})"
    );
}

#[test]
fn formant_correlation_matches_direct_sums_at_each_pitch_lag() {
    for rate in [44_100, 48_000, 96_000] {
        let n = rate / 10;
        let mut stft = Stft::new(1, n * 2, rate / 50, 0);
        let x: Vec<_> = (0..n).map(|i| (std::f32::consts::TAU * 220.0 * 2.0 * i as f32 / rate as f32).sin()).collect();
        let mut scores = vec![0.0; rate.div_ceil(140) + 1];
        stft.autocorrelate(&x, &mut scores);
        normalize_correlation(&x, &mut scores);
        for (lag, &score) in scores.iter().enumerate().skip(rate / 1400) {
            let (mut dot, mut left, mut right) = (0.0f64, 0.0f64, 0.0f64);
            for (&a, &b) in x.iter().zip(&x[lag..]) {
                dot += f64::from(a) * f64::from(b);
                left += f64::from(a).powi(2);
                right += f64::from(b).powi(2);
            }
            let direct = dot / (left * right).sqrt();
            assert!((f64::from(score) - direct).abs() < 1e-3, "{rate} Hz, lag {lag}: {score} vs {direct}");
        }
    }
}

#[test]
fn formants_preserve_unpitched_sound_before_and_after_a_vowel() {
    // Random phases in a fixed 3–8 kHz band, like an initial sibilant.
    let mut seed = 49u32;
    let mut spectrum = vec![Complex::default(); SR as usize];
    for bin in &mut spectrum[3000..8000] {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        *bin = Complex::from_polar(0.01, std::f32::consts::TAU * seed as f32 / u32::MAX as f32);
    }
    rustfft::FftPlanner::new().plan_fft_inverse(spectrum.len()).process(&mut spectrum);
    let noise: Vec<_> = spectrum.iter().map(|z| z.re).collect();
    let render = |input: &[f32], keep| {
        let mut stretch = Stretch::with_blocks(1, 9600, 960, SR);
        stretch.set_transpose_semitones(7.0, 0.0);
        stretch.set_formant_factor(1.0, keep);
        let mut out = vec![0.0; input.len()];
        assert!(stretch.exact(input, &mut out));
        out
    };
    let centroid = |x: &[f32]| centroid_below(x, 14_000.0);
    let reference = centroid(&noise);
    let shifted = centroid(&render(&noise, false));
    let kept = centroid(&render(&noise, true));
    let mut both = vowel(110.0, noise.len());
    both.extend_from_slice(&noise);
    let after = centroid(&render(&both, true)[noise.len()..]);
    assert!(shifted > reference * 1.25, "{shifted} vs {reference}");
    assert!((kept / reference - 1.0).abs() < FORMANT_CENTROID_TOLERANCE, "{kept} vs {reference}");
    assert!((after / kept - 1.0).abs() < FORMANT_CENTROID_TOLERANCE, "{after} vs {kept}");
    assert!(render(&vec![0.0; noise.len()], true).iter().all(|&x| x == 0.0));
}

#[test]
fn the_formant_envelope_holds_the_last_bin_above_the_spectrum() {
    let metric = [1.0, 3.0, 0.0, 0.0];
    assert_eq!(Stretch::formant_at(&metric, 2, 0.5), 2.0);
    assert_eq!(Stretch::formant_at(&metric, 2, 1.5), 3.0);
    assert_eq!(Stretch::formant_at(&metric, 2, 4.0), 3.0);
}

#[test]
fn formant_spacing_survives_opposite_channel_polarity_and_a_silent_left_channel() {
    let voice = vowel(220.0, 16384);
    for left in [1.0, -1.0, 0.0] {
        let input: Vec<_> = voice.iter().flat_map(|&v| [v * left, v]).collect();
        let mut stretch = Stretch::new(2, SR);
        stretch.set_transpose_semitones(7.0, 0.0);
        stretch.set_formant_factor(1.0, true);
        stretch.process(&input, &mut vec![0.0; input.len()]);
        let spacing = 220.0 * stretch.stft.fft_size() as f32 / SR;
        let estimated = stretch.freq_estimate + 0.5;
        assert!((estimated - spacing).abs() <= 1.0, "left gain {left}: {estimated} against {spacing}");
    }
}

#[test]
fn formant_spacing_follows_the_vowels_fundamental() {
    for f0 in [110.0f32, 147.0, 196.0, 220.0, 294.0, 330.0, 440.0] {
        let input = vowel(f0, 96_000);
        let mut output = vec![0.0; 2048];
        let mut stretch = Stretch::with_blocks(1, (SR * 0.2) as usize, (SR * 0.02) as usize, SR);
        stretch.set_transpose_semitones(7.0, 0.0);
        stretch.set_formant_factor(1.0, true);
        let spacing = f0 * stretch.stft.fft_size() as f32 / SR;
        let mut at = 0;
        let mut seen = false;
        while at + 2048 <= input.len() {
            stretch.process(&input[at..at + 2048], &mut output);
            at += 2048;
            let estimated = stretch.freq_estimate + 0.5;
            if estimated > 1.5 {
                seen = true;
                assert!(
                    (estimated - spacing).abs() <= 3.0,
                    "f0 {f0} at {at}: estimated spacing {estimated}, true {spacing}"
                );
            }
        }
        assert!(seen, "f0 {f0}: no spacing estimate");
    }
}

#[test]
fn a_formant_factor_moves_its_envelope_without_transposing() {
    let input = vowel(110.0, 96_000);
    let reference = spectral_centroid(&input);
    let mut output = vec![0.0; 96_000];
    let mut stretch = Stretch::new(1, SR);
    stretch.set_formant_factor(1.25, false);
    assert!(stretch.exact(&input, &mut output));
    let moved = spectral_centroid(&output);
    assert!(moved > reference * 1.1, "formants should move up: {moved} from {reference}");
    let hz = fundamental(&output);
    assert!((hz - 110.0).abs() < 3.0, "the pitch stays: {hz} Hz");
}

fn vowel_envelope(f: f32) -> f32 {
    0.03 + (-0.5 * ((f - 600.0) / 140.0).powi(2)).exp() + 0.65 * (-0.5 * ((f - 1_500.0) / 220.0).powi(2)).exp()
}

/// RMS dB error of harmonic levels from the intended envelope, in 250–2500 Hz, after fitting
/// one overall gain. Each harmonic is the strongest bin within ±0.3 of a harmonic spacing.
fn harmonic_level_error(output: &[f32], f0_out: f32) -> f32 {
    use rustfft::FftPlanner;
    const N: usize = 131_072;
    let n = 48_000.min(output.len());
    let start = (output.len() - n) / 2;
    let mut buffer = vec![Complex::new(0.0, 0.0); N];
    for (i, slot) in buffer.iter_mut().enumerate().take(n) {
        let w = 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / (n - 1) as f32).cos();
        *slot = Complex::new(output[start + i] * w, 0.0);
    }
    FftPlanner::<f32>::new().plan_fft_forward(N).process(&mut buffer);
    let bin_hz = SR / N as f32;
    let mut errors = Vec::new();
    let mut k = 1;
    loop {
        let f = k as f32 * f0_out;
        if f > 2_500.0 {
            break;
        }
        if f >= 250.0 {
            let half = 0.3 * f0_out;
            let from = ((f - half).max(0.0) / bin_hz).floor() as usize;
            let to = (((f + half).min(SR / 2.0) / bin_hz).ceil() as usize + 1).min(buffer.len() / 2);
            let amp = buffer[from..to].iter().map(|c| c.norm()).fold(0.0f32, f32::max).max(1e-12);
            errors.push(20.0 * amp.log10() - 20.0 * vowel_envelope(f).log10());
        }
        k += 1;
    }
    if errors.is_empty() {
        return f32::NAN;
    }
    let mean = errors.iter().sum::<f32>() / errors.len() as f32;
    (errors.iter().map(|e| (e - mean).powi(2)).sum::<f32>() / errors.len() as f32).sqrt()
}

/// Keeping formants should not just move the spectral centroid: every harmonic's level should
/// follow the vowel's envelope at its transposed frequency. Before the autocorrelation f0
/// estimate and the envelope through the harmonic peaks this was several dB off per harmonic
/// (upstream Signalsmith Stretch issue 34).
#[test]
fn formants_keep_each_harmonic_close_to_the_envelope() {
    let mut mean_error = 0.0f32;
    let mut count = 0usize;
    for semitones in [7.0f32, -7.0] {
        for f0 in [80.0f32, 110.0, 147.0, 196.0, 220.0, 294.0, 330.0, 440.0] {
            let input = vowel(f0, 96_000);
            let mut output = vec![0.0; 96_000];
            let mut stretch = Stretch::with_blocks(1, (SR * 0.2) as usize, (SR * 0.02) as usize, SR);
            stretch.set_transpose_semitones(semitones, 0.0);
            stretch.set_formant_factor(1.0, true);
            assert!(stretch.exact(&input, &mut output));
            let error = harmonic_level_error(&output, f0 * 2f32.powf(semitones / 12.0));
            assert!(error < 5.5, "{semitones} st at {f0} Hz: harmonic levels {error:.2} dB off");
            mean_error += error;
            count += 1;
            if f0 == 110.0 && semitones > 0.0 {
                assert!(harmonic_level_error(&input, f0) < 0.2, "the synthetic vowel follows its own envelope");
            }
        }
    }
    let mean = mean_error / count as f32;
    assert!(mean < 2.5, "mean harmonic level error {mean:.2} dB");
}

#[test]
fn stretching_keeps_pitch_and_level() {
    for ratio in [0.8f32, 1.25, 0.6, 1.7] {
        let input = sine(440.0, 96_000, 2);
        let out_frames = (96_000.0 * ratio) as usize;
        let mut output = vec![0.0; out_frames * 2];
        let mut stretch = Stretch::new(2, SR);
        assert!(stretch.exact(&input, &mut output));
        let hz = frequency(&output, 2);
        assert!((hz - 440.0).abs() < 5.0, "x{ratio}: {hz} Hz");
        let level = rms(&output) / rms(&input);
        assert!((level - 1.0).abs() < 0.1, "x{ratio}: level {level}");
    }
}

#[test]
fn transposing_moves_pitch_but_not_time() {
    for (semitones, expected) in [(12.0f32, 880.0f32), (-5.0, 440.0 * 2f32.powf(-5.0 / 12.0))] {
        let input = sine(440.0, 96_000, 1);
        let mut output = vec![0.0; 96_000];
        let mut stretch = Stretch::new(1, SR);
        stretch.set_transpose_semitones(semitones, 0.0);
        assert!(stretch.exact(&input, &mut output));
        let hz = frequency(&output, 1);
        assert!((hz - expected).abs() < expected * 0.01, "{semitones} st: {hz} Hz, expected {expected}");
    }
}

#[test]
fn streaming_in_chunks_at_a_changing_rate() {
    let input = sine(330.0, 200_000, 2);
    let mut stretch = Stretch::new(2, SR);
    let mut output = Vec::new();
    let mut at = 0;
    let mut chunk = vec![0.0; 512 * 2];
    // 512 output frames per call; the rate moves from 0.7 to 1.3.
    while at + 2_000 < 200_000 {
        let rate = 0.7 + 0.6 * at as f32 / 200_000.0;
        let frames = (512.0 * rate) as usize;
        stretch.process(&input[at * 2..(at + frames) * 2], &mut chunk);
        output.extend_from_slice(&chunk);
        at += frames;
    }
    let hz = frequency(&output, 2);
    assert!((hz - 330.0).abs() < 5.0, "{hz} Hz");
    assert!(output.iter().all(|s| s.is_finite()));
}

#[test]
fn silence_and_hostile_input_stay_finite() {
    let mut stretch = Stretch::new(2, SR);
    let mut output = vec![1.0; 4_096];
    stretch.process(&vec![0.0; 3_000], &mut output);
    assert!(output.iter().all(|s| *s == 0.0));
    let mut hostile = sine(440.0, 3_000, 2);
    hostile[100] = f32::NAN;
    hostile[200] = f32::INFINITY;
    hostile[300] = 1e30;
    stretch.process(&hostile, &mut output);
    stretch.process(&[], &mut output);
    assert!(output.iter().all(|s| s.is_finite()));
    // Too short for an exact stretch: silence, not a panic.
    let mut short = vec![1.0; 100];
    assert!(!stretch.exact(&[0.5; 20], &mut short));
    assert!(short.iter().all(|s| *s == 0.0));
}

/// A transpose (which looks for spectral peaks) at a stretch above 2× (which draws random
/// phases), as the bits of the output.
fn transposed_and_stretched(mut stretch: Stretch) -> Vec<u32> {
    let input = sine(440.0, 24_000, 2);
    stretch.set_transpose_semitones(7.0, 0.0);
    let mut output = vec![0.0; 60_000 * 2];
    assert!(stretch.exact(&input, &mut output));
    output.iter().map(|s| s.to_bits()).collect()
}

#[test]
fn a_clone_of_a_new_stretch_sounds_bit_for_bit_like_a_new_one() {
    let fresh = transposed_and_stretched(Stretch::new(2, SR));
    let template = Stretch::new(2, SR);
    assert_eq!(transposed_and_stretched(template.clone()), fresh);
    assert_eq!(transposed_and_stretched(template), fresh);
    // A stretch that has played does not start like a new one, even after a reset: the
    // random phases go on. So the comparison above covers them.
    let mut played = Stretch::new(2, SR);
    let mut output = vec![0.0; 60_000 * 2];
    played.set_transpose_semitones(7.0, 0.0);
    assert!(played.exact(&sine(440.0, 24_000, 2), &mut output));
    played.reset();
    assert_ne!(transposed_and_stretched(played), fresh);
}
