// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The SWAM-inspired performance layer state types and deterministic humanization RNG.
//!
//! Everything here is plain `Copy` state with no allocation: the model advances bow direction,
//! legato/portamento, attack/lift envelopes and seeded stroke variation from these values.

/// Play mode selected by the Play Mode control.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlayMode {
    /// Expressive performance layer with polyphonic double stops and legato on reused strings.
    #[default]
    Expression,
    /// Monophonic legato: same-string finger transitions when plausible, else bow crossing.
    LegatoMono,
    /// Bypass the performance layer and expose the physical model directly.
    RawPhysics,
}

impl PlayMode {
    /// Parses the parameter's choice index: 0 Expression, 1 LegatoMono, 2 RawPhysics.
    pub fn from_param(value: f64) -> Self {
        if !value.is_finite() {
            return Self::Expression;
        }
        match value.round() as i32 {
            i32::MIN..=0 => Self::Expression,
            1 => Self::LegatoMono,
            _ => Self::RawPhysics,
        }
    }
}

/// The selected bow stroke/articulation style.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Articulation {
    /// Classic behavior: overlapping notes are slurred, separated notes take new strokes.
    #[default]
    Auto,
    /// Separate a clean stroke per note.
    Detache,
    /// Accented bite and transient on the attack.
    Martele,
    /// Short bounced stroke that lifts off while the string rings.
    Spiccato,
    /// Sustained note with periodic bow-pressure/tremor pulses.
    Tremolo,
    /// Reset the bow direction to down-bow for each new stroke.
    Retake,
}

impl Articulation {
    /// Parses the parameter's choice index: Auto, Detache, Martele, Spiccato, Tremolo, Retake.
    pub fn from_param(value: f64) -> Self {
        if !value.is_finite() {
            return Self::Auto;
        }
        match value.round() as i32 {
            i32::MIN..=0 => Self::Auto,
            1 => Self::Detache,
            2 => Self::Martele,
            3 => Self::Spiccato,
            4 => Self::Tremolo,
            _ => Self::Retake,
        }
    }
}

/// Natural or artificial harmonic selection with its vibration ratio.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HarmonicMode {
    #[default]
    Off,
    NaturalOctave,
    NaturalTwelfth,
    NaturalFifteenth,
    ArtificialOctave,
    ArtificialTwelfth,
    ArtificialFifteenth,
}

impl HarmonicMode {
    /// Parses the parameter's choice index.
    pub fn from_param(value: f64) -> Self {
        if !value.is_finite() {
            return Self::Off;
        }
        match value.round() as i32 {
            i32::MIN..=0 => Self::Off,
            1 => Self::NaturalOctave,
            2 => Self::NaturalTwelfth,
            3 => Self::NaturalFifteenth,
            4 => Self::ArtificialOctave,
            5 => Self::ArtificialTwelfth,
            _ => Self::ArtificialFifteenth,
        }
    }

    /// Whether a harmonic node is active.
    #[inline]
    pub fn is_active(self) -> bool {
        self != Self::Off
    }

    /// Whether this is a natural harmonic (open string) rather than artificial (stopped).
    #[inline]
    pub fn is_natural(self) -> bool {
        matches!(self, Self::NaturalOctave | Self::NaturalTwelfth | Self::NaturalFifteenth)
    }

    /// Ratio of the harmonic pitch to the base (open or stopped) pitch.
    #[inline]
    pub fn ratio(self) -> f64 {
        match self {
            Self::Off => 1.0,
            Self::NaturalOctave | Self::ArtificialOctave => 2.0,
            Self::NaturalTwelfth | Self::ArtificialTwelfth => 3.0,
            Self::NaturalFifteenth | Self::ArtificialFifteenth => 4.0,
        }
    }
}

/// Selectable performance profile tuning smoothing, vibrato coupling, noise floor and resonance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PerformanceProfile {
    #[default]
    Manual,
    ClassicalCantabile,
    DryIntimate,
    ExpressiveLive,
}

