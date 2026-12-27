// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Shared stereo block statistics and a streaming offline meter. Only block_levels is real-time safe.

use ebur128::{EbuR128, Mode};
use rustfft::{Fft, FftPlanner, num_complex::Complex};
use std::sync::Arc;

pub fn block_levels(samples: &[f32]) -> ([f32; 2], [f64; 2]) {
    let mut peaks = [0.0f32; 2];
    let mut sums = [0.0f64; 2];
    for frame in samples.as_chunks::<2>().0 {
        for ((peak, sum), &sample) in peaks.iter_mut().zip(&mut sums).zip(frame) {
            let magnitude = if sample.is_finite() { sample.abs() } else { 0.0 };
            *peak = peak.max(magnitude);
            *sum += f64::from(magnitude) * f64::from(magnitude);
        }
    }
    (peaks, sums)
}

const SIZE: usize = 4096;
pub const EDGES: [u32; 5] = [60, 250, 2000, 6000, 12000];

pub struct Measurement {
    pub peak: [f32; 2],
    pub rms: [f64; 2],
    pub true_peak: [f64; 2],
    pub max_change: [f64; 2],
    pub correlation: Option<f64>,
    pub side_fraction: Option<f64>,
    pub band_fraction: [f64; 6],
    pub momentary: Option<f64>,
    pub short_term: Option<f64>,
    pub integrated: Option<f64>,
    pub range: Option<f64>,
}

pub struct Meter {
    loudness: EbuR128,
    rate: u32,
    frames: u64,
    peaks: [f32; 2],
    sums: [f64; 2],
    cross: f64,
    previous: Option<[f32; 2]>,
    max_change: [f64; 2],
    fft: Arc<dyn Fft<f64>>,
    window: Vec<[f32; 2]>,
    bins: Vec<Complex<f64>>,
    bands: [f64; 6],
}

impl Meter {
    pub fn new(rate: u32) -> Result<Self, ebur128::Error> {
        Ok(Self {
            loudness: EbuR128::new(2, rate, Mode::I | Mode::LRA | Mode::TRUE_PEAK)?,
            rate,
            frames: 0,
            peaks: [0.0; 2],
            sums: [0.0; 2],
            cross: 0.0,
            previous: None,
            max_change: [0.0; 2],
            fft: FftPlanner::new().plan_fft_forward(SIZE),
            window: Vec::with_capacity(SIZE),
            bins: vec![Complex::default(); SIZE],
            bands: [0.0; 6],
        })
    }

    pub fn add(&mut self, samples: &[f32]) -> Result<(), ebur128::Error> {
        self.loudness.add_frames_f32(samples)?;
        let (peaks, sums) = block_levels(samples);
        for (total, peak) in self.peaks.iter_mut().zip(peaks) {
            *total = total.max(peak);
        }
        for (total, sum) in self.sums.iter_mut().zip(sums) {
            *total += sum;
        }
        for &frame @ [left, right] in samples.as_chunks::<2>().0 {
            self.frames += 1;
            self.cross += f64::from(left) * f64::from(right);
            if let Some(previous) = self.previous.replace(frame) {
                for ((max, sample), last) in self.max_change.iter_mut().zip(frame).zip(previous) {
                    *max = max.max((f64::from(sample) - f64::from(last)).abs());
                }
            }
            self.window.push(frame);
            if self.window.len() == SIZE {
                self.spectrum();
                self.window.drain(..SIZE / 2);
            }
        }
        Ok(())
    }

    fn spectrum(&mut self) {
        for side in 0..2 {
            self.bins.fill(Complex::default());
            for (i, (bin, frame)) in self.bins.iter_mut().zip(&self.window).enumerate() {
                let phase = std::f64::consts::TAU * (i as f64 + 0.5) / self.window.len() as f64;
                bin.re = f64::from(frame[side]) * (0.5 - 0.5 * phase.cos());
            }
            self.fft.process(&mut self.bins);
            for (i, bin) in self.bins.iter().enumerate().take(SIZE / 2 + 1) {
                let hz = i as f64 * f64::from(self.rate) / SIZE as f64;
                let index = EDGES.partition_point(|&edge| hz >= f64::from(edge));
                if let Some(band) = self.bands.get_mut(index) {
                    let weight = if i == 0 || i == SIZE / 2 { 1.0 } else { 2.0 };
                    *band += weight * bin.norm_sqr();
                }
            }
        }
    }

