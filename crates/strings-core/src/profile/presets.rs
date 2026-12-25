// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Built-in serializable instrument presets: violin, viola, cello and double bass.
//!
//! Violin uses the existing calibrated profile; Cello, Viola and Double Bass are the built-in
//! lower-register profiles with instrument-appropriate tunings, scale lengths, body scaling,
//! register/wolf data and bow/fingerboard/character timings.

use crate::profile::{
    AdmittancePoint, BodyModeSpec, BodyModelSpec, BowSpec, CharacterProfile, FingerboardSpec, InstrumentProfile,
    PerformanceProfile, PitchPoint, QualityModeProfile, QualityProfile, RegisterProfile, RosinSpec, StringSpec,
    TuningSpec, WolfNoteSpec,
};

/// Reference bridge mobility at log-spaced frequencies from a modal bank.
fn modal_admittance_points(modes: &[BodyModeSpec]) -> Vec<AdmittancePoint> {
    let mut out = Vec::with_capacity(16);
    for index in 0..16 {
        let frequency_hz = 60.0 * 1000f64.powf(index as f64 / 15.0);
        let w = std::f64::consts::TAU * frequency_hz;
        let mut real = 0.0;
        let mut imag = 0.0;
        for &mode in modes {
            let w0 = std::f64::consts::TAU * mode.frequency_hz;
            let gamma = w0 / mode.q;
            let denom = (w0 * w0 - w * w).powi(2) + (gamma * w).powi(2);
            if denom <= 0.0 {
                continue;
            }
            let residue = mode.mobility_residue * 1e-6;
            real += residue * gamma * w * w / denom;
            imag += residue * w * (w0 * w0 - w * w) / denom;
        }
        out.push(AdmittancePoint { frequency_hz, real_mobility: real, imag_mobility: imag });
    }
    out
}

fn scaled_body(source: &BodyModelSpec, pitch_scale: f64, output_trim: f64) -> BodyModelSpec {
    let modes: Vec<BodyModeSpec> = source
        .modes
        .iter()
        .map(|mode| BodyModeSpec {
            frequency_hz: (mode.frequency_hz * pitch_scale).max(20.0),
            q: mode.q,
            mobility_residue: mode.mobility_residue,
        })
        .collect();
    let admittance = modal_admittance_points(&modes);
    BodyModelSpec {
        modes,
        vertical_coupling: source.vertical_coupling,
        direct_bridge_mix: source.direct_bridge_mix,
        output_trim,
        knock_gain: source.knock_gain,
        admittance,
    }
}

fn make_string(
    name: &str,
    open_note: u8,
    impedance: f64,
    tension_n: f64,
    base_t60_s: f64,
    torsion_frequency_ratio: f64,
) -> StringSpec {
    StringSpec {
        name: name.to_string(),
        open_note,
        linear_mass_density_kg_per_m: impedance * impedance / tension_n,
        tension_n,
        impedance_ns_per_m: impedance,
        base_t60_s,
        loss_pole_ref: 0.05,
        torsion_frequency_ratio,
        torsion_impedance_ratio: 4.5,
        torsion_loss_pole_ref: 0.15,
        sympathetic_coupling: 1.0,
    }
}

/// Default violin preset, preserving the calibrated hardware values.
pub fn violin_profile() -> InstrumentProfile {
    violin()
}

