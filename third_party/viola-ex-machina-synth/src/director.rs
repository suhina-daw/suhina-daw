// Copyright 2026 by Peter Eastman
//
// This file is part of Viola Ex Machina.
//
// Viola Ex Machina is free software: you can redistribute it and/or modify it under the terms
// of the GNU Lesser General Public License as published by the Free Software Foundation, either
// version 2.1 of the License, or (at your option) any later version.
//
// Viola Ex Machina is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY;
// without even the implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See
// the GNU Lesser General Public License for more details.
//
// You should have received a copy of the GNU Lesser General Public License along with Viola Ex Machina.
// If not, see <https://www.gnu.org/licenses/>.
// Modified by Suhina contributors on 2026-12-25 and 2026-12-28; see ../VENDORED.md for the change list.

use crate::filter::{Filter, LowpassFilter, ResonantFilter};
use crate::instrument::{max_output_size, Instrument};
use crate::random::Random;
use crate::reverb::Reverb;
use crate::{Articulation, InstrumentType, SAMPLE_RATE};
use realfft::RealFftPlanner;
use std::cell::RefCell;
use std::f32::consts::PI;

/// Number of polyphonic divisions in a director.
const DIVISION_COUNT: usize = 4;
/// Base seed for all deterministic runtime streams.
const DIRECTOR_SEED: u32 = 0x5355_4849;
/// A director's slots can queue at most a few transitions per note; reserve this once so
/// `note_on` and `note_off` never allocate on the audio path.
const MAX_TRANSITIONS: usize = 8;

/// Deterministic seed for one polyphonic division's noise and articulation state.
fn division_seed(index: usize) -> u32 {
    DIRECTOR_SEED ^ (index as u32 + 1).wrapping_mul(0x9e37_79b9)
}

/// Deterministic seed for one instrument inside a division.
fn instrument_seed(division: usize, index: usize) -> u32 {
    division_seed(division) ^ (index as u32 + 1).wrapping_mul(0x85eb_ca6b)
}

/// A Transition describes some type of continuous change to the instruments.  It specifies the time
/// interval (in step indices) over which the change takes place.  The details of what is
/// changing are specified by the TransitionData.
struct Transition {
    start: i64,
    end: i64,
    data: TransitionData,
}

/// A TransitionData is contained in a Transition.  It specifies what aspect of the instruments is
/// changing, and what values it is changing between.
enum TransitionData {
    EnvelopeChange { start_envelope: f32, end_envelope: f32 },
    FrequencyChange { start_frequency: f32, end_frequency: f32 },
    BowPositionChange { start_shift: f32, end_shift: f32 },
}

/// This is the main class you interact with when synthesizing audio.  A Director controls a set
/// of instruments, all of the same type, that play together.
///
/// All state is allocated and all FFT plans are prepared in `new`; control calls and `generate`
/// use bounded preallocated storage and never allocate, lock, log or perform I/O.
pub struct Director {
    divisions: RefCell<Vec<Division>>,
    pub instrument_type: InstrumentType,
    pub instrument_count: usize,
    pub articulation: Articulation,
    pub random: Random,
    pub fft_planner: RefCell<RealFftPlanner<f32>>,
    left_mute_filter: LowpassFilter,
    right_mute_filter: LowpassFilter,
    apply_filter: bool,
    pub step: i64,
    steps_until_off: i32,
    pub max_instrument_delay: i64,
    pub volume: f32,
    pub tremolo_length: i64,
    pub tremolo_space: i64,
    pub bend: f32,
    pub vibrato: f32,
    pub bow_position: f32,
    pub release_rate: f32,
    pub bow_noise: f32,
    pub bow_noise_scale: f32,
    body_resonance: f32,
    pub harmonics: bool,
    pub mute: bool,
    polyphonic: bool,
    pub stereo_width: f32,
    reverb: Vec<Reverb>,
    pub noise_buffer: Vec<f32>,
}

pub struct Division {
    index: usize,
    instruments: Vec<Instrument>,
    random: Random,
    steps_until_off: i32,
    current_note: i32,
    current_note_articulation: Articulation,
    transitions: Vec<Transition>,
    instrument_delays: Vec<i64>,
    envelope: Vec<f32>,
    frequency: Vec<f32>,
    tremolo_start: Vec<i64>,
    tremolo_end: Vec<i64>,
    tremolo_volume: Vec<f32>,
    tremolo_down_bow: Vec<bool>,
    envelope_after_transitions: f32,
    frequency_after_transitions: f32,
    instrument_pan: Vec<f32>,
    bow_position_shift: Vec<f32>,
    noise_position: Vec<usize>,
    noise_filter: Vec<ResonantFilter>,
}

