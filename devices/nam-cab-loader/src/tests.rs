// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use suhina_device_api::conformance::{self};

use super::*;

const SR: f64 = 48_000.0;
/// The schedule's delay, in frames: the output stream trails the input by this.
const D: usize = CHUNK;

fn loader(ir: Option<Ir>, settings: &[(usize, f64)]) -> CabLoader {
    let mut l = match ir {
        Some(ir) => CabLoader::with_ir(ir, 48_000.0).unwrap(),
        None => CabLoader::new(),
    };
    for &(index, value) in settings {
        l.set_param(index, value);
    }
    // A prepare jumps the smoothed parameters to their set values and clears the schedule.
    l.prepare(SR).expect("prepare");
    l
}

/// `frames` frames of `hz`'s sine at `level`, both sides.
fn sine(level: f64, hz: f64, frames: usize) -> Vec<f32> {
    (0..frames)
        .flat_map(|n| {
            let v = ((2.0 * std::f64::consts::PI * hz * n as f64 / SR).sin() * level) as f32;
            [v, v]
        })
        .collect()
}

/// Frames of one test signal as left/right pairs.
fn frames(signal: &[f32]) -> &[[f32; 2]] {
    signal.as_chunks::<2>().0
}

/// Amplitude of `hz` on the left, from one DFT bin, over a window from `from` on.
fn level(signal: &[[f32; 2]], hz: f64, from: usize) -> f64 {
    let frames = signal.get(from..).unwrap_or(&[]);
    let (mut re, mut im) = (0.0, 0.0);
    for (n, [l, _]) in frames.iter().enumerate() {
        let w = 2.0 * std::f64::consts::PI * hz * n as f64 / SR;
        re += f64::from(*l) * w.cos();
        im += f64::from(*l) * w.sin();
    }
    2.0 * re.hypot(im) / frames.len().max(1) as f64
}

#[test]
fn passes_the_device_conformance_checks() {
    let failures = conformance::check(&|rate| CabLoader::with_rate(rate).map(|cab| Box::new(cab) as Box<dyn Device>));
    assert!(failures.is_empty(), "{failures:#?}");
    // And with an IR, which fills the convolution but not the rules.
    let ir = Ir::from_interleaved(2, 3_000, 48_000, &{
        let mut s: Vec<f32> = (0..6_000).map(|k| (((k as f64) * 0.0021).sin() * 0.02) as f32).collect();
        s[2] = 0.5;
        s
    });
    let make = move |rate| CabLoader::with_ir(ir.clone(), rate).map(|cab| Box::new(cab) as Box<dyn Device>);
    let failures = conformance::check(&make);
    assert!(failures.is_empty(), "{failures:#?}");
}

/// A delta IR both sides; the loader without HP is a delay-line of the IR's head.
fn direct_ir() -> Ir {
    Ir::from_interleaved(2, 1, 48_000, &[1.0, 1.0])
}

#[test]
fn without_an_ir_the_signal_comes_out_one_chunk_later() {
    let mut l = loader(None, &[(param::HP, 0.0)]);
    let input = sine(0.5, 440.0, 2_000);
    let mut s = input.clone();
    l.process(&ProcessContext::default(), &mut s);
    // The stream: the input one chunk later, silence before it.
    for (n, frame) in frames(&s).iter().enumerate() {
        let want: [f32; 2] = if n >= D {
            let in_frame = frames(&input)[n - D];
            [in_frame[0], in_frame[1]]
        } else {
            [0.0, 0.0]
        };
        for (w, f) in want.iter().zip(frame) {
            assert!((f64::from(*f) - f64::from(*w)).abs() < 1e-5, "frame {n}: {f} vs {w}");
        }
    }
}

#[test]
fn a_one_sample_ir_is_unity_gain() {
    let mut l = loader(Some(direct_ir()), &[(param::HP, 0.0)]);
    let in_signal = sine(0.5, 220.0, 1_500);
    let mut s = in_signal.clone();
    l.process(&ProcessContext::default(), &mut s);
    for (n, frame) in frames(&s).iter().enumerate().skip(D + 64) {
        let want = sine(0.5, 220.0, 1_500).as_chunks::<2>().0[n - D];
        assert!((f64::from(frame[0]) - f64::from(want[0])).abs() < 1e-4, "frame {n}: {} vs {}", frame[0], want[0]);
    }
}

