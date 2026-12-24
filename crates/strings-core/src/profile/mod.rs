// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Serializable instrument profiles shared by bowed-string instruments.
//!
//! The solver reads only a validated [`InstrumentProfile`] prepared off the audio thread, so
//! violin, viola, cello and double-bass profiles share the same DSP engine.

use std::fmt;

use serde::{Deserialize, Serialize};

pub mod hooks;
pub mod presets;

/// Most strings a profile may define (the device's fixed state is sized for four).
pub const MAX_STRINGS: usize = 8;
/// Most body modes a profile may define (the modal bank's fixed storage is sized for 32).
pub const MAX_BODY_MODES: usize = 32;
/// Largest profile pitch-compensation breakpoint count kept.
pub const MAX_PITCH_POINTS: usize = 128;
/// Largest open-string delay accepted by [`InstrumentProfile::validate`], frames at the highest
/// supported storage rate. Bounds the fixed delay-line storage the solver preallocates.
pub const MAX_OPEN_STRING_DELAY_FRAMES: usize = 16_384;
/// Highest host sample rate the engine supports; validation budgets include it.
const MAX_HOST_SAMPLE_RATE_HZ: f64 = 384_000.0;

/// A validation error for an [`InstrumentProfile`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileError(pub String);

impl fmt::Display for ProfileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ProfileError {}

fn default_string_spacing_m() -> f64 {
    0.011
}

/// Equal-tempered tuning and playable key range.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TuningSpec {
    /// A4 reference frequency, Hz.
    pub a4_hz: f64,
    /// Lowest playable MIDI key (open lowest string).
    pub min_key: u8,
    /// Highest playable MIDI key (top of the fingerboard).
    pub max_key: u8,
    /// Semitone intervals between adjacent open strings (fifths = 7, bass fourths = 5).
    #[serde(default)]
    pub intervals_semitones: Vec<f64>,
}

/// One string of the instrument in physical units.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StringSpec {
    pub name: String,
    /// MIDI key of the open string.
    pub open_note: u8,
    /// Linear mass density, kg/m.
    pub linear_mass_density_kg_per_m: f64,
    /// Tension, N. Characteristic impedance is `sqrt(mu * T)`.
    pub tension_n: f64,
    /// Characteristic wave impedance, N·s/m; checked against `sqrt(mu * T)`.
    pub impedance_ns_per_m: f64,
    /// Base decay T60 at 50% String Damping, seconds.
    pub base_t60_s: f64,
    /// One-pole loss-filter coefficient at 48 kHz before the damping control and scale.
    pub loss_pole_ref: f64,
    /// Ratio of open torsional frequency to open transverse frequency.
    pub torsion_frequency_ratio: f64,
    /// Torsional characteristic impedance relative to transverse impedance.
    pub torsion_impedance_ratio: f64,
    /// One-pole torsional loss-filter coefficient at 48 kHz.
    pub torsion_loss_pole_ref: f64,
    /// Coupling weight of this string's sympathetic response (1 = full).
    pub sympathetic_coupling: f64,
}

/// One body resonance mode.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BodyModeSpec {
    /// Natural frequency, Hz.
    pub frequency_hz: f64,
    /// Quality factor (damping/decay rate is `w0 / q`).
    pub q: f64,
    /// Modal mobility residue (bridge-admittance coupling squared).
    pub mobility_residue: f64,
}

/// One measured or fitted bridge-admittance point.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AdmittancePoint {
    pub frequency_hz: f64,
    pub real_mobility: f64,
    pub imag_mobility: f64,
}

/// The body resonator bank and its output calibration.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BodyModelSpec {
    pub modes: Vec<BodyModeSpec>,
    pub vertical_coupling: f64,
    pub direct_bridge_mix: f64,
    pub output_trim: f64,
    pub knock_gain: f64,
    /// Reference bridge admittance points (modal sum / measurement), for profile validation.
    pub admittance: Vec<AdmittancePoint>,
}