impl Director {
    pub fn new(instrument_type: InstrumentType, instrument_count: usize) -> Self {
        let instrument_count = instrument_count.clamp(1, 8);
        let max_output_size = max_output_size(instrument_type);
        let mut planner = RealFftPlanner::<f32>::new();
        let mut max_scratch_len = 0usize;
        for size in 2..=max_output_size {
            let fft = planner.plan_fft_inverse(size);
            max_scratch_len = max_scratch_len.max(fft.get_scratch_len());
        }
        let max_scratch_len = max_scratch_len.max(1);

        let ir = match instrument_type {
            InstrumentType::Violin => parse_flac(include_bytes!("data/violin.flac")),
            InstrumentType::Viola => parse_flac(include_bytes!("data/viola.flac")),
            InstrumentType::Cello => parse_flac(include_bytes!("data/cello.flac")),
            InstrumentType::Bass => parse_flac(include_bytes!("data/bass.flac")),
        };
        let mut reverb = Vec::with_capacity(if instrument_count > 1 { 2 } else { 1 });
        reverb.push(Reverb::new(&ir, &mut planner));
        if instrument_count > 1 {
            reverb.push(Reverb::new(&ir, &mut planner));
        }

        let mut divisions = Vec::with_capacity(DIVISION_COUNT);
        for index in 0..DIVISION_COUNT {
            let mut division = Division::new(index);
            division.allocate(instrument_type, instrument_count, max_output_size, max_scratch_len);
            divisions.push(division);
        }

        let mut result = Self {
            divisions: RefCell::new(divisions),
            instrument_type: instrument_type,
            instrument_count: instrument_count,
            articulation: Articulation::Arco,
            random: Random::seeded(DIRECTOR_SEED),
            fft_planner: RefCell::new(planner),
            left_mute_filter: LowpassFilter::new(1200.0),
            right_mute_filter: LowpassFilter::new(1200.0),
            apply_filter: true,
            step: 0,
            steps_until_off: 0,
            max_instrument_delay: 2000,
            volume: 1.0,
            tremolo_length: 4300,
            tremolo_space: 200,
            bend: 1.0,
            vibrato: 0.4,
            bow_position: 0.5,
            release_rate: 0.5,
            bow_noise: 0.5,
            bow_noise_scale: 1.0,
            body_resonance: 0.1,
            harmonics: false,
            mute: false,
            polyphonic: false,
            stereo_width: 0.3,
            reverb: reverb,
            noise_buffer: parse_flac(include_bytes!("data/bow_noise.flac")),
        };
        result.configure_profile();
        result.reset();
        result
    }

    /// Applies the instrument-type constants without allocating.
    fn configure_profile(&mut self) {
        self.bend = 1.0;
        match self.instrument_type {
            InstrumentType::Violin => {
                self.bow_noise_scale = 1.0;
                self.body_resonance = 0.18;
                self.tremolo_length = 4100;
                self.tremolo_space = 200;
                self.left_mute_filter = LowpassFilter::new(1200.0);
                self.right_mute_filter = LowpassFilter::new(1200.0);
            }
            InstrumentType::Viola => {
                self.bow_noise_scale = 0.6;
                self.body_resonance = 0.18;
                self.tremolo_length = 4600;
                self.tremolo_space = 200;
                self.left_mute_filter = LowpassFilter::new(800.0);
                self.right_mute_filter = LowpassFilter::new(800.0);
            }
            InstrumentType::Cello => {
                self.bow_noise_scale = 0.6;
                self.body_resonance = 0.22;
                self.tremolo_length = 4600;
                self.tremolo_space = 400;
                self.left_mute_filter = LowpassFilter::new(400.0);
                self.right_mute_filter = LowpassFilter::new(400.0);
            }
            InstrumentType::Bass => {
                self.bow_noise_scale = 0.9;
                self.body_resonance = 0.3;
                self.tremolo_length = 4500;
                self.tremolo_space = 1000;
                self.left_mute_filter = LowpassFilter::new(200.0);
                self.right_mute_filter = LowpassFilter::new(200.0);
            }
        }
        self.apply_filter = !matches!(self.articulation, Articulation::Pizzicato);
    }

    /// Immediately clears every sounding string, tail and polyphonic division without allocating.
    /// Global controls are preserved.
    pub fn reset(&mut self) {
        let bend = self.bend;
        self.configure_profile();
        self.bend = bend;
        self.left_mute_filter.reset();
        self.right_mute_filter.reset();
        for reverb in &mut self.reverb {
            reverb.reset();
        }
        self.step = 0;
        self.steps_until_off = 0;
        for division in self.divisions.borrow_mut().iter_mut() {
            division.reset(self);
        }
        self.random.reset(DIRECTOR_SEED);
    }