/// The default Viola profile: C3-G3-D4-A4 fifths, 0.37 m scale, a 0.88-scaled body and viola
/// bow/fingerboard/character timings.
pub fn viola() -> InstrumentProfile {
    let mut profile = violin();
    profile.id = "viola".into();
    profile.name = "Viola".into();
    profile.scale_length_m = 0.37;
    profile.tuning = TuningSpec { a4_hz: 440.0, min_key: 48, max_key: 88, intervals_semitones: vec![7.0, 7.0, 7.0] };
    profile.strings = vec![
        make_string("C3", 48, 0.4195, 55.0, 3.8, 4.8),
        make_string("G3", 55, 0.3380, 52.0, 3.3, 5.0),
        make_string("D4", 62, 0.2670, 55.0, 2.8, 5.2),
        make_string("A4", 69, 0.2190, 60.0, 2.4, 5.3),
    ];
    profile.body = scaled_body(&profile.body, 0.88, 4.2);
    profile.performance = PerformanceProfile {
        bow_force_scale: 1.05,
        bow_speed_scale: 1.0,
        stroke_force_scale: 1.05,
        stroke_noise_scale: 1.0,
        vibrato_depth_scale: 1.0,
        vibrato_rate_scale: 0.98,
        legato_time_scale: 1.05,
        sympathetic_scale: 1.05,
        register: RegisterProfile {
            low_hz: 220.0,
            high_hz: 400.0,
            low_gain: 1.08,
            high_gain: 0.96,
            low_damping_scale: 1.05,
            high_damping_scale: 0.95,
        },
        wolf: None,
        strokes: PerformanceProfile::default().strokes,
    };
    profile.bow.bridge_distance_m = 0.034;
    profile.bow.contact_tau_s = 0.0042;
    profile.bow.speed_attack_tau_s = 0.014;
    profile.bow.speed_release_tau_s = 0.021;
    profile.bow.position_tau_s = 0.001_35;
    profile.bow.pluck_seconds = 0.003_8;
    profile.fingerboard.pad_width_m = 0.009;
    profile.fingerboard.string_spacing_m = 0.013;
    profile.fingerboard.pad_smooth_tau_s = 0.0042;
    profile.character.spiccato_seconds = 0.120;
    profile.character.spiccato_release_s = 0.060;
    profile.character.spiccato_lift_s = 0.045;
    profile.character.tremolo_hz = 9.0;
    profile.character.tremolo_smooth_s = 0.0042;
    profile.character.air_corner_hz = 1_600.0;
    // Measured bowed pitch error of the Viola profile at each semitone from
    // MIDI key 48 to 88; the solver subtracts it so the open and stopped strings
    // sit at equal temperament.
    const VIOLA_PITCH_CENTS: [f64; 41] = [
        -3.5, -9.0, -5.2, -3.6, -5.5, -3.4, -7.0, -5.2, -3.5, -2.5, -4.5, -3.7, -4.4, -3.4, -2.1, -2.0, -1.8, -2.3,
        -2.1, -2.0, -1.7, -0.3, -0.5, -0.8, -1.1, -0.9, -0.3, 0.6, 0.0, 0.6, -2.3, -3.0, -5.6, -5.2, -6.7, -9.2, -9.0,
        -8.3, -12.8, -125.2, -19.0,
    ];
    profile.pitch_compensation = VIOLA_PITCH_CENTS
        .iter()
        .enumerate()
        .map(|(index, &sharp_cents)| PitchPoint { note: 48.0 + index as f64, sharp_cents })
        .collect();
    profile
}