/// Bowing, left-hand, resonance and finish character constants.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CharacterProfile {
    /// Force gain per unit hair tilt (-1..1).
    pub hair_tilt_force_gain: f64,
    /// Rosin gain per unit hair tilt.
    pub hair_tilt_rosin_gain: f64,
    /// Extra bow noise per absolute unit of hair tilt.
    pub hair_tilt_noise: f64,
    /// Force gain per unit bow engagement (-1..1).
    pub engagement_force_gain: f64,
    /// Rosin gain per unit bow engagement.
    pub engagement_rosin_gain: f64,
    /// Extra bow noise per negative unit of bow engagement.
    pub engagement_noise: f64,
    /// Relative vibrato width lift at full finger-pressure coupling.
    pub pressure_vibrato_depth_gain: f64,
    /// Relative vibrato rate lift at full finger-pressure coupling.
    pub pressure_vibrato_rate_gain: f64,
    /// Pressure-to-vibrato width attack and release time constants, seconds.
    pub pressure_vibrato_depth_attack_s: f64,
    pub pressure_vibrato_depth_release_s: f64,
    /// Pressure-to-vibrato rate attack and release time constants, seconds.
    pub pressure_vibrato_rate_attack_s: f64,
    pub pressure_vibrato_rate_release_s: f64,
    /// Pad impedance scale at a harmonic node.
    pub harmonic_node_pressure_scale: f64,
    /// Bow-force scale at a harmonic node.
    pub harmonic_force_scale: f64,
    /// High-pass corner and gain of the Body / Air blend.
    pub air_corner_hz: f64,
    pub air_gain: f64,
    /// Modal body attenuation at 100% Body / Air.
    pub air_modal_cut: f64,
    /// Spiccato bounce duration, release decay and lift time, seconds.
    pub spiccato_seconds: f64,
    pub spiccato_release_s: f64,
    pub spiccato_lift_s: f64,
    /// Tremolo pulse rate and force/speed smoothing time constant.
    pub tremolo_hz: f64,
    pub tremolo_smooth_s: f64,
    /// Finish far-mic low-pass and tone-tilt split corners, Hz.
    pub finish_mic_far_corner_hz: f64,
    pub finish_tone_corner_hz: f64,
    /// Finish tone tilt in octaves at the parameter ends.
    pub finish_tilt_octaves: f64,
    /// Finish room feedback.
    pub finish_room_feedback: f64,
    /// Finish early/late reflection times for left and right, seconds.
    pub finish_early_l_s: f64,
    pub finish_early_r_s: f64,
    pub finish_late_l_s: f64,
    pub finish_late_r_s: f64,
    /// Longest room delay buffer reservation, seconds.
    pub finish_max_room_s: f64,
}

impl Default for CharacterProfile {
    fn default() -> Self {
        Self {
            hair_tilt_force_gain: 0.18,
            hair_tilt_rosin_gain: 0.16,
            hair_tilt_noise: 0.055,
            engagement_force_gain: 0.30,
            engagement_rosin_gain: 0.12,
            engagement_noise: 0.09,
            pressure_vibrato_depth_gain: 0.45,
            pressure_vibrato_rate_gain: 0.12,
            pressure_vibrato_depth_attack_s: 0.045,
            pressure_vibrato_depth_release_s: 0.120,
            pressure_vibrato_rate_attack_s: 0.160,
            pressure_vibrato_rate_release_s: 0.260,
            harmonic_node_pressure_scale: 0.60,
            harmonic_force_scale: 0.55,
            air_corner_hz: 1_800.0,
            air_gain: 0.085,
            air_modal_cut: 0.22,
            spiccato_seconds: 0.110,
            spiccato_release_s: 0.055,
            spiccato_lift_s: 0.040,
            tremolo_hz: 9.5,
            tremolo_smooth_s: 0.004,
            finish_mic_far_corner_hz: 2_200.0,
            finish_tone_corner_hz: 1_100.0,
            finish_tilt_octaves: 0.35,
            finish_room_feedback: 0.42,
            finish_early_l_s: 0.0113,
            finish_early_r_s: 0.0127,
            finish_late_l_s: 0.0217,
            finish_late_r_s: 0.0241,
            finish_max_room_s: 0.09,
        }
    }
}

/// Bow contact geometry and smoothing constants.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BowSpec {
    /// Default bridge distance, metres.
    pub bridge_distance_m: f64,
    /// Normal-force contact ramp time constant, seconds.
    pub contact_tau_s: f64,
    /// Bow speed attack time constant, seconds.
    pub speed_attack_tau_s: f64,
    /// Bow speed release time constant, seconds.
    pub speed_release_tau_s: f64,
    /// Finger position smoothing time constant, seconds.
    pub position_tau_s: f64,
    /// Pizzicato pluck pulse duration, seconds.
    pub pluck_seconds: f64,
    /// Pluck force scale (peak force on a 0.2 N·s/m string at velocity 1).
    pub pluck_force_scale: f64,
    /// Optional bow-hair spring mass, kg (0 = legacy massless contact).
    #[serde(default)]
    pub hair_mass_kg: f64,
    /// Optional bow-hair contact stiffness, N/m.
    #[serde(default)]
    pub hair_stiffness: f64,
    /// Optional bow-hair contact damping, N/(m/s).
    #[serde(default)]
    pub hair_damping: f64,
    /// Optional bow ribbon width, metres (0 = legacy point contact).
    #[serde(default)]
    pub ribbon_width_m: f64,
}

/// Two-pad fingertip contact parameters.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FingerboardSpec {
    /// Distance between the two contacts, metres.
    pub pad_width_m: f64,
    /// Lateral string spacing at the bridge, metres.
    #[serde(default = "default_string_spacing_m")]
    pub string_spacing_m: f64,
    /// Dimensionless shunt impedance `R/Z` at full finger pressure.
    pub pad_impedance_max: f64,
    /// Exposure of pad impedance to finger pressure.
    pub pressure_exponent: f64,
    /// Pad pressure smoothing time constant, seconds.
    pub pad_smooth_tau_s: f64,
}

/// Thermal rosin friction law constants.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RosinSpec {
    pub jump_gain: f64,
    pub v_offset: f64,
    pub power: f64,
    pub yield_low_t: f64,
    pub yield_span: f64,
    pub yield_transition_k: f64,
    pub yield_width_k: f64,
    pub heat_gain: f64,
    pub cool_rate: f64,
    pub cool_speed: f64,
    pub temperature_max_k: f64,
    pub noise_scale: f64,
}