    /// Starts a note on an idle or releasing polyphonic division.
    pub fn note_on(&mut self, note_index: i32, velocity: f32) {
        if note_index < self.instrument_type.lowest_note() || note_index > self.instrument_type.highest_note() {
            // The note index is outside the range of this instrument.  Ignore it.
            return;
        }
        let mut division_index = usize::MAX;
        if self.polyphonic {
            // Select a division to play the note.  First try to find one that is completely idle.

            for (i, division) in self.divisions.borrow().iter().enumerate() {
                if division.current_note == -1 && division.transitions.len() == 0 {
                    division_index = i;
                }
            }
            if division_index == usize::MAX {
                // None is idle.  Look for one that is in the process of releasing the previous note.

                for (i, division) in self.divisions.borrow().iter().enumerate() {
                    if division.current_note == -1 {
                        division_index = i;
                    }
                }
            }
        } else {
            // Send all notes to division 0.

            division_index = 0;
        }
        if division_index != usize::MAX {
            self.steps_until_off = 10000;
            let _ = self.divisions.borrow_mut()[division_index].note_on(note_index, velocity, self);
        }
    }

    /// Ends a current note.
    pub fn note_off(&mut self, note_index: i32) {
        for division in self.divisions.borrow_mut().iter_mut() {
            division.note_off(note_index, self)
        }
    }

    /// Releases every sounding note with its normal release envelope.
    pub fn all_notes_off(&mut self) {
        for division in self.divisions.borrow_mut().iter_mut() {
            if division.current_note >= 0 {
                division.note_off(division.current_note, self);
            }
        }
    }

    /// Immediately silences every note and tail (a choke, not a release).
    pub fn choke(&mut self) {
        self.reset();
    }

    pub fn set_articulation(&mut self, articulation: Articulation) {
        self.articulation = articulation;
        self.apply_filter = !matches!(articulation, Articulation::Pizzicato);
    }

    pub fn set_volume(&mut self, volume: f32) {
        self.volume = volume;
        for division in self.divisions.borrow_mut().iter_mut() {
            division.update_volume(self);
        }
    }

    pub fn set_pitch_bend(&mut self, semitones: f32) {
        self.bend = f32::powf(2.0, semitones as f32 / 12.0);
        for division in self.divisions.borrow_mut().iter_mut() {
            division.update_frequency(self);
        }
    }

    pub fn set_vibrato(&mut self, vibrato: f32) {
        self.vibrato = vibrato;
        for division in self.divisions.borrow_mut().iter_mut() {
            division.update_vibrato(self);
        }
    }

    pub fn set_bow_position(&mut self, bow_position: f32) {
        self.bow_position = bow_position;
        for division in self.divisions.borrow_mut().iter_mut() {
            division.update_bow_position(self);
        }
    }

    pub fn set_bow_noise(&mut self, bow_noise: f32) {
        self.bow_noise = bow_noise;
    }

    pub fn set_release_rate(&mut self, release: f32) {
        self.release_rate = release;
    }

    pub fn set_harmonics(&mut self, harmonics: bool) {
        self.harmonics = harmonics;
        for division in self.divisions.borrow_mut().iter_mut() {
            division.update_harmonics(self);
        }
    }

    pub fn set_mute(&mut self, mute: bool) {
        if self.mute != mute {
            self.mute = mute;
            self.left_mute_filter.reset();
            self.right_mute_filter.reset();
        }
    }

    pub fn set_polyphonic(&mut self, polyphonic: bool) {
        self.polyphonic = polyphonic;
    }

    pub fn set_stereo_width(&mut self, width: f32) {
        self.stereo_width = width;
        for division in self.divisions.borrow_mut().iter_mut() {
            division.update_pan_positions(self);
        }
    }

    pub fn set_max_instrument_delay(&mut self, max_delay: i64) {
        self.max_instrument_delay = max_delay;
        for division in self.divisions.borrow_mut().iter_mut() {
            division.update_instrument_delays(self);
        }
    }

    /// This is called repeatedly to generate audio data. Each call generates the two channels
    /// (left, right) for the next sample.
    pub fn generate(&mut self) -> (f32, f32) {
        self.step += 1;

        // If nothing has been played for a while, we can return without doing anything.

        if self.steps_until_off == 0 {
            return (0.0, 0.0);
        }
        self.steps_until_off -= 1;

        // Loop over Instruments and generate audio for each one.

        let mut left = 0.0;
        let mut right = 0.0;
        for division in self.divisions.borrow_mut().iter_mut() {
            let (div_left, div_right) = division.generate(self);
            left += div_left;
            right += div_right;
        }
        let mut left_resonance = self.body_resonance * self.reverb[0].process(left);
        if self.mute {
            left_resonance = self.left_mute_filter.process(left_resonance);
        }
        left += left_resonance;
        if self.reverb.len() == 1 {
            right = left;
        } else {
            let mut right_resonance = self.body_resonance * self.reverb[1].process(right);
            if self.mute {
                right_resonance = self.right_mute_filter.process(right_resonance);
            }
            right += right_resonance;
        }
        if self.steps_until_off < 100 && (left.abs() > 0.001 || right.abs() > 0.001) {
            self.steps_until_off = 100;
        }
        let scale = 0.01 / (self.instrument_count as f32).sqrt();
        (scale * left, scale * right)
    }
}