/// The default Cello profile: C2-G2-D3-A3 fifths, 0.69 m scale, cello bow/fingerboard timings,
/// a 172 Hz wolf note and pitch compensation across C2..C6.
pub fn cello() -> InstrumentProfile {
    let mut profile = violin();
    profile.id = "cello".into();
    profile.name = "Cello".into();
    profile.scale_length_m = 0.69;
    profile.tuning = TuningSpec { a4_hz: 440.0, min_key: 36, max_key: 84, intervals_semitones: vec![7.0, 7.0, 7.0] };
    profile.strings = vec![
        make_string("C2", 36, 0.6200, 90.0, 4.5, 4.8),
        make_string("G2", 43, 0.4800, 85.0, 4.0, 5.0),
        make_string("D3", 50, 0.3600, 80.0, 3.4, 5.2),
        make_string("A3", 57, 0.2800, 75.0, 2.8, 5.3),
    ];
    profile.body = scaled_body(&profile.body, 0.55, 4.0);
    profile.performance = PerformanceProfile {
        bow_force_scale: 1.1,
        bow_speed_scale: 1.05,
        stroke_force_scale: 1.1,
        stroke_noise_scale: 1.0,
        vibrato_depth_scale: 1.05,
        vibrato_rate_scale: 0.92,
        legato_time_scale: 1.1,
        sympathetic_scale: 1.0,
        register: RegisterProfile {
            low_hz: 130.0,
            high_hz: 500.0,
            low_gain: 1.12,
            high_gain: 0.92,
            low_damping_scale: 0.85,
            high_damping_scale: 1.0,
        },
        wolf: Some(WolfNoteSpec {
            frequency_hz: 172.0,
            q: 12.0,
            output_gain: 0.15,
            max_feedback: 0.3,
            clamp_to_body_mode: true,
        }),
        strokes: PerformanceProfile::default().strokes,
    };
    profile.bow.bridge_distance_m = 0.045;
    profile.bow.contact_tau_s = 0.0045;
    profile.bow.speed_attack_tau_s = 0.016;
    profile.bow.speed_release_tau_s = 0.024;
    profile.bow.position_tau_s = 0.0015;
    profile.bow.pluck_seconds = 0.0045;
    profile.fingerboard.pad_width_m = 0.010;
    profile.fingerboard.string_spacing_m = 0.016;
    profile.fingerboard.pad_smooth_tau_s = 0.0045;
    profile.character.spiccato_seconds = 0.130;
    profile.character.spiccato_release_s = 0.065;
    profile.character.spiccato_lift_s = 0.050;
    profile.character.tremolo_hz = 8.5;
    profile.character.tremolo_smooth_s = 0.0045;
    profile.character.air_corner_hz = 1_400.0;
    // Measured bowed pitch error of the Cello profile at each semitone C2..C6; the solver
    // subtracts it so the open and stopped strings sit at equal temperament.
    const CELLO_PITCH_CENTS: [f64; 49] = [
        -0.25, -5.75, -8.00, -8.50, -2.50, 0.75, -2.25, 7.00, -3.50, -6.25, 0.25, -8.25, -7.00, -6.50, -4.00, -6.25,
        -4.25, -3.25, -5.50, -5.25, -3.75, -3.75, -2.00, -2.00, -2.25, -3.00, -3.25, -0.75, -1.50, -1.50, -1.25, -2.00,
        -1.75, -1.25, -0.75, -1.25, -0.25, -1.50, -2.50, -0.50, 0.25, -1.50, -2.25, -2.50, -4.25, -7.75, -9.75, -10.25,
        -9.50,
    ];
    profile.pitch_compensation = CELLO_PITCH_CENTS
        .iter()
        .enumerate()
        .map(|(index, &sharp_cents)| PitchPoint { note: 36.0 + index as f64, sharp_cents })
        .collect();
    profile
}