/// One breakpoint of bowed pitch compensation.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PitchPoint {
    /// Continuous MIDI note number.
    pub note: f64,
    /// Fitted pitch sharpening of the bowed contact, cents.
    pub sharp_cents: f64,
}

/// Alias matching the quality-tier terminology used by hosts.
pub type QualityTier = QualityLevel;

/// CPU-quality level: Low, Balanced or High.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QualityLevel {
    Low,
    Balanced,
    High,
}

impl QualityLevel {
    /// Parses the parameter's choice index (0 Low, 1 Balanced, 2 High).
    pub fn from_param(value: f64) -> Self {
        if !value.is_finite() {
            return Self::Balanced;
        }
        match value.round() as i32 {
            i32::MIN..=0 => Self::Low,
            1 => Self::Balanced,
            _ => Self::High,
        }
    }

    /// Choice index for the Quality parameter.
    pub fn index(self) -> usize {
        match self {
            Self::Low => 0,
            Self::Balanced => 1,
            Self::High => 2,
        }
    }
}

/// One quality level's modal count, solver rate and sympathetic coupling scale.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QualityModeProfile {
    /// Body modal count at this quality.
    pub modes: usize,
    /// Internal solver rate in Hz (the oversampling rate relative to the host clock).
    pub solver_rate_hz: f64,
    /// Scale of unplayed-string sympathetic coupling at this quality.
    pub sympathetic_scale: f64,
}

/// Low / Balanced / High CPU-quality profiles.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QualityProfile {
    pub low: QualityModeProfile,
    pub balanced: QualityModeProfile,
    pub high: QualityModeProfile,
}

impl QualityProfile {
    /// The profile for one quality level.
    pub fn level(&self, level: QualityLevel) -> QualityModeProfile {
        match level {
            QualityLevel::Low => self.low,
            QualityLevel::Balanced => self.balanced,
            QualityLevel::High => self.high,
        }
    }

    /// Highest configured solver rate, used to size the preallocated delay lines once.
    pub fn max_solver_rate_hz(&self) -> f64 {
        self.low.solver_rate_hz.max(self.balanced.solver_rate_hz).max(self.high.solver_rate_hz)
    }
}

/// Register balance and damping quirks for an instrument family.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RegisterProfile {
    /// Low-register pivot frequency, Hz (0 = disabled).
    pub low_hz: f64,
    /// High-register pivot frequency, Hz (0 = disabled).
    pub high_hz: f64,
    /// Gain below `low_hz` (1 = neutral).
    pub low_gain: f64,
    /// Gain above `high_hz` (1 = neutral).
    pub high_gain: f64,
    /// Damping scale below `low_hz` (1 = neutral).
    pub low_damping_scale: f64,
    /// Damping scale above `high_hz` (1 = neutral).
    pub high_damping_scale: f64,
}

impl Default for RegisterProfile {
    fn default() -> Self {
        Self {
            low_hz: 0.0,
            high_hz: 0.0,
            low_gain: 1.0,
            high_gain: 1.0,
            low_damping_scale: 1.0,
            high_damping_scale: 1.0,
        }
    }
}

/// Optional wolf-note resonance and clamp for an instrument.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WolfNoteSpec {
    pub frequency_hz: f64,
    pub q: f64,
    pub output_gain: f64,
    pub max_feedback: f64,
    pub clamp_to_body_mode: bool,
}

/// Bow-stroke defaults and scaling for one instrument family.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct StrokeProfile {
    pub slur_force_scale: f64,
    pub detache_force_scale: f64,
    pub martele_force_scale: f64,
    pub spiccato_force_scale: f64,
    pub spiccato_seconds: f64,
    pub tremolo_force_scale: f64,
    pub tremolo_hz: f64,
    pub retake_lift_seconds: f64,
}

impl Default for StrokeProfile {
    fn default() -> Self {
        Self {
            slur_force_scale: 1.0,
            detache_force_scale: 1.0,
            martele_force_scale: 1.0,
            spiccato_force_scale: 1.0,
            spiccato_seconds: 0.110,
            tremolo_force_scale: 1.0,
            tremolo_hz: 9.5,
            retake_lift_seconds: 0.040,
        }
    }
}

/// Serializable performance and register profile for an instrument family.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PerformanceProfile {
    pub bow_force_scale: f64,
    pub bow_speed_scale: f64,
    pub stroke_force_scale: f64,
    pub stroke_noise_scale: f64,
    pub vibrato_depth_scale: f64,
    pub vibrato_rate_scale: f64,
    pub legato_time_scale: f64,
    pub sympathetic_scale: f64,
    pub register: RegisterProfile,
    pub wolf: Option<WolfNoteSpec>,
    pub strokes: StrokeProfile,
}

impl Default for PerformanceProfile {
    fn default() -> Self {
        Self {
            bow_force_scale: 1.0,
            bow_speed_scale: 1.0,
            stroke_force_scale: 1.0,
            stroke_noise_scale: 1.0,
            vibrato_depth_scale: 1.0,
            vibrato_rate_scale: 1.0,
            legato_time_scale: 1.0,
            sympathetic_scale: 1.0,
            register: RegisterProfile::default(),
            wolf: None,
            strokes: StrokeProfile::default(),
        }
    }
}