impl Division {
    pub fn new(index: usize) -> Self {
        Self {
            index: index,
            instruments: vec![],
            random: Random::seeded(division_seed(index)),
            steps_until_off: 0,
            current_note: -1,
            current_note_articulation: Articulation::Arco,
            transitions: Vec::with_capacity(MAX_TRANSITIONS),
            instrument_delays: vec![],
            envelope: vec![],
            frequency: vec![],
            tremolo_start: vec![],
            tremolo_end: vec![],
            tremolo_volume: vec![],
            tremolo_down_bow: vec![],
            envelope_after_transitions: 0.0,
            frequency_after_transitions: 0.0,
            instrument_pan: vec![],
            bow_position_shift: vec![],
            noise_position: vec![],
            noise_filter: vec![],
        }
    }

    /// Allocates the fixed per-division storage once during construction.
    fn allocate(
        &mut self,
        instrument_type: InstrumentType,
        instrument_count: usize,
        max_output_size: usize,
        max_scratch_len: usize,
    ) {
        self.instruments = (0..instrument_count)
            .map(|i| {
                Instrument::new(instrument_type, i, instrument_seed(self.index, i), max_output_size, max_scratch_len)
            })
            .collect();
        self.instrument_delays = vec![0; instrument_count];
        self.instrument_pan = vec![0.0; instrument_count];
        self.bow_position_shift = vec![0.0; instrument_count];
        self.envelope = vec![0.0; instrument_count];
        self.frequency = vec![440.0; instrument_count];
        self.tremolo_start = vec![0; instrument_count];
        self.tremolo_end = vec![0; instrument_count];
        self.tremolo_volume = vec![1.0; instrument_count];
        self.tremolo_down_bow = vec![true; instrument_count];
        self.noise_position = vec![0; instrument_count];
        self.noise_filter = vec![ResonantFilter::new(100.0, 100.0); instrument_count];
        self.transitions.clear();
        if self.transitions.capacity() < MAX_TRANSITIONS {
            self.transitions.reserve(MAX_TRANSITIONS - self.transitions.capacity());
        }
    }

    /// Returns this division to the exact state it had after construction, without allocating.
    fn reset(&mut self, director: &Director) {
        self.random.reset(division_seed(self.index));
        for instrument in &mut self.instruments {
            instrument.reset();
        }
        self.transitions.clear();
        if self.current_note != -1 {
            self.current_note = -1;
        }
        self.current_note_articulation = Articulation::Arco;
        self.steps_until_off = 0;
        self.instrument_delays.fill(0);
        self.instrument_pan.fill(0.0);
        self.bow_position_shift.fill(0.0);
        self.envelope.fill(0.0);
        self.frequency.fill(440.0);
        self.tremolo_start.fill(0);
        self.tremolo_end.fill(0);
        self.tremolo_volume.fill(1.0);
        self.tremolo_down_bow.fill(true);
        self.envelope_after_transitions = 0.0;
        self.frequency_after_transitions = 0.0;
        self.noise_position.fill(0);
        self.noise_filter.fill(ResonantFilter::new(100.0, 100.0));
        let instrument_count = self.instruments.len().max(1);
        for i in 0..self.noise_position.len() {
            self.noise_position[i] = (director.noise_buffer.len() as f32 * (i as f32 + 0.5 * self.random.get_uniform())
                / instrument_count as f32) as usize;
        }
        self.update_pan_positions(director);
        self.update_vibrato(director);
        self.update_harmonics(director);
        self.update_volume(director);
        self.update_frequency(director);
        self.update_bow_position(director);
        self.update_instrument_delays(director);
    }

