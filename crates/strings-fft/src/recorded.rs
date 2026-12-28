// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Recorded arco. The original bow contact, vibrato and room are already in each
//! take. Play exactly one dynamic layer so two takes never beat against each other.

mod bank;

use super::FftInstrument;

const RATE: f64 = 32_000.0;
const HEADER: usize = 44;

struct Take {
    // All files here are fixed-format mono PCM16, not user-supplied WAVs.
    wav: &'static [u8],
    loop_start: Option<usize>,
}

impl Take {
    fn sample(&self, frame: usize) -> f32 {
        let i = HEADER + 2 * frame;
        f32::from(i16::from_le_bytes([self.wav[i], self.wav[i + 1]])) / 32768.0
    }
}

struct Region {
    key: u8,
    // Sustains select a dynamic layer. Short bows alternate two performances.
    takes: [Take; 2],
}

#[derive(Clone, Copy)]
struct Voice {
    key: u8,
    take: &'static Take,
    position: f64,
    increment: f64,
    gain: f32,
    release: f32,
    release_step: f32,
}

impl Voice {
    fn release(&mut self, frames: f32) {
        if self.release_step == 0.0 {
            self.release_step = frames.recip();
        }
    }

    fn next(&mut self, bend: f32) -> f32 {
        let i = self.position as usize;
        let frames = (self.take.wav.len() - HEADER) / 2;
        let j = if i + 1 < frames { i + 1 } else { self.take.loop_start.unwrap_or(i) };
        let a = self.take.sample(i);
        let x = a + (self.take.sample(j) - a) * (self.position - i as f64) as f32;
        // The last 300 ms of each recording already crossfade into its own loop.
        self.position += self.increment * f64::from(bend);
        if self.position >= frames as f64 {
            if let Some(start) = self.take.loop_start {
                self.position -= (frames - start) as f64;
            } else {
                // Short bows ring out once even if the player holds down the key.
                self.release = 0.0;
                return 0.0;
            }
        }
        let fade = self.release * self.release * (3.0 - 2.0 * self.release);
        self.release -= self.release_step;
        x * self.gain * fade
    }
}

pub(super) struct Recordings {
    sustained: &'static [Region],
    short: &'static [Region],
    alternate: [bool; 128],
    // Four active notes plus room for releases. Reuse the quietest release first.
    voices: [Option<Voice>; 8],
    sounding: bool,
    expression: f32,
    muted: f32,
}

impl Recordings {
    pub(super) fn new(instrument: FftInstrument) -> Self {
        let (sustained, short) = match instrument {
            FftInstrument::Violin => (bank::VIOLIN, bank::VIOLIN_SHORT),
            FftInstrument::Viola => (bank::VIOLA, bank::VIOLA_SHORT),
            FftInstrument::Cello => (bank::CELLO, bank::CELLO_SHORT),
            FftInstrument::Bass => (bank::BASS, bank::BASS_SHORT),
        };
        Self {
            sustained,
            short,
            alternate: [false; 128],
            voices: [None; 8],
            sounding: false,
            expression: 1.0,
            muted: 0.0,
        }
    }

    pub(super) fn reset(&mut self) {
        self.voices.fill(None);
        self.alternate.fill(false);
        self.sounding = false;
        self.muted = 0.0;
    }

    pub(super) fn note_on(&mut self, key: u8, velocity: f32, volume: f32, short: bool) {
        let regions = if short { self.short } else { self.sustained };
        let Some(region) = regions.iter().min_by_key(|r| r.key.abs_diff(key)) else { return };
        let slot = self.voices.iter().position(Option::is_none).or_else(|| {
            self.voices
                .iter()
                .enumerate()
                .filter_map(|(i, v)| v.filter(|v| v.release_step > 0.0).map(|v| (i, v.gain * v.release)))
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(i, _)| i)
        });
        let Some(slot) = slot else { return };
        if !self.sounding {
            self.expression = volume;
            self.muted = 0.0;
        }
        let semitones = f64::from(key) - f64::from(region.key);
        let second = if short {
            let switch = &mut self.alternate[usize::from(region.key)];
            let take = *switch;
            *switch = !take;
            take
        } else {
            velocity >= 0.5
        };
        self.voices[slot] = Some(Voice {
            key,
            take: &region.takes[usize::from(second)],
            position: 0.0,
            increment: RATE / super::SYNTH_SAMPLE_RATE_HZ * (semitones / 12.0).exp2(),
            gain: velocity,
            release: 1.0,
            release_step: 0.0,
        });
        self.sounding = true;
    }

    pub(super) fn release(&mut self, key: Option<u8>, rate: f32) {
        let frames = 1000.0 + 10000.0 * (1.0 - rate);
        for voice in self.voices.iter_mut().flatten() {
            if key.is_none_or(|key| key == voice.key) {
                voice.release(frames);
            }
        }
    }

    pub(super) fn next(&mut self, bend: f32, volume: f32, mute: bool) -> f32 {
        if !self.sounding {
            return 0.0;
        }
        // Smooth controller changes over about 5 ms at the native engine rate.
        self.expression += (volume - self.expression) / 240.0;
        self.sounding = false;
        let mut sum = 0.0;
        for slot in &mut self.voices {
            if let Some(voice) = slot {
                sum += voice.next(bend);
                if voice.release <= 0.0 {
                    *slot = None;
                } else {
                    self.sounding = true;
                }
            }
        }
        self.muted += 0.13 * (sum - self.muted);
        self.expression * if mute { self.muted * 0.65 } else { sum }
    }
}