#[test]
fn phase_inverts_the_signal() {
    let mut a = loader(Some(direct_ir()), &[(param::HP, 0.0)]);
    let mut b = loader(Some(direct_ir()), &[(param::HP, 0.0), (param::PHASE, 1.0)]);
    let mut s = sine(0.5, 330.0, 1_500);
    let mut t = s.clone();
    a.process(&ProcessContext::default(), &mut s);
    b.process(&ProcessContext::default(), &mut t);
    for (x, y) in s.iter().zip(&t) {
        assert!((f64::from(*x) + f64::from(*y)).abs() < 1e-5, "{x} vs -{y}");
    }
}

#[test]
fn the_delay_holds_a_pulse_back() {
    let mut l = loader(Some(direct_ir()), &[(param::HP, 0.0), (param::DELAY, 0.002)]);
    // A one-frame pulse at pair 20, as a full interleaved stream.
    let mut s = vec![0.0f32; 1_500 * 2];
    let want_pulse = D + 20 + (0.002 * SR).round() as usize;
    s[2 * 20] = 1.0;
    l.process(&ProcessContext::default(), &mut s);
    for (n, frame) in frames(&s).iter().enumerate() {
        let want = if n == want_pulse { 1.0 } else { 0.0 };
        assert!((f64::from(frame[0]) - want).abs() < 1e-6, "frame {n}: {} vs {want}", frame[0]);
    }
}

#[test]
fn the_volume_sets_the_level() {
    let mut l = loader(Some(direct_ir()), &[(param::HP, 0.0), (param::VOLUME, -12.0)]);
    let mut s = sine(0.5, 1_000.0, 9_600);
    l.process(&ProcessContext::default(), &mut s);
    let high = level(frames(&s), 1_000.0, D + 4_800);
    assert!((high - 0.1256).abs() < 0.01, "level {high}");
}

#[test]
fn the_treble_cut_quiets_high_tones_only() {
    let mut cut = loader(Some(direct_ir()), &[(param::HP, 0.0), (param::TREBLE, -24.0)]);
    let mut s = sine(0.5, 12_000.0, 9_600);
    cut.process(&ProcessContext::default(), &mut s);
    let high = level(frames(&s), 12_000.0, D + 4_800);
    let mut low_signal = sine(0.5, 300.0, 9_600);
    cut.process(&ProcessContext::default(), &mut low_signal);
    let low = level(frames(&low_signal), 300.0, D + 4_800);
    assert!((high - 0.06).abs() < 0.05, "high {high}");
    assert!((low - 0.5).abs() < 0.05, "low {low}");
}

#[test]
fn hp_takes_the_rumble_out() {
    let mut on = loader(Some(direct_ir()), &[(param::HP, 1.0)]);
    let mut s = sine(0.5, 40.0, 9_600);
    on.process(&ProcessContext::default(), &mut s);
    let rumble = level(frames(&s), 40.0, D + 4_800);
    assert!(rumble < 0.2, "rumble {rumble}");
    let mut off = loader(Some(direct_ir()), &[(param::HP, 0.0)]);
    let mut t = sine(0.5, 40.0, 9_600);
    off.process(&ProcessContext::default(), &mut t);
    assert!((level(frames(&t), 40.0, D + 4_800) - 0.5).abs() < 0.02);
}

#[test]
fn hp_turning_back_on_starts_from_a_cleared_filter() {
    // Put the highpass in a state a bypassed filter would keep; switching it back on must
    // clear that state rather than resuming from the samples before the bypass.
    let mut l = loader(Some(direct_ir()), &[(param::HP, 1.0)]);
    for _ in 0..100 {
        let _ = l.sides[0].hp.process(1.0);
    }
    l.set_param(param::HP, 1.0);
    assert_ne!(l.sides[0].hp.process(0.0), 0.0, "a write that keeps HP on keeps its history");
    l.set_param(param::HP, 0.0);
    l.set_param(param::HP, 1.0);
    assert_eq!(l.sides[0].hp.process(0.0), 0.0, "the highpass kept its bypassed state");
}

#[test]
fn a_mono_ir_feeds_both_sides() {
    // A two-tap mono IR: each side runs through the same taps, so a pulse in both repeats in
    // both.
    let ir = Ir::from_interleaved(1, 2, 48_000, &[0.5, 0.25]);
    let mut l = loader(Some(ir), &[(param::HP, 0.0)]);
    let mut s = vec![0.0f32; 1_200 * 2];
    s[2 * 40] = 1.0;
    s[2 * 40 + 1] = 1.0;
    l.process(&ProcessContext::default(), &mut s);
    for (n, frame) in frames(&s).iter().enumerate() {
        let want = if n == 40 + D {
            0.5
        } else if n == 41 + D {
            0.25
        } else {
            0.0
        };
        assert!((f64::from(frame[0]) - want).abs() < 1e-6, "left frame {n}: {} vs {want}", frame[0]);
        assert!((f64::from(frame[1]) - want).abs() < 1e-6, "right frame {n}: {} vs {want}", frame[1]);
    }
}