    /// Start playing a new note.
    fn note_on(&mut self, note_index: i32, velocity: f32, director: &Director) -> Result<(), String> {
        self.transitions.clear();
        self.current_note_articulation = director.articulation;
        let current_freq = self.frequency[0];
        for i in 0..self.envelope.len() {
            let freq = 440.0 * f32::powf(2.0, (note_index - 69) as f32 / 12.0);
            self.frequency[i] = freq;
            self.noise_filter[i] = ResonantFilter::new(2.0 * freq, freq);
        }
        let legato = self.current_note != -1 && !director.polyphonic;
        let mut slide = false;
        if legato {
            if let Articulation::Glissando {} = &self.current_note_articulation {
                slide = true;
            }
        }
        self.update_frequency(director);
        for instrument in &mut self.instruments {
            instrument.note_on(note_index, self.current_note_articulation);
        }
        match &self.current_note_articulation {
            Articulation::Arco | Articulation::Glissando => {
                if slide {
                    let interval = (self.current_note - note_index).abs().max(7) as i64;
                    let slide_time = 200 + (interval as f32 * 2000.0 * (1.0 - velocity)) as i64;
                    let end_frequency = self.frequency[0];
                    for i in 0..self.frequency.len() {
                        self.frequency[i] = current_freq;
                    }
                    self.update_frequency(director);
                    self.add_transition(
                        0,
                        slide_time,
                        director,
                        TransitionData::FrequencyChange { start_frequency: current_freq, end_frequency: end_frequency },
                    );
                }
                let attack_time = 1000 + (30000.0 * (1.0 - velocity)) as i64;
                let start_envelope = 0.5 * self.envelope[0];
                self.add_envelope_transition(0, start_envelope, director);
                self.add_transition(
                    0,
                    attack_time,
                    director,
                    TransitionData::EnvelopeChange { start_envelope: start_envelope, end_envelope: 1.0 },
                );
                if !legato {
                    self.add_transition(
                        0,
                        10000,
                        director,
                        TransitionData::BowPositionChange { start_shift: -director.bow_position, end_shift: 0.0 },
                    );
                }
            }
            Articulation::Marcato => {
                let attack_time = 1000 + (5000.0 * (1.0 - velocity)) as i64;
                let peak = 1.0 + 3.0 * velocity;
                self.add_envelope_transition(attack_time, peak, director);
                self.add_transition(
                    attack_time,
                    2 * attack_time,
                    director,
                    TransitionData::EnvelopeChange { start_envelope: peak, end_envelope: 1.0 },
                );
                if !legato {
                    self.add_transition(
                        0,
                        10000,
                        director,
                        TransitionData::BowPositionChange { start_shift: -director.bow_position, end_shift: 0.0 },
                    );
                }
            }
            Articulation::Spiccato => {
                let hold_time = 2750 + (self.random.get_int() % 500) as i64;
                let peak = 0.05 + 4.0 * velocity;
                self.add_envelope_transition(0, peak, director);
                self.add_transition(
                    hold_time,
                    0,
                    director,
                    TransitionData::EnvelopeChange { start_envelope: peak, end_envelope: 0.0 },
                );

                // The bow striking the string causes a momentary shift in pitch.

                let end_frequency = self.frequency[0];
                let start_frequency = 1.02 * end_frequency;
                for i in 0..self.frequency.len() {
                    self.frequency[i] = start_frequency;
                }
                self.add_transition(
                    0,
                    2000,
                    director,
                    TransitionData::FrequencyChange { start_frequency: start_frequency, end_frequency: end_frequency },
                );
            }
            Articulation::Pizzicato | Articulation::ColLegno => {
                let peak = 1.0 + 15.0 * velocity;
                self.add_envelope_transition(0, peak, director);
                let end_frequency = self.frequency[0];
                let period = SAMPLE_RATE as f32 / end_frequency;
                let hold_time = i64::max(101, (2.0 * period) as i64);
                self.add_transition(
                    hold_time,
                    0,
                    director,
                    TransitionData::EnvelopeChange { start_envelope: peak, end_envelope: 0.0 },
                );

                // Plucking the string causes a momentary shift in pitch.

                let start_frequency = 1.015 * end_frequency;
                for i in 0..self.frequency.len() {
                    self.frequency[i] = start_frequency;
                }
                self.add_transition(
                    0,
                    hold_time,
                    director,
                    TransitionData::FrequencyChange { start_frequency: start_frequency, end_frequency: end_frequency },
                );
            }
            Articulation::Tremolo => {
                self.add_envelope_transition(0, 1.0, director);
                for i in 0..self.tremolo_start.len() {
                    self.tremolo_start[i] = director.step;
                    self.tremolo_end[i] = director.step + director.tremolo_length + self.random.get_int() as i64 % 500;
                    self.tremolo_volume[i] = 1.0 + 0.5 * self.random.get_uniform();
                    self.tremolo_down_bow[i] = true;
                }
            }
        }
        self.current_note = note_index;
        self.update_transitions(director);
        Ok(())
    }

    /// End the current note.
    fn note_off(&mut self, note_index: i32, director: &Director) {
        if note_index < 0 || note_index != self.current_note {
            return;
        }
        match &self.current_note_articulation {
            Articulation::Spiccato | Articulation::Pizzicato | Articulation::ColLegno => {}
            _ => {
                // Capture the attack at this event before replacing the envelope. A short
                // note may begin and end between two periodic updates.
                self.update_transitions(director);
                let release_time = 1000 + (10000.0 * (1.0 - director.release_rate)) as i64;
                self.add_envelope_transition(release_time, 0.0, director);
            }
        }
        self.current_note = -1;
    }

    /// Add a Transition to the queue, keeping it in the preallocated capacity.
    fn add_transition(&mut self, delay: i64, duration: i64, director: &Director, data: TransitionData) {
        let transition = Transition { start: director.step + delay, end: director.step + delay + duration, data: data };
        match &transition.data {
            TransitionData::EnvelopeChange { start_envelope: _, end_envelope } => {
                self.envelope_after_transitions = *end_envelope;
            }
            TransitionData::FrequencyChange { start_frequency: _, end_frequency } => {
                self.frequency_after_transitions = *end_frequency;
            }
            TransitionData::BowPositionChange { start_shift: _, end_shift: _ } => {}
        }
        if self.transitions.len() < self.transitions.capacity() {
            self.transitions.push(transition);
        }
    }

