// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// Feeds `input` through `resampler` in calls of `chunk` input frames, collecting every
/// output frame the feed produced; the stream's last `HALF_TAPS + 1` input frames' outputs
/// stay queued, as no flush ends it.
fn run(resampler: &mut Resampler, input: &[f64], chunk: usize) -> Vec<f64> {
    let cap = input.len() * 2 + TAPS;
    let mut out = vec![0.0f64; cap];
    let mut at = 0usize;
    let mut fed = 0usize;
    while fed < input.len() {
        let take = chunk.min(input.len() - fed);
        fed += take;
        at += resampler.process(&input[fed - take..fed], &mut out[at..]);
    }
    out.truncate(at);
    out
}

/// Feeds all of `input` in one call after the stream is sized for it, then flushes the tail
/// into a roomy buffer; the reference every divided stream must reproduce completely.
fn full_stream(from: f64, to: f64, input: &[f64]) -> Vec<f64> {
    let mut resampler = Resampler::new(from, to);
    let mut out = vec![0.0f64; input.len() * 20 + 2_048];
    let done = resampler.process_partial(input, &mut out);
    assert_eq!(done.consumed, input.len());
    let mut written = done.written;
    loop {
        let n = resampler.flush(&mut out[written..]);
        if n == 0 {
            break;
        }
        written += n;
    }
    out.truncate(written);
    out
}

/// Streams `input` with [`Resampler::process_partial`] in the given input, output and flush
/// slice sizes, reassembling every written frame until the stream and its flush are done.
fn stream_with_output(
    resampler: &mut Resampler,
    input: &[f64],
    input_chunk: usize,
    output_chunk: usize,
    flush_chunk: usize,
) -> Vec<f64> {
    let mut out = Vec::new();
    let mut buf = vec![0.0f64; output_chunk];
    let mut fed = 0usize;
    while fed < input.len() {
        let take = input_chunk.min(input.len() - fed);
        let mut offset = 0usize;
        while offset < take {
            let done = resampler.process_partial(&input[fed + offset..fed + take], &mut buf);
            offset += done.consumed;
            out.extend_from_slice(&buf[..done.written]);
            assert!(done.consumed > 0 || done.written > 0, "no progress with output room");
        }
        fed += offset;
    }
    let mut flush_buf = vec![0.0f64; flush_chunk];
    loop {
        let n = resampler.flush(&mut flush_buf);
        out.extend_from_slice(&flush_buf[..n]);
        if n == 0 {
            break;
        }
    }
    out
}

#[test]
fn a_flushed_stream_holds_all_of_its_time() {
    // `process` with no input drains nothing; `flush` gives the frames up to the input's end.
    let input = vec![0.25f64; 1_000];
    let mut line = Resampler::new(44_100.0, 48_000.0);
    let mut out = vec![0.0f64; 1_200];
    let mut at = line.process(&input, &mut out);
    assert_eq!(line.process(&[], &mut out[at..]), 0);
    at += line.flush(&mut out[at..]);
    let want = 1_000.0 * 48_000.0 / 44_100.0;
    assert!((at as f64 - want).abs() <= 1.0, "{at}");
}

#[test]
fn a_flushed_stream_stops_at_the_inputs_end() {
    for (from, to, frames) in [
        (8_000.0, 384_000.0, 0),
        (8_000.0, 384_000.0, 1_000),
        (8_000.0, 196_000.0, 2),
        (48_000.0, 192_000.0, 1_024),
        (44_100.0, 48_000.0, 1_000),
        (96_000.0, 44_100.0, 1),
    ] {
        let input = vec![0.25f64; frames];
        let want = (frames as f64 * to / from).ceil() as usize;
        let mut line = Resampler::new(from, to);
        let mut out = vec![0.0f64; want.max(64) + 64];
        let done = line.process_partial(&input, &mut out);
        assert_eq!(done.consumed, frames);
        let mut written = done.written;
        loop {
            let n = line.flush(&mut out[written..]);
            if n == 0 {
                break;
            }
            written += n;
        }
        assert_eq!(written, want, "{from} -> {to}, {frames} frames");
    }
}