/// Complete serializable instrument profile.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InstrumentProfile {
    pub format_version: u32,
    pub id: String,
    pub name: String,
    pub tuning: TuningSpec,
    pub scale_length_m: f64,
    pub strings: Vec<StringSpec>,
    pub body: BodyModelSpec,
    pub bow: BowSpec,
    #[serde(alias = "finger")]
    pub fingerboard: FingerboardSpec,
    pub rosin: RosinSpec,
    /// Bowing, left-hand, resonance and finish character data.
    #[serde(default)]
    pub character: CharacterProfile,
    /// Instrument-family performance, register, wolf and stroke scaling.
    #[serde(default)]
    pub performance: PerformanceProfile,
    pub pitch_compensation: Vec<PitchPoint>,
    pub quality: QualityProfile,
}

impl InstrumentProfile {
    /// Parses and validates a JSON profile preset.
    pub fn from_json(text: &str) -> Result<Self, ProfileError> {
        let profile: Self =
            serde_json::from_str(text).map_err(|error| ProfileError(format!("invalid profile JSON: {error}")))?;
        profile.validate()?;
        Ok(profile)
    }

    /// Serializes this profile to JSON preset text.
    pub fn to_json(&self) -> Result<String, ProfileError> {
        serde_json::to_string_pretty(self).map_err(|error| ProfileError(format!("cannot write profile JSON: {error}")))
    }