/// A stereo 32-bit float `.wav` at `rate` whose frames are `left` and `right` (the shorter list
/// is padded with zeros).
fn stereo_wav(rate: u32, left: &[f32], right: &[f32]) -> Vec<u8> {
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: rate,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut bytes = std::io::Cursor::new(Vec::new());
    let mut writer = hound::WavWriter::new(&mut bytes, spec).expect("the writer opens");
    for n in 0..left.len().max(right.len()) {
        writer.write_sample(left.get(n).copied().unwrap_or(0.0)).expect("the sample is written");
        writer.write_sample(right.get(n).copied().unwrap_or(0.0)).expect("the sample is written");
    }
    writer.finalize().expect("the wav is finished");
    bytes.into_inner()
}

#[test]
fn an_ir_file_at_another_rate_is_resampled_and_convolved() {
    // A 44.1 kHz file of 8 frames, a single impulse of one half, read for a 48 kHz project. It
    // is shorter than the resampler's kernel; it must still convolve (the sound comes out at
    // half its level) and not fall away to nothing, which would pass the sound through.
    let wav = stereo_wav(44_100, &[0.5], &[0.5, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
    let ir = super::ir::read_bytes(&wav, 48_000).expect("the ir reads");
    assert_eq!(ir.sample_rate, 48_000);
    assert!(ir.frames() > 0);
    let mut l = CabLoader::with_ir(ir, 48_000.0).unwrap();
    l.set_param(param::HP, 0.0);
    l.prepare(SR).expect("prepare");
    let mut s = sine(0.5, 700.0, 9_600);
    l.process(&ProcessContext::default(), &mut s);
    assert!(s.iter().all(|v| v.is_finite()));
    let level = level(frames(&s), 700.0, D + 4_800);
    assert!((level - 0.25).abs() < 0.02, "level {level}");
}

/// A consistent 8-bit mono PCM WAV at `rate`, whose byte rate fits even `u32::MAX`; the reader
/// must refuse the rate before it refuses the format.
fn pcm8_wav(rate: u32) -> Vec<u8> {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&37u32.to_le_bytes());
    bytes.extend_from_slice(b"WAVE");
    bytes.extend_from_slice(b"fmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&rate.to_le_bytes());
    bytes.extend_from_slice(&rate.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&8u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&1u32.to_le_bytes());
    bytes.push(0);
    bytes
}

/// A one-channel 64-bit float WAV, either plain IEEE float or WAVE_FORMATEXTENSIBLE.
fn float64_wav(rate: u32, samples: &[f64], extensible: bool) -> Vec<u8> {
    let mut fmt = Vec::new();
    fmt.extend_from_slice(&(if extensible { 0xfffeu16 } else { 3u16 }).to_le_bytes());
    fmt.extend_from_slice(&1u16.to_le_bytes());
    fmt.extend_from_slice(&rate.to_le_bytes());
    fmt.extend_from_slice(&(rate * 8).to_le_bytes());
    fmt.extend_from_slice(&8u16.to_le_bytes());
    fmt.extend_from_slice(&64u16.to_le_bytes());
    if extensible {
        fmt.extend_from_slice(&22u16.to_le_bytes());
        fmt.extend_from_slice(&64u16.to_le_bytes());
        fmt.extend_from_slice(&4u32.to_le_bytes());
        fmt.extend_from_slice(&[
            0x03, 0x00, 0x00, 0x00, 0x00, 0x00, 0x10, 0x00, 0x80, 0x00, 0x00, 0xaa, 0x00, 0x38, 0x9b, 0x71,
        ]);
    }
    let data_len = (samples.len() * 8) as u32;
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(4 + 8 + fmt.len() as u32 + 8 + data_len).to_le_bytes());
    bytes.extend_from_slice(b"WAVE");
    bytes.extend_from_slice(b"fmt ");
    bytes.extend_from_slice(&(fmt.len() as u32).to_le_bytes());
    bytes.extend_from_slice(&fmt);
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data_len.to_le_bytes());
    for sample in samples {
        bytes.extend_from_slice(&sample.to_le_bytes());
    }
    bytes
}