    fn add_envelope_transition(&mut self, time: i64, end_envelope: f32, director: &Director) {
        // Remove all current envelope transitions.

        self.transitions.retain(|t| if let TransitionData::EnvelopeChange { .. } = t.data { false } else { true });
        self.add_transition(
            0,
            time,
            director,
            TransitionData::EnvelopeChange { start_envelope: self.envelope[0], end_envelope: end_envelope },
        );
    }

    /// This is called repeatedly to generate audio data. Each call generates the two channels
    /// (left, right) for the next sample.
    pub fn generate(&mut self, director: &Director) -> (f32, f32) {
        // Deal with the queues of Transitions. This only needs to be done occasionally.

        if director.step % 100 == 0 {
            self.update_transitions(director);
        }

        // If nothing has been played for a while, we can return without doing anything.

        if self.instruments[0].get_volume() > 0.0 {
            self.steps_until_off = 10000;
        }
        if self.steps_until_off == 0 {
            return (0.0, 0.0);
        }
        self.steps_until_off -= 1;

        // Loop over Instruments and generate audio for each one.

        let mut left = 0.0;
        let mut right = 0.0;
        let noise_scale = match &self.current_note_articulation {
            Articulation::ColLegno => director.bow_noise_scale,
            Articulation::Tremolo => 1.5 * director.bow_noise_scale * director.bow_noise,
            _ => director.bow_noise_scale * director.bow_noise,
        };
        for i in 0..self.instruments.len() {
            let mut noise =
                noise_scale * self.instruments[i].get_volume() * director.noise_buffer[self.noise_position[i]];
            noise += 5e-5 * self.frequency[i] * self.noise_filter[i].process(noise);
            let signal = self.instruments[i].generate(&mut director.fft_planner.borrow_mut()) + noise;
            self.noise_position[i] = (self.noise_position[i] + 1) % director.noise_buffer.len();
            left += self.instrument_pan[i].cos() * signal;
            right += self.instrument_pan[i].sin() * signal;
        }
        if self.steps_until_off < 100 && (left.abs() > 0.001 || right.abs() > 0.001) {
            self.steps_until_off = 100;
        }
        (left, right)
    }

    /// This is called occasionally by generate().  It processes any Transitions in the queue,
    /// updating the instruments as appropriate.
    fn update_transitions(&mut self, director: &Director) {
        let mut volume_changed = false;
        let mut frequency_changed = false;
        let mut bow_position_changed = false;
        for transition in &self.transitions {
            for i in 0..self.instruments.len() {
                let j = director.step - self.instrument_delays[i];
                if j >= transition.start {
                    let fraction = (j - transition.start) as f32 / (transition.end - transition.start) as f32;
                    let weight2 =
                        if j < transition.end { 0.5 - 0.5 * (fraction * std::f32::consts::PI).cos() } else { 1.0 };
                    let weight1 = 1.0 - weight2;
                    match &transition.data {
                        TransitionData::EnvelopeChange { start_envelope, end_envelope } => {
                            self.envelope[i] = weight1 * start_envelope + weight2 * end_envelope;
                            volume_changed = true;
                        }
                        TransitionData::FrequencyChange { start_frequency, end_frequency } => {
                            self.frequency[i] = weight1 * start_frequency + weight2 * end_frequency;
                            frequency_changed = true;
                        }
                        TransitionData::BowPositionChange { start_shift, end_shift } => {
                            self.bow_position_shift[i] = weight1 * start_shift + weight2 * end_shift;
                            bow_position_changed = true;
                        }
                    }
                }
            }
        }
        if let Articulation::Tremolo {} = &self.current_note_articulation {
            volume_changed = true;
            frequency_changed = true;
            bow_position_changed = true;
        }
        if volume_changed {
            self.update_volume(director);
            self.update_vibrato(director);
        }
        if frequency_changed {
            self.update_frequency(director);
        }
        if bow_position_changed {
            self.update_bow_position(director);
        }
        self.transitions.retain(|t| director.step < t.end + director.max_instrument_delay);
    }