#[test]
fn a_constant_signal_survives_both_legs() {
    // A 44.1 kHz project into a 48 kHz model and back to 44.1 kHz.
    let input = vec![1.0f64; 2_000];
    let mid = run(&mut Resampler::new(44_100.0, 48_000.0), &input, 256);
    let steady = &mid[mid.len() / 2..];
    let back = run(&mut Resampler::new(48_000.0, 44_100.0), steady, 256);
    for &y in back.iter().skip(48) {
        assert!((y - 1.0).abs() < 1e-9, "{y}");
    }
}

#[test]
fn an_impulse_spreads_over_the_kernel_and_nowhere_else() {
    let mut input = vec![0.0f64; 400];
    input[200] = 1.0;
    let out = run(&mut Resampler::new(44_100.0, 48_000.0), &input, 256);
    assert!(!out.is_empty());
    // The impulse's time in the output rate is 200 * 48 / 44.1 = 217.7; the kernel's spread
    // sits around it and the rest is quiet. The stream starts the instant, so the impulse
    // is where its time says.
    let impulse_time = 200.0 * 48_000.0 / 44_100.0;
    let strongest = out
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.partial_cmp(b.1).unwrap_or(std::cmp::Ordering::Equal))
        .map_or(0, |(i, _)| i);
    assert!((strongest as f64 - impulse_time).abs() <= 2.0, "peak at {strongest} of {}", out.len());
    for (i, &y) in out.iter().enumerate() {
        if (i as f64 - impulse_time).abs() > 2.0 * HALF_TAPS as f64 {
            assert!(y.abs() < 1e-7, "tail {i}: {y}");
        }
    }
    // The stream has almost all of the 400 inputs' worth of output: everything except the
    // kernel's last half, which waits for input that never came.
    assert!(out.len() >= (400.0_f64 * 44_100.0 / 48_000.0).round() as usize);
}

#[test]
fn the_output_never_depends_on_how_the_feed_is_divided() {
    let input: Vec<f64> = (0..2_000).map(|i| (i as f64 * 0.017).sin()).collect();
    let one = run(&mut Resampler::new(48_000.0, 44_100.0), &input, input.len());
    let seven = run(&mut Resampler::new(48_000.0, 44_100.0), &input, 7);
    assert_eq!(one, seven);
}

#[test]
fn a_small_output_slice_leaves_the_whole_stream_for_a_retry() {
    // `process` is all-or-nothing when its output is too small: it consumes and writes
    // nothing, so the caller can retry with enough room and the result is the full stream.
    let input: Vec<f64> = (0..100).map(|i| ((i as f64) * 0.05).sin()).collect();
    let reference = full_stream(48_000.0, 96_000.0, &input);
    let mut line = Resampler::new(48_000.0, 96_000.0);
    let mut small = [0.0f64; 2];
    assert_eq!(line.process(&input, &mut small), 0);
    assert_eq!(small, [0.0; 2]);
    let mut untouched = [0.0f64; 64];
    assert_eq!(line.process(&[], &mut untouched), 0);
    // Zero-length output does nothing, for either entry point.
    let mut nothing: [f64; 0] = [];
    assert_eq!(line.process(&input, &mut nothing), 0);
    assert_eq!(line.process_partial(&input, &mut nothing), Processed { consumed: 0, written: 0 });
    let mut out = vec![0.0f64; input.len() * 4 + 1_024];
    let mut written = line.process(&input, &mut out);
    assert!(written > 0);
    loop {
        let n = line.flush(&mut out[written..]);
        if n == 0 {
            break;
        }
        written += n;
    }
    out.truncate(written);
    assert_eq!(out, reference);
}