#[test]
fn a_64_bit_float_ir_decodes_for_both_float_headers() {
    for extensible in [false, true] {
        let wav = float64_wav(48_000, &[0.5, -0.25, 0.125, 0.0], extensible);
        let ir = super::ir::read_bytes(&wav, 48_000).expect("the 64-bit float IR reads");
        assert_eq!(ir.sample_rate, 48_000);
        assert_eq!(ir.frames(), 4, "extensible {extensible}");
        assert_eq!(ir.side(0), &[0.5, -0.25, 0.125, 0.0], "extensible {extensible}");
    }
}

#[test]
fn a_malformed_64_bit_float_ir_is_refused() {
    for extensible in [false, true] {
        let fmt_len = if extensible { 40u32 } else { 16 };
        // A data chunk outside the declared RIFF container.
        let mut wav = float64_wav(48_000, &[0.5, -0.25], extensible);
        wav[4..8].copy_from_slice(&(12 + fmt_len).to_le_bytes());
        let error = super::ir::read_bytes(&wav, 48_000).expect_err("data outside the container is refused");
        assert!(error.contains("missing data"), "extensible {extensible}: {error}");

        // A float64 fmt chunk without a data chunk.
        let mut wav = float64_wav(48_000, &[], extensible);
        wav.truncate((20 + fmt_len) as usize);
        wav[4..8].copy_from_slice(&(12 + fmt_len).to_le_bytes());
        let error = super::ir::read_bytes(&wav, 48_000).expect_err("missing data is refused");
        assert!(error.contains("missing data"), "extensible {extensible}: {error}");
    }

    // A data chunk that claims more bytes than the container holds.
    let mut wav = float64_wav(48_000, &[0.5], false);
    wav[40..44].copy_from_slice(&16u32.to_le_bytes());
    wav[4..8].copy_from_slice(&(36u32 + 16).to_le_bytes());
    assert!(super::ir::read_bytes(&wav, 48_000).is_err());

    // A block alignment that does not match 64-bit mono samples.
    let mut wav = float64_wav(48_000, &[0.5], false);
    wav[32..34].copy_from_slice(&4u16.to_le_bytes());
    assert!(super::ir::read_bytes(&wav, 48_000).is_err());

    // Out-of-range rates and channel counts on the 64-bit path.
    for rate in [0u32, 7_999, 384_001] {
        let error = super::ir::read_bytes(&float64_wav(rate, &[0.5], false), 48_000).expect_err("bad rate refused");
        assert!(error.contains("sample rate"), "rate {rate}: {error}");
    }
    for (channels, block_align) in [(0u16, 0u16), (3u16, 24u16)] {
        let mut wav = float64_wav(48_000, &[0.5], false);
        wav[22..24].copy_from_slice(&channels.to_le_bytes());
        wav[32..34].copy_from_slice(&block_align.to_le_bytes());
        wav[28..32].copy_from_slice(&(48_000u32 * u32::from(block_align)).to_le_bytes());
        let error = super::ir::read_bytes(&wav, 48_000).expect_err("bad channels refused");
        assert!(error.contains("channels"), "channels {channels}: {error}");
    }
    for rate in [8_000u32, 384_000] {
        assert!(super::ir::read_bytes(&float64_wav(rate, &[0.5], false), rate).is_ok(), "rate {rate}");
    }

    // More frames than the convolver holds.
    let long = vec![0.0f64; suhina_dsp::convolver::MAX_FRAMES + 1];
    let error = super::ir::read_bytes(&float64_wav(48_000, &long, false), 48_000).expect_err("too long refused");
    assert!(error.contains("frames"), "{error}");
}

#[test]
fn a_mismatched_ir_is_resampled_when_the_loader_is_made_or_prepared() {
    let mut data = vec![0.0f32; 441];
    data[440] = 1.0;
    let ir = Ir::from_interleaved(1, 441, 44_100, &data);
    let mut direct = CabLoader::with_ir(ir.clone(), 48_000.0).expect("made at 48 kHz");
    direct.set_param(param::HP, 0.0);
    let mut moved = CabLoader::with_ir(ir, 44_100.0).expect("made at 44.1 kHz");
    moved.set_param(param::HP, 0.0);
    moved.prepare(SR).expect("prepared at 48 kHz");
    for (name, l) in [("made at 48 kHz", &mut direct), ("prepared at 48 kHz", &mut moved)] {
        let mut s = vec![0.0f32; 2 * 1_400];
        s[2 * 20] = 1.0;
        s[2 * 20 + 1] = 1.0;
        l.process(&ProcessContext::default(), &mut s);
        let peak = (0..1_400).max_by(|&a, &b| frames(&s)[a][0].abs().total_cmp(&frames(&s)[b][0].abs())).unwrap_or(0);
        let want = D + 20 + 479;
        assert!(peak.abs_diff(want) <= 1, "{name}: peak at {peak}, wanted {want}");
        assert!(frames(&s)[peak][0].abs() > 0.3, "{name}: peak {}", frames(&s)[peak][0]);
    }
}