/// Multipliers and floors a [`PerformanceProfile`] applies without rewriting stored parameters.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProfileTuning {
    /// Scales control and model smoothing time constants.
    pub smoothing_scale: f64,
    /// Scales the finger-pressure-to-vibrato coupling amount.
    pub vibrato_coupling_scale: f64,
    /// Lowest bow-hair noise amount while bowing.
    pub bow_noise_floor: f64,
    /// Scales sympathetic shared-string resonance.
    pub resonance_balance: f64,
}

impl ProfileTuning {
    pub const MANUAL: Self =
        Self { smoothing_scale: 1.0, vibrato_coupling_scale: 1.0, bow_noise_floor: 0.0, resonance_balance: 1.0 };
}

impl PerformanceProfile {
    /// Parses the parameter's choice index: Manual, Classical Cantabile, Dry/Intimate, Expressive Live.
    pub fn from_param(value: f64) -> Self {
        if !value.is_finite() {
            return Self::Manual;
        }
        match value.round() as i32 {
            i32::MIN..=0 => Self::Manual,
            1 => Self::ClassicalCantabile,
            2 => Self::DryIntimate,
            _ => Self::ExpressiveLive,
        }
    }

    /// The tuning multiples applied by this profile.
    pub fn tuning(self) -> ProfileTuning {
        match self {
            Self::Manual => ProfileTuning::MANUAL,
            Self::ClassicalCantabile => ProfileTuning {
                smoothing_scale: 1.25,
                vibrato_coupling_scale: 1.15,
                bow_noise_floor: 0.035,
                resonance_balance: 1.15,
            },
            Self::DryIntimate => ProfileTuning {
                smoothing_scale: 0.75,
                vibrato_coupling_scale: 0.90,
                bow_noise_floor: 0.020,
                resonance_balance: 0.60,
            },
            Self::ExpressiveLive => ProfileTuning {
                smoothing_scale: 1.0,
                vibrato_coupling_scale: 1.35,
                bow_noise_floor: 0.050,
                resonance_balance: 1.25,
            },
        }
    }
}

/// Continuous bow-energy source for Expression/LegatoMono modes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ExpressionSource {
    /// CC 11 Expression (the default performance expression pedal/CC).
    #[default]
    Cc11,
    /// CC 1 Mod Wheel as an expression source.
    Cc1,
    /// Channel pressure / aftertouch as an expression source.
    Aftertouch,
}

impl ExpressionSource {
    /// Parses the parameter's choice index: 0 CC11, 1 CC1, 2 Aftertouch.
    pub fn from_param(value: f64) -> Self {
        if !value.is_finite() {
            return Self::Cc11;
        }
        match value.round() as i32 {
            i32::MIN..=0 => Self::Cc11,
            1 => Self::Cc1,
            _ => Self::Aftertouch,
        }
    }
}

/// Bow stroke direction of a stroke or note voice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BowDirection {
    #[default]
    Down,
    Up,
}

impl BowDirection {
    /// The opposite bow stroke direction.
    pub fn flipped(self) -> Self {
        match self {
            Self::Down => Self::Up,
            Self::Up => Self::Down,
        }
    }

    /// Sign bias used by the humanized down/up bow asymmetry.
    pub fn sign(self) -> f64 {
        match self {
            Self::Down => 1.0,
            Self::Up => -1.0,
        }
    }
}

/// Seeded deterministic humanization stream, advanced only on note events (never per sample).
#[derive(Debug, Clone, Copy)]
pub struct Humanizer {
    state: u32,
}

impl Humanizer {
    /// Creates the deterministic stream from `seed`.
    pub fn new(seed: u32) -> Self {
        Self { state: seed | 1 }
    }

    /// Restores the stream to its initial seed.
    pub fn reset(&mut self, seed: u32) {
        self.state = seed | 1;
    }