/// The default Double Bass profile: E1-A1-D2-G2 fourths, 1.06 m scale, a 0.36-scaled body, a
/// 62 Hz wolf note and bass bow/fingerboard/character timings.
pub fn double_bass() -> InstrumentProfile {
    let mut profile = violin();
    profile.id = "double-bass".into();
    profile.name = "Double Bass".into();
    profile.scale_length_m = 1.06;
    profile.tuning = TuningSpec { a4_hz: 440.0, min_key: 28, max_key: 55, intervals_semitones: vec![5.0, 5.0, 5.0] };
    profile.strings = vec![
        make_string("E1", 28, 0.8500, 140.0, 5.5, 4.8),
        make_string("A1", 33, 0.6500, 130.0, 5.0, 5.0),
        make_string("D2", 38, 0.5000, 120.0, 4.4, 5.2),
        make_string("G2", 43, 0.4000, 100.0, 3.8, 5.3),
    ];
    profile.body = scaled_body(&profile.body, 0.36, 3.8);
    profile.performance = PerformanceProfile {
        bow_force_scale: 1.2,
        bow_speed_scale: 1.1,
        stroke_force_scale: 1.2,
        stroke_noise_scale: 1.0,
        vibrato_depth_scale: 0.95,
        vibrato_rate_scale: 0.85,
        legato_time_scale: 1.15,
        sympathetic_scale: 0.9,
        register: RegisterProfile {
            low_hz: 70.0,
            high_hz: 300.0,
            low_gain: 1.15,
            high_gain: 0.9,
            low_damping_scale: 0.8,
            high_damping_scale: 1.0,
        },
        wolf: Some(WolfNoteSpec {
            frequency_hz: 62.0,
            q: 9.0,
            output_gain: 0.1,
            max_feedback: 0.2,
            clamp_to_body_mode: true,
        }),
        strokes: PerformanceProfile::default().strokes,
    };
    profile.bow.bridge_distance_m = 0.055;
    profile.bow.contact_tau_s = 0.0055;
    profile.bow.speed_attack_tau_s = 0.020;
    profile.bow.speed_release_tau_s = 0.030;
    profile.bow.position_tau_s = 0.001_8;
    profile.bow.pluck_seconds = 0.006;
    profile.fingerboard.pad_width_m = 0.012;
    profile.fingerboard.string_spacing_m = 0.018;
    profile.fingerboard.pad_smooth_tau_s = 0.0055;
    profile.character.spiccato_seconds = 0.150;
    profile.character.spiccato_release_s = 0.075;
    profile.character.spiccato_lift_s = 0.060;
    profile.character.tremolo_hz = 8.0;
    profile.character.tremolo_smooth_s = 0.0055;
    profile.character.air_corner_hz = 1_200.0;
    // Measured bowed pitch error of the Double Bass profile at each semitone from
    // MIDI key 28 to 55; the solver subtracts it so the open and stopped strings
    // sit at equal temperament.
    const DOUBLE_BASS_PITCH_CENTS: [f64; 28] = [
        -11.9, -6.0, -9.3, -11.4, -6.9, -8.3, -12.1, -5.9, -14.7, -16.7, -8.8, -4.3, -0.8, -11.0, -15.7, -10.0, -10.1,
        -5.3, -9.5, -2.2, -14.2, -6.0, -3.3, -3.4, -9.8, -3.3, -3.6, -4.1,
    ];
    profile.pitch_compensation = DOUBLE_BASS_PITCH_CENTS
        .iter()
        .enumerate()
        .map(|(index, &sharp_cents)| PitchPoint { note: 28.0 + index as f64, sharp_cents })
        .collect();
    profile
}

/// A validated 5-string double-bass profile (B0-E1-A1-D2-G2, fourths).
pub fn double_bass_five_string() -> InstrumentProfile {
    let mut profile = double_bass();
    profile.id = "double-bass-5".into();
    profile.name = "Double Bass (5-string)".into();
    profile.tuning.min_key = 23;
    profile.tuning.intervals_semitones = vec![5.0, 5.0, 5.0, 5.0];
    profile.strings.insert(0, make_string("B0", 23, 1.05, 155.0, 5.8, 4.8));
    profile
}