    /// Update the volumes of all Instruments.  This is called whenever the Director's volume or
    /// envelope is changed.
    fn update_volume(&mut self, director: &Director) {
        let actual_volume = 0.05 + 0.95 * director.volume;
        for i in 0..self.instruments.len() {
            let mut vol = actual_volume * self.envelope[i];
            if let Articulation::Tremolo {} = &self.current_note_articulation {
                // When playing tremolo, the volume needs to change continuously. Before a
                // Tremolo note initializes its window, leave the unmodulated volume untouched.

                if self.tremolo_end[i] > self.tremolo_start[i] {
                    if director.step > self.tremolo_end[i] {
                        vol = 0.0;
                        self.tremolo_volume[i] = 0.5 * (self.tremolo_volume[i] + 1.0 + 0.5 * self.random.get_uniform());
                        if !self.tremolo_down_bow[i] {
                            self.tremolo_start[i] = director.step + (0.8 * director.tremolo_space as f32) as i64;
                        } else {
                            self.tremolo_start[i] = director.step + director.tremolo_space;
                        }
                        self.tremolo_end[i] = self.tremolo_start[i]
                            + director.tremolo_length
                            + (800.0 * director.volume) as i64
                            + self.random.get_int() as i64 % 500;
                        self.tremolo_down_bow[i] = !self.tremolo_down_bow[i];
                    } else if director.step < self.tremolo_start[i] {
                        vol = 0.0;
                    } else {
                        let x = (director.step - self.tremolo_start[i]) as f32
                            / (self.tremolo_end[i] - self.tremolo_start[i]) as f32;
                        vol *= self.tremolo_volume[i]
                            * 3.0
                            * (x - x * x)
                            * (if self.tremolo_down_bow[i] { 1.0 } else { 0.8 });
                    }
                }
            }
            self.instruments[i].set_volume(vol);
        }
    }

    /// Update the frequencies of all Instruments.  This is called whenever the Director's frequency or
    /// pitch bend is changed.
    fn update_frequency(&mut self, director: &Director) {
        for i in 0..self.instruments.len() {
            let mut freq = self.frequency[i] * director.bend;
            if let Articulation::Tremolo {} = &self.current_note_articulation {
                // When playing tremolo, the frequency needs to change continuously.

                if self.tremolo_end[i] > self.tremolo_start[i] {
                    let freq_delta = 0.014 * freq * director.volume;
                    let low_freq = freq - 0.5 * freq_delta;
                    if director.step < self.tremolo_start[i] {
                        let x = (self.tremolo_start[i] - director.step) as f32 / director.tremolo_space as f32;
                        freq = low_freq + x * freq_delta;
                    } else {
                        let x = (director.step - self.tremolo_start[i]) as f32
                            / (self.tremolo_end[i] - self.tremolo_start[i]) as f32;
                        freq = low_freq + x * freq_delta;
                    }
                }
            }
            self.instruments[i].set_frequency(freq);
        }
    }

    /// Update the bow position of all Instruments.  This is called whenever the Director's bow position is changed.
    fn update_bow_position(&mut self, director: &Director) {
        for i in 0..self.instruments.len() {
            let mut pos = f32::max(0.0, director.bow_position + self.bow_position_shift[i]);
            if let Articulation::Tremolo {} = &self.current_note_articulation {
                // When playing tremolo, the bow position needs to change continuously.

                if self.tremolo_end[i] > self.tremolo_start[i]
                    && director.step > self.tremolo_start[i]
                    && self.tremolo_down_bow[i]
                {
                    let x = (director.step - self.tremolo_start[i]) as f32
                        / (self.tremolo_end[i] - self.tremolo_start[i]) as f32;
                    pos *= x;
                }
            }
            self.instruments[i].set_bow_position(pos);
        }
    }
    /// Update the vibrato of all Instruments.  This is called whenever the Director's vibrato is changed.
    fn update_vibrato(&mut self, director: &Director) {
        for i in 0..self.instruments.len() {
            self.instruments[i].set_vibrato_amplitude(0.01 * director.vibrato);
        }
    }

    /// Update whether harmonics are enabled for all Instruments.
    fn update_harmonics(&mut self, director: &Director) {
        for instrument in &mut self.instruments.iter_mut() {
            instrument.set_harmonics(director.harmonics);
        }
    }

    /// Update the position each instrument is panned to.
    fn update_pan_positions(&mut self, director: &Director) {
        let instrument_count = self.instruments.len();
        if instrument_count == 1 {
            self.instrument_pan[0] = 0.25 * PI;
        } else {
            for i in 0..instrument_count {
                self.instrument_pan[i] =
                    0.5 * PI * (0.5 + director.stereo_width * (i as f32 / (instrument_count - 1) as f32 - 0.5));
            }
        }
    }

    /// Update the delay for each instrument.
    fn update_instrument_delays(&mut self, director: &Director) {
        let instrument_count = self.instruments.len();
        if instrument_count == 1 {
            self.instrument_delays[0] = 0;
        } else {
            for i in 0..instrument_count {
                let index = ((i + (instrument_count / 2)) % instrument_count) as i64;
                self.instrument_delays[i] = director.max_instrument_delay * index / (instrument_count - 1) as i64;
            }
        }
    }
}