    /// Next value in `0..1`.
    #[inline]
    pub fn next_unit(&mut self) -> f64 {
        let mut x = self.state;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.state = if x == 0 { 1 } else { x };
        f64::from(x) / 4_294_967_296.0
    }

    /// Next value in `-1..1`.
    #[inline]
    pub fn next_bipolar(&mut self) -> f64 {
        self.next_unit() * 2.0 - 1.0
    }
}

impl Default for Humanizer {
    fn default() -> Self {
        Self::new(0x51a7_c3d9)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn play_mode_and_expression_source_parse_choices() {
        assert_eq!(PlayMode::from_param(0.0), PlayMode::Expression);
        assert_eq!(PlayMode::from_param(1.0), PlayMode::LegatoMono);
        assert_eq!(PlayMode::from_param(2.0), PlayMode::RawPhysics);
        assert_eq!(PlayMode::from_param(f64::NAN), PlayMode::Expression);
        assert_eq!(ExpressionSource::from_param(0.0), ExpressionSource::Cc11);
        assert_eq!(ExpressionSource::from_param(1.0), ExpressionSource::Cc1);
        assert_eq!(ExpressionSource::from_param(2.0), ExpressionSource::Aftertouch);
        assert_eq!(ExpressionSource::from_param(f64::INFINITY), ExpressionSource::Cc11);
    }

    #[test]
    fn humanizer_is_deterministic_and_bounded() {
        let mut a = Humanizer::new(7);
        let mut b = Humanizer::new(7);
        for _ in 0..64 {
            let x = a.next_bipolar();
            assert!((-1.0..=1.0).contains(&x));
            assert_eq!(x, b.next_bipolar());
        }
        assert_eq!(BowDirection::Down.flipped(), BowDirection::Up);
        assert_eq!(BowDirection::Down.sign(), 1.0);
        assert_eq!(BowDirection::Up.sign(), -1.0);
    }

    #[test]
    fn articulation_harmonic_and_profiles_parse_choices() {
        assert_eq!(Articulation::from_param(0.0), Articulation::Auto);
        assert_eq!(Articulation::from_param(3.0), Articulation::Spiccato);
        assert_eq!(Articulation::from_param(9.0), Articulation::Retake);
        assert_eq!(Articulation::from_param(f64::NAN), Articulation::Auto);
        assert_eq!(HarmonicMode::from_param(0.0), HarmonicMode::Off);
        assert_eq!(HarmonicMode::from_param(1.0), HarmonicMode::NaturalOctave);
        assert_eq!(HarmonicMode::from_param(5.0), HarmonicMode::ArtificialTwelfth);
        assert_eq!(HarmonicMode::from_param(6.0), HarmonicMode::ArtificialFifteenth);
        assert!(HarmonicMode::NaturalTwelfth.is_active() && HarmonicMode::NaturalTwelfth.is_natural());
        assert_eq!(HarmonicMode::ArtificialFifteenth.ratio(), 4.0);
        assert_eq!(PerformanceProfile::from_param(0.0), PerformanceProfile::Manual);
        assert_eq!(PerformanceProfile::from_param(1.0), PerformanceProfile::ClassicalCantabile);
        assert_eq!(PerformanceProfile::from_param(2.0), PerformanceProfile::DryIntimate);
        assert_eq!(PerformanceProfile::from_param(3.0), PerformanceProfile::ExpressiveLive);
        let manual = PerformanceProfile::Manual.tuning();
        assert_eq!(manual.smoothing_scale, 1.0);
        assert_eq!(manual.bow_noise_floor, 0.0);
        assert!(PerformanceProfile::DryIntimate.tuning().smoothing_scale < 1.0);
        assert!(
            PerformanceProfile::ExpressiveLive.tuning().vibrato_coupling_scale
                > PerformanceProfile::ClassicalCantabile.tuning().vibrato_coupling_scale
        );
    }
}