/// The built-in four-string presets and the five-string double bass.
pub fn all() -> [InstrumentProfile; 5] {
    [violin(), viola(), cello(), double_bass(), double_bass_five_string()]
}
/// The default built-in violin profile.
pub fn violin() -> InstrumentProfile {
    let strings = vec![
        StringSpec {
            name: "G3".into(),
            open_note: 55,
            linear_mass_density_kg_per_m: 0.002_456_58,
            tension_n: 41.112,
            impedance_ns_per_m: 0.317_8,
            base_t60_s: 3.5,
            loss_pole_ref: 0.05,
            torsion_frequency_ratio: 4.8,
            torsion_impedance_ratio: 4.5,
            torsion_loss_pole_ref: 0.15,
            sympathetic_coupling: 1.0,
        },
        StringSpec {
            name: "D4".into(),
            open_note: 62,
            linear_mass_density_kg_per_m: 0.001_284_7,
            tension_n: 48.260,
            impedance_ns_per_m: 0.249,
            base_t60_s: 3.0,
            loss_pole_ref: 0.05,
            torsion_frequency_ratio: 5.0,
            torsion_impedance_ratio: 4.5,
            torsion_loss_pole_ref: 0.15,
            sympathetic_coupling: 1.0,
        },
        StringSpec {
            name: "A4".into(),
            open_note: 69,
            linear_mass_density_kg_per_m: 0.000_689_05,
            tension_n: 58.110,
            impedance_ns_per_m: 0.2001,
            base_t60_s: 2.5,
            loss_pole_ref: 0.05,
            torsion_frequency_ratio: 5.2,
            torsion_impedance_ratio: 4.5,
            torsion_loss_pole_ref: 0.15,
            sympathetic_coupling: 1.0,
        },
        StringSpec {
            name: "E5".into(),
            open_note: 76,
            linear_mass_density_kg_per_m: 0.000_412_53,
            tension_n: 78.099,
            impedance_ns_per_m: 0.1795,
            base_t60_s: 2.2,
            loss_pole_ref: 0.05,
            torsion_frequency_ratio: 5.4,
            torsion_impedance_ratio: 4.5,
            torsion_loss_pole_ref: 0.15,
            sympathetic_coupling: 1.0,
        },
    ];
    let body_modes = vec![
        BodyModeSpec { frequency_hz: 269.8, q: 12.4, mobility_residue: 0.7491 * 0.7491 },
        BodyModeSpec { frequency_hz: 423.5, q: 12.2, mobility_residue: 4.029 * 4.029 },
        BodyModeSpec { frequency_hz: 527.0, q: 14.7, mobility_residue: 5.474 * 5.474 },
        BodyModeSpec { frequency_hz: 783.2, q: 10.5, mobility_residue: 2.855 * 2.855 },
        BodyModeSpec { frequency_hz: 910.3, q: 18.3, mobility_residue: 3.504 * 3.504 },
        BodyModeSpec { frequency_hz: 1015.4, q: 18.3, mobility_residue: 3.263 * 3.263 },
        BodyModeSpec { frequency_hz: 1117.4, q: 14.7, mobility_residue: 5.478 * 5.478 },
        BodyModeSpec { frequency_hz: 1212.8, q: 24.2, mobility_residue: 2.059 * 2.059 },
        BodyModeSpec { frequency_hz: 1509.2, q: 9.4, mobility_residue: 7.244 * 7.244 },
        BodyModeSpec { frequency_hz: 1706.8, q: 5.0, mobility_residue: 3.929 * 3.929 },
        BodyModeSpec { frequency_hz: 1778.2, q: 5.0, mobility_residue: 5.496 * 5.496 },
        BodyModeSpec { frequency_hz: 1878.1, q: 18.3, mobility_residue: 3.998 * 3.998 },
        BodyModeSpec { frequency_hz: 2123.9, q: 10.7, mobility_residue: 9.462 * 9.462 },
        BodyModeSpec { frequency_hz: 2369.2, q: 18.3, mobility_residue: 8.306 * 8.306 },
        BodyModeSpec { frequency_hz: 2571.7, q: 5.0, mobility_residue: 5.521 * 5.521 },
        BodyModeSpec { frequency_hz: 2679.3, q: 18.3, mobility_residue: 5.471 * 5.471 },
        BodyModeSpec { frequency_hz: 2829.8, q: 14.5, mobility_residue: 8.98 * 8.98 },
        BodyModeSpec { frequency_hz: 3200.2, q: 7.9, mobility_residue: 10.44 * 10.44 },
        BodyModeSpec { frequency_hz: 3426.5, q: 5.0, mobility_residue: 2.931 * 2.931 },
        BodyModeSpec { frequency_hz: 3668.8, q: 18.3, mobility_residue: 5.254 * 5.254 },
        BodyModeSpec { frequency_hz: 3874.9, q: 5.6, mobility_residue: 11.51 * 11.51 },
        BodyModeSpec { frequency_hz: 4565.4, q: 5.0, mobility_residue: 8.272 * 8.272 },
        BodyModeSpec { frequency_hz: 5233.9, q: 5.0, mobility_residue: 8.476 * 8.476 },
        BodyModeSpec { frequency_hz: 6337.4, q: 5.0, mobility_residue: 4.687 * 4.687 },
        BodyModeSpec { frequency_hz: 6693.4, q: 5.0, mobility_residue: 5.384 * 5.384 },
        BodyModeSpec { frequency_hz: 7994.7, q: 5.0, mobility_residue: 9.653 * 9.653 },
    ];
    let admittance = modal_admittance_points(&body_modes);
    let sharp = [
        -2.16, -1.89, -2.29, -2.54, -1.79, -2.14, -2.03, -1.59, -1.81, -2.72, -1.75, -1.13, -1.44, -1.08, -0.64, -1.23,
        -0.65, -0.16, -0.09, -0.48, -0.33, -0.57, 0.38, -0.38, -1.06, -3.60, -4.18, -5.77, -7.42, -9.43, -10.66,
        -12.44, -14.98, -17.33, -17.80, -20.24, -20.31, -20.82, -19.70, -25.94, -22.82, -28.95, -29.89, -29.64, -30.82,
        -28.64,
    ];
    let pitch_compensation =
        sharp.iter().enumerate().map(|(i, &cents)| PitchPoint { note: 55.0 + i as f64, sharp_cents: cents }).collect();
    InstrumentProfile {
        format_version: 1,
        id: "violin".into(),
        name: "Violin".into(),
        tuning: TuningSpec { a4_hz: 440.0, min_key: 55, max_key: 100, intervals_semitones: vec![7.0, 7.0, 7.0] },
        scale_length_m: 0.33,
        strings,
        body: BodyModelSpec {
            modes: body_modes,
            vertical_coupling: 0.7,
            direct_bridge_mix: 0.035,
            output_trim: 4.5,
            knock_gain: 0.8,
            admittance,
        },
        bow: BowSpec {
            bridge_distance_m: 0.027,
            contact_tau_s: 0.004,
            speed_attack_tau_s: 0.012,
            speed_release_tau_s: 0.018,
            position_tau_s: 0.0012,
            pluck_seconds: 0.0032,
            pluck_force_scale: 5.0,
            hair_mass_kg: 0.0,
            hair_stiffness: 0.0,
            hair_damping: 0.0,
            ribbon_width_m: 0.0,
        },
        fingerboard: FingerboardSpec {
            pad_width_m: 0.008,
            string_spacing_m: 0.011,
            pad_impedance_max: 1500.0,
            pressure_exponent: 4.0,
            pad_smooth_tau_s: 0.004,
        },
        rosin: RosinSpec {
            jump_gain: 0.5,
            v_offset: 0.27,
            power: -0.4,
            yield_low_t: 0.344,
            yield_span: 1.217,
            yield_transition_k: 28.34,
            yield_width_k: 12.96,
            heat_gain: 299.5,
            cool_rate: 1800.0,
            cool_speed: 0.011,
            temperature_max_k: 300.0,
            noise_scale: 1.0,
        },
        character: CharacterProfile::default(),
        performance: PerformanceProfile::default(),
        pitch_compensation,
        quality: QualityProfile {
            low: QualityModeProfile { modes: 10, solver_rate_hz: 96_000.0, sympathetic_scale: 0.25 },
            balanced: QualityModeProfile { modes: 26, solver_rate_hz: 192_000.0, sympathetic_scale: 1.0 },
            high: QualityModeProfile { modes: 26, solver_rate_hz: 384_000.0, sympathetic_scale: 1.0 },
        },
    }
}