#[test]
fn streaming_matches_a_full_buffer_at_every_block_and_output_division() {
    let input: Vec<f64> =
        (0..257).map(|i| ((i as f64) * 0.031).sin() * 0.7 + ((i as f64) * 0.113).cos() * 0.2).collect();
    let rates = [
        (48_000.0, 192_000.0),
        (192_000.0, 48_000.0),
        (44_100.0, 48_000.0),
        (48_000.0, 44_100.0),
        (96_000.0, 44_100.0),
        (8_000.0, 48_000.0),
    ];
    for (from, to) in rates {
        let reference = full_stream(from, to, &input);
        for (input_chunk, output_chunk, flush_chunk) in [(1, 1, 1), (7, 2, 3), (64, 1, 5), (257, 17, 64), (13, 256, 7)]
        {
            let mut line = Resampler::new(from, to);
            let got = stream_with_output(&mut line, &input, input_chunk, output_chunk, flush_chunk);
            assert_eq!(
                got, reference,
                "rates {from} -> {to}, slices input {input_chunk}, output {output_chunk}, flush {flush_chunk}"
            );
        }
    }
}

#[test]
fn a_zero_length_output_slice_keeps_pending_work() {
    let input: Vec<f64> = (0..200).map(|i| ((i as f64) * 0.07).sin()).collect();
    let reference = full_stream(48_000.0, 192_000.0, &input);
    let mut line = Resampler::new(48_000.0, 192_000.0);
    let mut buf = [0.0f64; 5];
    let done = line.process_partial(&input, &mut buf);
    assert!(done.written > 0);
    let mut empty: [f64; 0] = [];
    assert_eq!(line.process_partial(&input[done.consumed..], &mut empty), Processed { consumed: 0, written: 0 });
    // The pending outputs and the rest of the input are still there to finish.
    let mut rest = Vec::new();
    rest.extend_from_slice(&buf[..done.written]);
    let mut offset = done.consumed;
    while offset < input.len() {
        let done = line.process_partial(&input[offset..], &mut buf);
        offset += done.consumed;
        rest.extend_from_slice(&buf[..done.written]);
        assert!(done.consumed > 0 || done.written > 0);
    }
    loop {
        let n = line.flush(&mut buf[..3]);
        rest.extend_from_slice(&buf[..n]);
        if n == 0 {
            break;
        }
    }
    assert_eq!(rest, reference);
}

#[test]
fn a_steady_signal_comes_out_at_its_level() {
    let out = run(&mut Resampler::new(48_000.0, 96_000.0), &vec![0.5f64; 400], 64);
    for &y in out.iter().skip(64).take(200) {
        assert!((y - 0.5).abs() < 1e-9, "{y}");
    }
}

#[test]
fn a_tone_above_the_target_rate_is_not_aliased_in() {
    // A 30 kHz tone at 96 kHz resampled to 48 kHz: above the target's Nyquist, so it has
    // to come out as near-silence. With the cutoff left at the input's Nyquist it came
    // through at full amplitude, folded to 18 kHz.
    let input: Vec<f64> =
        (0..24_000).map(|i| (std::f64::consts::TAU * 30_000.0 * i as f64 / 96_000.0).sin() * 0.5).collect();
    let out = run(&mut Resampler::new(96_000.0, 48_000.0), &input, 512);
    let steady = &out[out.len() / 2..];
    let peak = steady.iter().fold(0.0f64, |a, v| a.max(v.abs()));
    assert!(peak < 0.02, "the out-of-band tone survived at {peak}");
}

#[test]
fn a_tone_below_both_nyquists_comes_through() {
    let input: Vec<f64> =
        (0..24_000).map(|i| (std::f64::consts::TAU * 5_000.0 * i as f64 / 96_000.0).sin() * 0.5).collect();
    let out = run(&mut Resampler::new(96_000.0, 48_000.0), &input, 512);
    let steady = &out[out.len() / 2..];
    let peak = steady.iter().fold(0.0f64, |a, v| a.max(v.abs()));
    assert!(peak > 0.45, "the in-band tone lost level: {peak}");
}

#[test]
fn hostile_frames_are_silence_and_outputs_stay_finite() {
    let input = [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 1.0, 1.0, 0.0];
    let out = run(&mut Resampler::new(44_100.0, 48_000.0), &input, 3);
    for &y in &out {
        assert!(y.is_finite(), "{y}");
    }
}