    pub fn finish(mut self) -> Result<Measurement, ebur128::Error> {
        if self.frames < SIZE as u64 || self.window.len() > SIZE / 2 {
            self.spectrum();
        }
        let total: f64 = self.bands.iter().sum();
        let [left, right] = self.sums;
        let seconds = self.frames as f64 / f64::from(self.rate);
        let finite = |level: f64| level.is_finite().then_some(level);
        let integrated = finite(self.loudness.loudness_global()?);
        let momentary = finite(self.loudness.loudness_momentary()?);
        let short_term = finite(self.loudness.loudness_shortterm()?);
        let range = self.loudness.loudness_range()?;
        // Drain the interpolator only after reading the loudness windows.
        self.loudness.add_frames_f32(&[0.0; 128])?;
        Ok(Measurement {
            peak: self.peaks,
            rms: self.sums.map(|sum| (sum / self.frames.max(1) as f64).sqrt()),
            true_peak: [self.loudness.true_peak(0)?, self.loudness.true_peak(1)?],
            max_change: self.max_change,
            correlation: (left * right > 0.0).then(|| (self.cross / (left * right).sqrt()).clamp(-1.0, 1.0)),
            side_fraction: (left + right > 0.0).then(|| (0.5 - self.cross / (left + right)).clamp(0.0, 1.0)),
            band_fraction: self.bands.map(|power| if total > 0.0 { power / total } else { 0.0 }),
            momentary: momentary.filter(|_| seconds >= 0.4),
            short_term: short_term.filter(|_| seconds >= 3.0),
            integrated: integrated.filter(|_| seconds >= 0.4),
            range: (seconds >= 3.0 && integrated.is_some()).then_some(range),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stereo_reference_tone_matches_ebu_levels_and_band() {
        let mut meter = Meter::new(48000).unwrap();
        let amplitude = 10f32.powf(-23.0 / 20.0);
        let tone: Vec<_> = (0..480)
            .flat_map(|i| {
                let sample = amplitude * (std::f32::consts::TAU * i as f32 / 48.0).sin();
                [sample, sample]
            })
            .collect();
        for _ in 0..2000 {
            meter.add(&tone).unwrap();
        }
        let result = meter.finish().unwrap();
        for value in [result.integrated, result.short_term, result.momentary] {
            assert!((value.unwrap() + 23.0).abs() < 0.1, "{value:?}");
        }
        assert!(result.range.unwrap() < 0.1);
        assert!((20.0 * result.true_peak[0].log10() + 23.0).abs() < 0.3);
        assert!(result.band_fraction[2] > 0.99);
        assert_eq!(result.side_fraction, Some(0.0));
    }

    #[test]
    fn loudness_range_tracks_two_sustained_levels() {
        let mut meter = Meter::new(48000).unwrap();
        for db in [-20.0, -30.0] {
            let amplitude = 10f32.powf(db / 20.0);
            let block: Vec<_> =
                (0..4800).flat_map(|i| [amplitude * (std::f32::consts::TAU * i as f32 / 48.0).sin(); 2]).collect();
            for _ in 0..200 {
                meter.add(&block).unwrap();
            }
        }
        let result = meter.finish().unwrap();
        assert!((result.range.unwrap() - 10.0).abs() < 0.2);
        assert!((result.short_term.unwrap() + 30.0).abs() < 0.1);
    }

    #[test]
    fn intersample_peak_exceeds_the_samples_at_a_quarter_of_the_rate() {
        for rate in [44100, 48000, 96000] {
            let mut meter = Meter::new(rate).unwrap();
            let mut samples = Vec::new();
            for i in 0..rate {
                let phase = std::f64::consts::FRAC_PI_2 * f64::from(i) + std::f64::consts::FRAC_PI_4;
                let fade = f64::from(i.min(rate - 1 - i).min(1000)) / 1000.0;
                samples.extend([(phase.sin() * fade * 0.5) as f32; 2]);
            }
            meter.add(&samples).unwrap();
            let m = meter.finish().unwrap();
            assert!(m.peak[0] < 0.355);
            for peak in m.true_peak {
                assert!((-6.4..=-5.8).contains(&(20.0 * peak.log10())), "{rate}: {peak}");
            }
        }
    }

    #[test]
    fn short_antiphase_signal_has_no_loudness_window() {
        let mut meter = Meter::new(48000).unwrap();
        meter.add(&[1.25, -0.5, -1.25, 0.5]).unwrap();
        let m = meter.finish().unwrap();
        assert_eq!(m.peak, [1.25, 0.5]);
        assert_eq!(m.rms, [1.25, 0.5]);
        assert_eq!(m.correlation, Some(-1.0));
        assert_eq!(m.max_change, [2.5, 1.0]);
        assert_eq!(m.integrated, None);
        assert_eq!(m.momentary, None);
    }
}