    /// Checks every physical constant and count before the solver prepares its fixed storage.
    pub fn validate(&self) -> Result<(), ProfileError> {
        let fail = |message: String| Err(ProfileError(message));
        if self.format_version != 1 {
            return fail(format!("unsupported profile format_version {}", self.format_version));
        }
        if self.id.is_empty() || self.name.is_empty() {
            return fail("profile id and name must not be empty".into());
        }
        if self.tuning.a4_hz <= 0.0 || !self.tuning.a4_hz.is_finite() {
            return fail("tuning.a4_hz must be positive and finite".into());
        }
        if self.tuning.min_key > self.tuning.max_key {
            return fail("tuning.min_key is above max_key".into());
        }
        if !self.tuning.intervals_semitones.is_empty() {
            if self.tuning.intervals_semitones.len() + 1 != self.strings.len() {
                return fail("tuning.intervals_semitones must have one fewer entry than strings".into());
            }
            for (index, interval) in self.tuning.intervals_semitones.iter().enumerate() {
                if !interval.is_finite() || *interval <= 0.0 || *interval > 36.0 {
                    return fail(format!("tuning.intervals_semitones[{index}] must be finite in 0..=36"));
                }
                let delta = f64::from(self.strings[index + 1].open_note) - f64::from(self.strings[index].open_note);
                if (delta - *interval).abs() > 1e-9 {
                    return fail(format!(
                        "tuning.intervals_semitones[{index}] does not match string open-note delta {delta}"
                    ));
                }
            }
        }
        if !self.scale_length_m.is_finite() || self.scale_length_m <= 0.01 || self.scale_length_m > 2.0 {
            return fail("scale_length_m must be in 0.01..=2 m".into());
        }
        if self.strings.is_empty() || self.strings.len() > MAX_STRINGS {
            return fail(format!("strings must contain 1..={MAX_STRINGS} entries"));
        }
        let mut last_note = None;
        for (index, string) in self.strings.iter().enumerate() {
            if string.name.is_empty() {
                return fail(format!("string {index} has an empty name"));
            }
            if let Some(previous) = last_note
                && string.open_note <= previous
            {
                return fail("strings must be ordered from lowest to highest open_note".into());
            }
            last_note = Some(string.open_note);
            if string.open_note > self.tuning.max_key {
                return fail(format!("string {index} open note is outside the range"));
            }
            for (label, value) in [
                ("linear_mass_density_kg_per_m", string.linear_mass_density_kg_per_m),
                ("tension_n", string.tension_n),
                ("impedance_ns_per_m", string.impedance_ns_per_m),
                ("base_t60_s", string.base_t60_s),
                ("torsion_frequency_ratio", string.torsion_frequency_ratio),
                ("torsion_impedance_ratio", string.torsion_impedance_ratio),
                ("sympathetic_coupling", string.sympathetic_coupling),
            ] {
                if !value.is_finite() || value <= 0.0 {
                    return fail(format!("string {index} {label} must be positive and finite"));
                }
            }
            if !(0.001..0.999).contains(&string.loss_pole_ref)
                || !(0.001..0.999).contains(&string.torsion_loss_pole_ref)
            {
                return fail(format!("string {index} loss poles must be in 0.001..0.999"));
            }
            if string.torsion_frequency_ratio < 1.0 || string.torsion_impedance_ratio < 1.0 {
                return fail(format!("string {index} torsion ratios must be at least 1"));
            }
            let derived = (string.linear_mass_density_kg_per_m * string.tension_n).sqrt();
            if (derived - string.impedance_ns_per_m).abs() > string.impedance_ns_per_m.max(1.0) * 1e-3 {
                return fail(format!(
                    "string {index} impedance {} does not match sqrt(mu*T) = {derived}",
                    string.impedance_ns_per_m
                ));
            }
        }
        if self.strings[0].open_note != self.tuning.min_key {
            return fail("tuning.min_key must equal the lowest string's open_note".into());
        }
        if self.body.modes.is_empty() || self.body.modes.len() > MAX_BODY_MODES {
            return fail(format!("body.modes must contain 1..={MAX_BODY_MODES} entries"));
        }
        let mut last_frequency = 0.0;
        for (index, mode) in self.body.modes.iter().enumerate() {
            if !mode.frequency_hz.is_finite()
                || mode.frequency_hz <= last_frequency
                || mode.frequency_hz <= 0.0
                || mode.frequency_hz >= 20_000.0
            {
                return fail(format!("body mode {index} frequency must be positive, finite and ascending"));
            }
            last_frequency = mode.frequency_hz;
            if !mode.q.is_finite() || mode.q <= 0.5 {
                return fail(format!("body mode {index} q must be above 0.5"));
            }
            if !mode.mobility_residue.is_finite() || mode.mobility_residue <= 0.0 {
                return fail(format!("body mode {index} mobility_residue must be positive"));
            }
        }
        for (index, point) in self.body.admittance.iter().enumerate() {
            if !point.frequency_hz.is_finite()
                || point.frequency_hz <= 0.0
                || !point.real_mobility.is_finite()
                || !point.imag_mobility.is_finite()
            {
                return fail(format!("body.admittance point {index} is not finite and positive"));
            }
        }
        for (label, value, low, high) in [
            ("vertical_coupling", self.body.vertical_coupling, 0.0, 4.0),
            ("direct_bridge_mix", self.body.direct_bridge_mix, 0.0, 1.0),
            ("output_trim", self.body.output_trim, 0.0, 20.0),
            ("knock_gain", self.body.knock_gain, 0.0, 4.0),
            ("bridge_distance_m", self.bow.bridge_distance_m, 0.001, 0.2),
            ("contact_tau_s", self.bow.contact_tau_s, 0.0001, 0.1),
            ("speed_attack_tau_s", self.bow.speed_attack_tau_s, 0.0001, 0.2),
            ("speed_release_tau_s", self.bow.speed_release_tau_s, 0.0001, 0.2),
            ("position_tau_s", self.bow.position_tau_s, 0.00001, 0.1),
            ("pluck_seconds", self.bow.pluck_seconds, 0.0001, 0.05),
            ("pluck_force_scale", self.bow.pluck_force_scale, 0.01, 100.0),
            ("pad_width_m", self.fingerboard.pad_width_m, 0.001, 0.05),
            ("string_spacing_m", self.fingerboard.string_spacing_m, 0.001, 0.1),
            ("bow.hair_mass_kg", self.bow.hair_mass_kg, 0.0, 1.0),
            ("bow.hair_stiffness", self.bow.hair_stiffness, 0.0, 100_000.0),
            ("bow.hair_damping", self.bow.hair_damping, 0.0, 1000.0),
            ("bow.ribbon_width_m", self.bow.ribbon_width_m, 0.0, 0.05),
            ("pad_impedance_max", self.fingerboard.pad_impedance_max, 1.0, 100_000.0),
            ("pressure_exponent", self.fingerboard.pressure_exponent, 0.5, 12.0),
            ("pad_smooth_tau_s", self.fingerboard.pad_smooth_tau_s, 0.0001, 0.1),
        ] {
            if !value.is_finite() || value < low || value > high {
                return fail(format!("{label} must be finite in {low}..={high}"));
            }
        }
        for (label, value) in [
            ("rosin.jump_gain", self.rosin.jump_gain),
            ("rosin.v_offset", self.rosin.v_offset),
            ("rosin.yield_span", self.rosin.yield_span),
            ("rosin.yield_width_k", self.rosin.yield_width_k),
            ("rosin.cool_rate", self.rosin.cool_rate),
            ("rosin.cool_speed", self.rosin.cool_speed),
            ("rosin.temperature_max_k", self.rosin.temperature_max_k),
        ] {
            if !value.is_finite() || value <= 0.0 {
                return fail(format!("{label} must be positive and finite"));
            }
        }
        for (label, value) in [
            ("rosin.yield_low_t", self.rosin.yield_low_t),
            ("rosin.yield_transition_k", self.rosin.yield_transition_k),
            ("rosin.heat_gain", self.rosin.heat_gain),
        ] {
            if !value.is_finite() || value < 0.0 {
                return fail(format!("{label} must be non-negative and finite"));
            }
        }
        if !self.rosin.power.is_finite() || self.rosin.power == 0.0 {
            return fail("rosin.power must be non-zero and finite".into());
        }
        if !self.rosin.noise_scale.is_finite() || self.rosin.noise_scale < 0.0 {
            return fail("rosin.noise_scale must be non-negative and finite".into());
        }
        let character = self.character;
        for (label, value, low, high) in [
            ("character.hair_tilt_force_gain", character.hair_tilt_force_gain, 0.0, 4.0),
            ("character.hair_tilt_rosin_gain", character.hair_tilt_rosin_gain, 0.0, 4.0),
            ("character.hair_tilt_noise", character.hair_tilt_noise, 0.0, 1.0),
            ("character.engagement_force_gain", character.engagement_force_gain, 0.0, 4.0),
            ("character.engagement_rosin_gain", character.engagement_rosin_gain, 0.0, 4.0),
            ("character.engagement_noise", character.engagement_noise, 0.0, 1.0),
            ("character.pressure_vibrato_depth_gain", character.pressure_vibrato_depth_gain, 0.0, 4.0),
            ("character.pressure_vibrato_rate_gain", character.pressure_vibrato_rate_gain, 0.0, 4.0),
            ("character.pressure_vibrato_depth_attack_s", character.pressure_vibrato_depth_attack_s, 0.001, 2.0),
            ("character.pressure_vibrato_depth_release_s", character.pressure_vibrato_depth_release_s, 0.001, 2.0),
            ("character.pressure_vibrato_rate_attack_s", character.pressure_vibrato_rate_attack_s, 0.001, 2.0),
            ("character.pressure_vibrato_rate_release_s", character.pressure_vibrato_rate_release_s, 0.001, 2.0),
            ("character.harmonic_node_pressure_scale", character.harmonic_node_pressure_scale, 0.1, 2.0),
            ("character.harmonic_force_scale", character.harmonic_force_scale, 0.1, 2.0),
            ("character.air_corner_hz", character.air_corner_hz, 200.0, 10_000.0),
            ("character.air_gain", character.air_gain, 0.0, 1.0),
            ("character.air_modal_cut", character.air_modal_cut, 0.0, 0.8),
            ("character.spiccato_seconds", character.spiccato_seconds, 0.01, 1.0),
            ("character.spiccato_release_s", character.spiccato_release_s, 0.005, 1.0),
            ("character.spiccato_lift_s", character.spiccato_lift_s, 0.005, 1.0),
            ("character.tremolo_hz", character.tremolo_hz, 1.0, 30.0),
            ("character.tremolo_smooth_s", character.tremolo_smooth_s, 0.0005, 0.05),
            ("character.finish_mic_far_corner_hz", character.finish_mic_far_corner_hz, 200.0, 10_000.0),
            ("character.finish_tone_corner_hz", character.finish_tone_corner_hz, 200.0, 10_000.0),
            ("character.finish_tilt_octaves", character.finish_tilt_octaves, 0.0, 2.0),
            ("character.finish_room_feedback", character.finish_room_feedback, 0.0, 0.9),
            ("character.finish_early_l_s", character.finish_early_l_s, 0.001, 0.08),
            ("character.finish_early_r_s", character.finish_early_r_s, 0.001, 0.08),
            ("character.finish_late_l_s", character.finish_late_l_s, 0.001, 0.08),
            ("character.finish_late_r_s", character.finish_late_r_s, 0.001, 0.08),
            ("character.finish_max_room_s", character.finish_max_room_s, 0.02, 0.2),
        ] {
            if !value.is_finite() || value < low || value > high {
                return fail(format!("{label} must be finite in {low}..={high}"));
            }
        }
        let perf = &self.performance;
        for (label, value, low, high) in [
            ("performance.bow_force_scale", perf.bow_force_scale, 0.1, 4.0),
            ("performance.bow_speed_scale", perf.bow_speed_scale, 0.1, 4.0),
            ("performance.stroke_force_scale", perf.stroke_force_scale, 0.1, 4.0),
            ("performance.stroke_noise_scale", perf.stroke_noise_scale, 0.0, 4.0),
            ("performance.vibrato_depth_scale", perf.vibrato_depth_scale, 0.1, 4.0),
            ("performance.vibrato_rate_scale", perf.vibrato_rate_scale, 0.1, 4.0),
            ("performance.legato_time_scale", perf.legato_time_scale, 0.1, 4.0),
            ("performance.sympathetic_scale", perf.sympathetic_scale, 0.0, 4.0),
            ("performance.register.low_hz", perf.register.low_hz, 0.0, 2_000.0),
            ("performance.register.high_hz", perf.register.high_hz, 0.0, 10_000.0),
            ("performance.register.low_gain", perf.register.low_gain, 0.0, 4.0),
            ("performance.register.high_gain", perf.register.high_gain, 0.0, 4.0),
            ("performance.register.low_damping_scale", perf.register.low_damping_scale, 0.1, 4.0),
            ("performance.register.high_damping_scale", perf.register.high_damping_scale, 0.1, 4.0),
            ("performance.strokes.slur_force_scale", perf.strokes.slur_force_scale, 0.1, 4.0),
            ("performance.strokes.detache_force_scale", perf.strokes.detache_force_scale, 0.1, 4.0),
            ("performance.strokes.martele_force_scale", perf.strokes.martele_force_scale, 0.1, 4.0),
            ("performance.strokes.spiccato_force_scale", perf.strokes.spiccato_force_scale, 0.1, 4.0),
            ("performance.strokes.spiccato_seconds", perf.strokes.spiccato_seconds, 0.01, 1.0),
            ("performance.strokes.tremolo_force_scale", perf.strokes.tremolo_force_scale, 0.1, 4.0),
            ("performance.strokes.tremolo_hz", perf.strokes.tremolo_hz, 1.0, 30.0),
            ("performance.strokes.retake_lift_seconds", perf.strokes.retake_lift_seconds, 0.005, 1.0),
        ] {
            if !value.is_finite() || value < low || value > high {
                return fail(format!("{label} must be finite in {low}..={high}"));
            }
        }
        if let Some(wolf) = perf.wolf {
            for (label, value, low, high) in [
                ("performance.wolf.frequency_hz", wolf.frequency_hz, 20.0, 1_200.0),
                ("performance.wolf.q", wolf.q, 0.5, 200.0),
                ("performance.wolf.output_gain", wolf.output_gain, 0.0, 4.0),
                ("performance.wolf.max_feedback", wolf.max_feedback, 0.0, 0.9),
            ] {
                if !value.is_finite() || value < low || value > high {
                    return fail(format!("{label} must be finite in {low}..={high}"));
                }
            }
        }
        if self.pitch_compensation.len() > MAX_PITCH_POINTS {
            return fail(format!("pitch_compensation may have at most {MAX_PITCH_POINTS} points"));
        }
        let mut last_note = f64::NEG_INFINITY;
        for (index, point) in self.pitch_compensation.iter().enumerate() {
            if !point.note.is_finite() || point.note <= last_note || !point.sharp_cents.is_finite() {
                return fail(format!("pitch_compensation point {index} must have ascending finite notes"));
            }
            last_note = point.note;
        }
        let levels = [("low", self.quality.low), ("balanced", self.quality.balanced), ("high", self.quality.high)];
        let mut previous_modes = 0;
        let mut previous_rate = 0.0;
        for (name, mode) in levels {
            if mode.modes == 0 || mode.modes > self.body.modes.len() || mode.modes < previous_modes {
                return fail(format!(
                    "quality.{name}.modes must satisfy 1 <= low.modes <= balanced.modes <= high.modes <= body.modes.len()"
                ));
            }
            if !mode.solver_rate_hz.is_finite() || !(8_000.0..=768_000.0).contains(&mode.solver_rate_hz) {
                return fail(format!("quality.{name}.solver_rate_hz must be finite in 8000..=768000 Hz"));
            }
            if !mode.sympathetic_scale.is_finite() || !(0.0..=1.0).contains(&mode.sympathetic_scale) {
                return fail(format!("quality.{name}.sympathetic_scale must be in 0..=1"));
            }
            if mode.solver_rate_hz < previous_rate {
                return fail("quality solver rates must be non-decreasing from Low to High".into());
            }
            previous_modes = mode.modes;
            previous_rate = mode.solver_rate_hz;
        }
        let storage_rate = self.quality.max_solver_rate_hz().max(MAX_HOST_SAMPLE_RATE_HZ);
        for (index, string) in self.strings.iter().enumerate() {
            let open_frequency = frequency_for_key(self.tuning.a4_hz, f64::from(string.open_note));
            if !open_frequency.is_finite() || open_frequency <= 0.0 {
                return fail(format!("string {index} open frequency must be positive and finite"));
            }
            let delay_frames = storage_rate / (2.0 * open_frequency);
            if !delay_frames.is_finite() || delay_frames > MAX_OPEN_STRING_DELAY_FRAMES as f64 {
                return fail(format!(
                    "string {index} open-string delay {delay_frames:.1} frames exceeds the {MAX_OPEN_STRING_DELAY_FRAMES}-frame storage budget"
                ));
            }
        }
        Ok(())
    }
}