/// Convert a FLAC encoded sample to raw audio data. Malformed or unexpected embedded data yields a
/// silent one-sample buffer instead of panicking on the audio path.
fn parse_flac(file: &[u8]) -> Vec<f32> {
    let Ok(mut reader) = claxon::FlacReader::new(file) else {
        return vec![0.0];
    };
    let info = reader.streaminfo();
    if info.sample_rate as i32 != SAMPLE_RATE || info.channels != 1 || info.bits_per_sample != 16 {
        return vec![0.0];
    }
    let mut samples = Vec::new();
    for sample in reader.samples() {
        match sample {
            Ok(value) => samples.push((value as f32) / 32768.0),
            Err(_) => break,
        }
    }
    if samples.is_empty() {
        vec![0.0]
    } else {
        samples
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vibrato_amplitude_does_not_scale_with_the_excitation_envelope() {
        let mut director = Director::new(InstrumentType::Violin, 1);
        director.set_articulation(Articulation::Pizzicato);
        let cents = 10.0f32;
        let ratio = 2.0f32.powf(cents / 1200.0) - 1.0;
        director.set_vibrato(ratio / 0.01);
        director.note_on(69, 1.0);
        let divisions = director.divisions.borrow();
        let amplitude = divisions[0].instruments[0].get_vibrato_amplitude();
        assert!(
            (amplitude - ratio).abs() < 1e-6,
            "Pizzicato envelope changed vibrato amplitude: {amplitude} vs {ratio}"
        );
    }

    #[test]
    fn reapplying_mute_does_not_reset_the_mute_filters() {
        let mut changed = Director::new(InstrumentType::Violin, 1);
        let mut steady = Director::new(InstrumentType::Violin, 1);
        for director in [&mut changed, &mut steady] {
            director.set_mute(true);
            director.note_on(69, 0.8);
            for _ in 0..512 {
                director.generate();
            }
        }
        changed.set_mute(true);
        for step in 0..128 {
            assert_eq!(changed.generate(), steady.generate(), "mute state reset at step {step}");
        }
    }

    #[test]
    fn tremolo_reset_matches_a_fresh_engine() {
        let mut warm = Director::new(InstrumentType::Violin, 1);
        warm.set_articulation(Articulation::Tremolo);
        warm.note_on(69, 0.8);
        for _ in 0..256 {
            warm.generate();
        }
        warm.reset();
        let mut fresh = Director::new(InstrumentType::Violin, 1);
        fresh.set_articulation(Articulation::Tremolo);
        warm.note_on(62, 0.7);
        fresh.note_on(62, 0.7);
        for step in 0..2048 {
            let warmed = warm.generate();
            let expected = fresh.generate();
            assert_eq!(warmed, expected, "Tremolo reset diverged at step {step}");
        }
    }

    #[test]
    fn a_short_bowed_note_between_control_ticks_still_sounds() {
        for offset in 0..100 {
            let mut director = Director::new(InstrumentType::Violin, 1);
            for _ in 0..offset {
                director.generate();
            }
            director.note_on(69, 1.0);
            let mut peak = 0.0f32;
            for _ in 0..48 {
                let (left, right) = director.generate();
                peak = peak.max(left.abs()).max(right.abs());
            }
            director.note_off(69);
            for _ in 0..2_000 {
                let (left, right) = director.generate();
                peak = peak.max(left.abs()).max(right.abs());
            }
            assert!(peak > 0.0, "a 48-frame note at offset {offset} was silent");
        }
    }

    #[test]
    fn changing_articulation_leaves_a_held_tremolo_unchanged() {
        for offset in [512, 537, 599] {
            let mut steady = Director::new(InstrumentType::Violin, 1);
            let mut switched = Director::new(InstrumentType::Violin, 1);
            for director in [&mut steady, &mut switched] {
                director.set_articulation(Articulation::Tremolo);
                director.note_on(69, 0.8);
                for _ in 0..offset {
                    director.generate();
                }
            }
            switched.set_articulation(Articulation::Pizzicato);
            for step in 0..1_024 {
                assert_eq!(
                    switched.generate(),
                    steady.generate(),
                    "a held tremolo changed after switching to Pizzicato at {offset}, step {step}"
                );
            }
        }
    }

    #[test]
    fn a_reused_pizzicato_voice_responds_to_the_new_velocity() {
        let play = |preceded: bool, velocity: f32| {
            let mut director = Director::new(InstrumentType::Violin, 1);
            director.set_articulation(Articulation::Pizzicato);
            director.set_bow_noise(0.0);
            if preceded {
                director.note_on(55, 0.8);
                for _ in 0..2_400 {
                    director.generate();
                }
                director.note_off(55);
                for _ in 0..9_600 {
                    director.generate();
                }
            }
            director.note_on(69, velocity);
            (0..4_800).map(|_| director.generate()).collect::<Vec<_>>()
        };
        assert_ne!(play(true, 0.1), play(true, 1.0), "a reused voice ignored the new pluck's velocity");
    }
}