#[test]
fn an_ir_with_an_unsupported_rate_or_channel_count_is_refused() {
    for rate in [0u32, 1, 7_999, 384_001, u32::MAX] {
        let wav = pcm8_wav(rate);
        let error = super::ir::read_bytes(&wav, 48_000).expect_err("a bad rate is refused");
        assert!(error.contains("sample rate"), "rate {rate}: {error}");
    }
    // A supported boundary rate passes Hound and the loader's rate guard, then fails on
    // the fixture's 8-bit format rather than on its rate.
    let boundary = super::ir::read_bytes(&pcm8_wav(8_000), 48_000).expect_err("8-bit is unsupported");
    assert!(boundary.contains("wav format"), "{boundary}");
    // A tiny header declaring many channels and frames must be refused before it allocates
    // samples from those header fields.
    const CHANNELS: u16 = 4_096;
    const FRAMES: u32 = 60_000;
    let data_len = FRAMES * u32::from(CHANNELS) * 2;
    let mut header = Vec::new();
    header.extend_from_slice(b"RIFF");
    header.extend_from_slice(&(36u32.wrapping_add(data_len)).to_le_bytes());
    header.extend_from_slice(b"WAVE");
    header.extend_from_slice(b"fmt ");
    header.extend_from_slice(&16u32.to_le_bytes());
    header.extend_from_slice(&1u16.to_le_bytes());
    header.extend_from_slice(&CHANNELS.to_le_bytes());
    header.extend_from_slice(&48_000u32.to_le_bytes());
    header.extend_from_slice(&(48_000u32 * u32::from(CHANNELS) * 2).to_le_bytes());
    header.extend_from_slice(&(CHANNELS * 2).to_le_bytes());
    header.extend_from_slice(&16u16.to_le_bytes());
    header.extend_from_slice(b"data");
    header.extend_from_slice(&data_len.to_le_bytes());
    assert!(super::ir::read_bytes(&header, 48_000).is_err());
}

#[test]
fn the_odd_trailing_sample_is_left_alone() {
    let mut l = loader(None, &[]);
    let mut s = vec![7.0f32; 5];
    l.process(&ProcessContext::default(), &mut s);
    // The odd trailing sample of the buffer's end is left as it is.
    assert_eq!(s[4], 7.0);
}

#[test]
fn a_longer_ir_convolves_finitely() {
    let mut taps = vec![0.0f32; 3_000];
    for (k, tap) in taps.iter_mut().enumerate().skip(1) {
        *tap = (((k as f64) * 0.0003).exp() * 0.05 * (0.5 + 0.5 * ((k as f64) * 0.011).sin())) as f32;
    }
    taps[0] = 0.8;
    let ir = Ir::from_interleaved(2, 1_500, 48_000, &taps);
    let mut l = loader(Some(ir), &[(param::HP, 0.0)]);
    let mut s = sine(0.5, 2_000.0, 9_600);
    l.process(&ProcessContext::default(), &mut s);
    for &v in &s {
        assert!(v.is_finite(), "{v}");
    }
    let level = level(frames(&s), 2_000.0, D + 4_800);
    assert!(level > 1e-4, "level {level}");
}

/// The reader normalizes every integer width to ±1: a full-scale 24-bit sample (the width the
/// real IR packs come in) must not come out divided by i32's range — 48 dB of missing gain.
#[test]
fn the_reader_normalizes_each_integer_width_to_its_own_range() {
    let dir = std::env::temp_dir().join(format!("suhina-cab-ir-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("the folder is made");
    for (bits, peak_i) in [(16_u16, 16_384_i32), (24, 8_188_608), (32, 2_147_483_647 / 2)] {
        let path = dir.join(format!("ir-{bits}.wav"));
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 48_000,
            bits_per_sample: bits,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::create(&path, spec).expect("the writer opens");
        writer.write_sample(peak_i).expect("the sample is written");
        drop(writer);
        let ir = super::ir::read(&path, 48_000).expect("the ir reads");
        let peak = ir.side(0).iter().fold(0.0f32, |m, v| m.max(v.abs()));
        let expected = peak_i as f64 / f64::from(1_u32 << (bits - 1));
        assert!((peak as f64 - expected).abs() < 1e-3, "{bits}-bit: peak {peak}, expected {expected}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