/// Characteristic frequency of a MIDI key at the profile's A4 reference.
pub fn frequency_for_key(a4_hz: f64, key: f64) -> f64 {
    a4_hz * 2f64.powf((key - 69.0) / 12.0)
}

/// Bowed pitch sharpening in cents at `frequency`, interpolated over profile breakpoints.
pub fn bowed_pitch_sharp_cents(profile: &InstrumentProfile, frequency: f64) -> f64 {
    let points = &profile.pitch_compensation;
    if points.is_empty() || !frequency.is_finite() || frequency <= 0.0 {
        return 0.0;
    }
    let key = 69.0 + 12.0 * (frequency / profile.tuning.a4_hz).log2();
    if key <= points[0].note {
        return points[0].sharp_cents;
    }
    for window in points.windows(2) {
        let (a, b) = (window[0], window[1]);
        if key <= b.note {
            let t = if b.note > a.note { (key - a.note) / (b.note - a.note) } else { 0.0 };
            return a.sharp_cents + (b.sharp_cents - a.sharp_cents) * t;
        }
    }
    points[points.len() - 1].sharp_cents
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_profile_validates_and_round_trips_through_json() {
        let profile = crate::profile::presets::violin();
        profile.validate().expect("default profile");
        let json = profile.to_json().expect("serialize");
        let parsed = InstrumentProfile::from_json(&json).expect("parse");
        assert_eq!(parsed.id, profile.id);
        assert_eq!(parsed.strings.len(), profile.strings.len());
        assert_eq!(parsed.body.modes.len(), profile.body.modes.len());
        for (a, b) in parsed.body.modes.iter().zip(&profile.body.modes) {
            assert!((a.frequency_hz - b.frequency_hz).abs() < 1e-9);
            assert!((a.q - b.q).abs() < 1e-9);
            assert!((a.mobility_residue - b.mobility_residue).abs() < 1e-9);
        }
        assert_eq!(parsed.pitch_compensation, profile.pitch_compensation);
        assert_eq!(parsed.strings.len(), 4);
        assert_eq!(parsed.body.modes.len(), 26);
        let shipped = InstrumentProfile::from_json(include_str!("../../profiles/violin.json")).expect("shipped JSON");
        assert_eq!(shipped.id, parsed.id);
        assert_eq!(shipped.strings, parsed.strings);
        assert_eq!(shipped.character, parsed.character);
    }

    #[test]
    fn validation_bounds_derived_open_string_delay_storage() {
        let mut tiny_a4 = crate::profile::presets::violin();
        tiny_a4.tuning.a4_hz = 1.0e-5;
        assert!(tiny_a4.validate().is_err(), "tiny A4 must be refused before allocating delay buffers");

        // The existing presets, including the five-string bass, stay inside the storage budget.
        for profile in crate::profile::presets::all() {
            profile.validate().unwrap_or_else(|error| panic!("{}: {error}", profile.id));
        }
    }

    #[test]
    fn validation_rejects_broken_profiles() {
        let mut low_tension = crate::profile::presets::violin();
        low_tension.strings[0].tension_n = 1.0;
        assert!(low_tension.validate().is_err());

        let mut unordered = crate::profile::presets::violin();
        unordered.strings.swap(0, 1);
        assert!(unordered.validate().is_err());

        let mut bad_modes = crate::profile::presets::violin();
        bad_modes.body.modes[0].frequency_hz = f64::NAN;
        assert!(bad_modes.validate().is_err());

        let mut bad_quality = crate::profile::presets::violin();
        bad_quality.quality.low.modes = 30;
        assert!(bad_quality.validate().is_err());
        let mut bad_rate = crate::profile::presets::violin();
        bad_rate.quality.low.solver_rate_hz = 1.0;
        assert!(bad_rate.validate().is_err());
        let mut bad_character = crate::profile::presets::violin();
        bad_character.character.air_gain = 2.0;
        assert!(bad_character.validate().is_err());
        let mut bad_taps = crate::profile::presets::violin();
        bad_taps.character.finish_late_l_s = 0.5;
        assert!(bad_taps.validate().is_err());
    }

    #[test]
    fn pitch_compensation_interpolates_and_clamps() {
        let profile = crate::profile::presets::violin();
        assert!((bowed_pitch_sharp_cents(&profile, frequency_for_key(440.0, 55.0)) - (-2.16)).abs() < 1e-9);
        assert!((bowed_pitch_sharp_cents(&profile, frequency_for_key(440.0, 100.0)) - (-28.64)).abs() < 1e-9);
        let midpoint = bowed_pitch_sharp_cents(&profile, frequency_for_key(440.0, 55.5));
        assert!(midpoint > -2.16 && midpoint < -1.89);
        assert_eq!(bowed_pitch_sharp_cents(&profile, 1.0), -2.16);
    }

    #[test]
    fn all_presets_validate_and_round_trip_through_json() {
        for profile in [
            crate::profile::presets::violin(),
            crate::profile::presets::viola(),
            crate::profile::presets::cello(),
            crate::profile::presets::double_bass(),
            crate::profile::presets::double_bass_five_string(),
        ] {
            profile.validate().unwrap_or_else(|error| panic!("{}: {}", profile.id, error));
            let json = profile.to_json().expect("serialize");
            let parsed = InstrumentProfile::from_json(&json).expect("parse");
            assert_eq!(parsed.id, profile.id);
            assert_eq!(parsed.strings.len(), profile.strings.len());
            assert_eq!(parsed.tuning, profile.tuning);
            assert_eq!(parsed.performance, profile.performance);
            let json_again = parsed.to_json().expect("serialize again");
            let parsed_again = InstrumentProfile::from_json(&json_again).expect("parse again");
            assert_eq!(parsed_again.id, parsed.id);
            assert_eq!(parsed_again.strings.len(), parsed.strings.len());
            assert_eq!(parsed_again.tuning, parsed.tuning);
            assert_eq!(parsed_again.performance, parsed.performance);
        }
    }

    #[test]
    fn tuning_intervals_and_performance_fields_are_validated() {
        let mut profile = crate::profile::presets::double_bass();
        assert_eq!(profile.tuning.intervals_semitones, vec![5.0, 5.0, 5.0]);
        profile.tuning.intervals_semitones = vec![7.0, 7.0, 7.0];
        assert!(profile.validate().is_err());

        let mut profile = crate::profile::presets::cello();
        profile.quality.low.solver_rate_hz = 48_000.0;
        profile.quality.balanced.solver_rate_hz = 192_000.0;
        profile.performance.wolf = Some(WolfNoteSpec {
            frequency_hz: 1_500.0,
            q: 10.0,
            output_gain: 0.1,
            max_feedback: 0.2,
            clamp_to_body_mode: true,
        });
        assert!(profile.validate().is_err());

        let mut profile = crate::profile::presets::viola();
        profile.performance.register.low_gain = f64::NAN;
        assert!(profile.validate().is_err());
        let mut profile = crate::profile::presets::violin();
        profile.fingerboard.string_spacing_m = 0.0;
        assert!(profile.validate().is_err());
    }
}