#[test]
fn equal_rates_are_left_to_the_device() {
    assert!(Resampler::new(48_000.0, 48_000.0).passthrough());
    assert!(!Resampler::new(48_000.0, 96_000.0).passthrough());
}

#[test]
fn an_exact_output_slice_still_consumes_all_input() {
    for (from, to, frames) in [(48_000.0, 8_000.0, 30usize), (192_000.0, 48_000.0, 206)] {
        let input: Vec<f64> =
            (0..frames).map(|i| if i + 1 == frames { 1.0 } else { (i as f64 * 0.07).sin() }).collect();
        let reference = full_stream(from, to, &input);
        let mut probe = Resampler::new(from, to);
        let mut room = vec![0.0f64; frames * 4 + 256];
        let needed = probe.process(&input, &mut room);
        assert!(needed > 0, "{from} -> {to}");
        let mut exact = Resampler::new(from, to);
        let mut first = vec![0.0f64; needed];
        assert_eq!(exact.process(&input, &mut first), needed, "{from} -> {to}");
        let mut all = vec![0.0f64; reference.len() + 64];
        all[..needed].copy_from_slice(&first);
        let mut written = needed;
        loop {
            let n = exact.flush(&mut all[written..]);
            if n == 0 {
                break;
            }
            written += n;
        }
        all.truncate(written);
        assert_eq!(all, reference, "{from} -> {to}");
    }
}

#[test]
fn extreme_finite_rates_still_convert_and_stay_audible() {
    // Huge rates whose product with the output count overflows must not cut the stream short.
    let input: Vec<f64> = (0..100).map(|i| (i as f64 * 0.1).sin()).collect();
    let mut line = Resampler::new(1e308, 9e307);
    let mut out = vec![0.0f64; 200];
    let done = line.process_partial(&input, &mut out);
    assert_eq!(done.consumed, input.len());
    let mut written = done.written;
    loop {
        let n = line.flush(&mut out[written..]);
        if n == 0 {
            break;
        }
        written += n;
    }
    assert_eq!(written, 90);
    assert!(out[..written].iter().any(|v| v.abs() > 1e-6));

    // A very large upsampling ratio keeps tiny taps that still sum to one, not silence.
    let mut tiny = Resampler::new(48_000.0, 1e-9);
    let input = vec![1.0f64; 100];
    let mut out = [0.0f64; 8];
    let done = tiny.process_partial(&input, &mut out);
    assert_eq!(done.consumed, input.len());
    assert_eq!(done.written, 1);
    assert!(out[0] > 0.1 && out[0].is_finite(), "{}", out[0]);
}

#[test]
fn a_non_finite_derived_ratio_never_makes_a_nan_timestamp() {
    let mut empty = Resampler::new(1e308, 1e-9);
    let mut out = [0.0f64; 8];
    assert_eq!(empty.process_partial(&[], &mut out), Processed { consumed: 0, written: 0 });
    assert_eq!(empty.process(&[], &mut out), 0);
    assert_eq!(empty.flush(&mut out), 0);

    let mut line = Resampler::new(1e308, 1e-9);
    let input = [0.25f64; 30];
    let done = line.process_partial(&input, &mut out);
    assert_eq!(done.consumed, input.len());
    assert_eq!(done.written, 1);
    assert!(out[0].is_finite());
    assert_eq!(line.flush(&mut out), 0);
}

#[test]
fn reset_starts_over() {
    let mut line = Resampler::new(48_000.0, 96_000.0);
    let first = run(&mut line, &vec![0.5f64; 200], 64);
    line.reset();
    let fresh = Resampler::new(48_000.0, 96_000.0);
    assert_eq!(line.table, fresh.table);
    assert_eq!(line.history.as_ref(), fresh.history.as_ref());
    assert_eq!(line.fed, 0);
    assert_eq!(line.produced, 0.0);
    let again = run(&mut line, &vec![0.5f64; 200], 64);
    assert_eq!(first, again);
}
