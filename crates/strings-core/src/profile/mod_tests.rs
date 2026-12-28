// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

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
    assert_profile_close(&shipped, &profile);
    for (name, json, preset) in [
        ("viola", include_str!("../../profiles/viola.json"), crate::profile::presets::viola()),
        ("cello", include_str!("../../profiles/cello.json"), crate::profile::presets::cello()),
        ("double-bass", include_str!("../../profiles/double-bass.json"), crate::profile::presets::double_bass()),
    ] {
        let shipped = InstrumentProfile::from_json(json).unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_profile_close(&shipped, &preset);
    }
}

fn close(left: f64, right: f64) -> bool {
    (left - right).abs() <= 1e-9 * left.abs().max(right.abs()).max(1.0)
}

fn assert_profile_close(left: &InstrumentProfile, right: &InstrumentProfile) {
    assert_eq!(left.format_version, right.format_version);
    assert_eq!(left.id, right.id);
    assert_eq!(left.name, right.name);
    assert_eq!(left.tuning, right.tuning);
    assert!(close(left.scale_length_m, right.scale_length_m));
    assert_eq!(left.strings.len(), right.strings.len());
    for (a, b) in left.strings.iter().zip(&right.strings) {
        assert_eq!(a.name, b.name);
        assert_eq!(a.open_note, b.open_note);
        for (x, y) in [
            (a.linear_mass_density_kg_per_m, b.linear_mass_density_kg_per_m),
            (a.tension_n, b.tension_n),
            (a.impedance_ns_per_m, b.impedance_ns_per_m),
            (a.base_t60_s, b.base_t60_s),
            (a.loss_pole_ref, b.loss_pole_ref),
            (a.torsion_frequency_ratio, b.torsion_frequency_ratio),
            (a.torsion_impedance_ratio, b.torsion_impedance_ratio),
            (a.torsion_loss_pole_ref, b.torsion_loss_pole_ref),
            (a.sympathetic_coupling, b.sympathetic_coupling),
        ] {
            assert!(close(x, y), "{x} != {y}");
        }
    }
    assert_eq!(left.body.modes.len(), right.body.modes.len());
    for (a, b) in left.body.modes.iter().zip(&right.body.modes) {
        assert!(close(a.frequency_hz, b.frequency_hz));
        assert!(close(a.q, b.q));
        assert!(close(a.mobility_residue, b.mobility_residue));
    }
    assert!(close(left.body.vertical_coupling, right.body.vertical_coupling));
    assert!(close(left.body.direct_bridge_mix, right.body.direct_bridge_mix));
    assert!(close(left.body.output_trim, right.body.output_trim));
    assert!(close(left.body.knock_gain, right.body.knock_gain));
    assert_eq!(left.body.admittance.len(), right.body.admittance.len());
    for (a, b) in left.body.admittance.iter().zip(&right.body.admittance) {
        assert!(close(a.frequency_hz, b.frequency_hz));
        assert!(close(a.real_mobility, b.real_mobility));
        assert!(close(a.imag_mobility, b.imag_mobility));
    }
    assert_eq!(left.bow, right.bow);
    assert_eq!(left.fingerboard, right.fingerboard);
    assert_eq!(left.rosin, right.rosin);
    assert_eq!(left.character, right.character);
    assert_eq!(left.performance, right.performance);
    assert_eq!(left.pitch_compensation, right.pitch_compensation);
    assert_eq!(left.quality, right.quality);
}

#[test]
fn the_shipped_string_profiles_match_the_presets() {
    for (text, built) in [
        (include_str!("../../profiles/viola.json"), crate::profile::presets::viola()),
        (include_str!("../../profiles/cello.json"), crate::profile::presets::cello()),
        (include_str!("../../profiles/double-bass.json"), crate::profile::presets::double_bass()),
    ] {
        let shipped = InstrumentProfile::from_json(text).expect("shipped profile JSON");
        let round_tripped = InstrumentProfile::from_json(&built.to_json().expect("serialize")).expect("parse");
        assert_eq!(shipped, round_tripped);
    }
}

#[test]
fn shipped_presets_have_bounded_pitch_compensation() {
    for profile in crate::profile::presets::all() {
        for point in &profile.pitch_compensation {
            assert!(
                point.sharp_cents.is_finite() && point.sharp_cents.abs() <= 50.0,
                "{} at note {} has outlier pitch compensation {} cents",
                profile.id,
                point.note,
                point.sharp_cents
            );
        }
    }
}

#[test]
fn validation_bounds_derived_open_string_delay_storage() {
    let mut tiny_a4 = crate::profile::presets::violin();
    tiny_a4.tuning.a4_hz = 1.0e-5;
    let error = tiny_a4.validate().expect_err("tiny A4 must be refused before allocating delay buffers");
    assert!(error.0.contains("20 Hz"), "wrong validation error: {error}");

    let mut storage = crate::profile::presets::violin();
    storage.tuning.a4_hz = 50.0;
    storage.quality.high.solver_rate_hz = 768_000.0;
    let error = storage.validate().expect_err("an oversized open-string delay must be rejected");
    assert!(
        error.0.contains("open-string delay") && error.0.contains("storage budget"),
        "wrong validation error: {error}"
    );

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

    let mut profile = crate::profile::presets::violin();
    profile.tuning.a4_hz = 30.0;
    assert!(profile.validate().is_err(), "open strings below the solver's 20 Hz frequency floor must be rejected");

    let mut profile = crate::profile::presets::violin();
    profile.body.modes.truncate(1);
    profile.quality.low.modes = 1;
    profile.quality.balanced.modes = 1;
    profile.quality.high.modes = 1;
    profile.quality.low.solver_rate_hz = 48_000.0;
    profile.quality.balanced.solver_rate_hz = 48_000.0;
    profile.quality.high.solver_rate_hz = 48_000.0;
    profile.tuning.a4_hz = 14_000.0;
    profile.tuning.min_key = 55;
    profile.tuning.max_key = 55;
    profile.strings.truncate(1);
    profile.strings[0].open_note = 55;
    profile.tuning.intervals_semitones.clear();
    let error = profile.validate().expect_err("open strings above the minimum-delay limit must be rejected");
    assert!(
        error.0.contains("exceeds the lowest solver rate's minimum waveguide delay"),
        "wrong validation error: {error}"
    );
}
#[test]
fn validation_rejects_unplayable_ranges_modes_and_reserved_contacts() {
    let mut profile = crate::profile::presets::violin();
    profile.tuning.max_key = 128;
    assert!(profile.validate().is_err(), "MIDI keys above 127 must fail");

    let mut profile = crate::profile::presets::violin();
    profile.tuning.a4_hz = 1.0e300;
    assert!(profile.validate().is_err(), "overflowing open frequencies must fail");

    let mut profile = crate::profile::presets::violin();
    profile.quality.low.solver_rate_hz = 8_000.0;
    profile.quality.balanced.solver_rate_hz = 8_000.0;
    profile.quality.high.solver_rate_hz = 8_000.0;
    assert!(profile.validate().is_err(), "body modes above solver Nyquist must fail");

    let mut profile = crate::profile::presets::violin();
    profile.quality.low.solver_rate_hz = 32_000.0;
    profile.quality.balanced.solver_rate_hz = 32_000.0;
    profile.quality.high.solver_rate_hz = 32_000.0;
    profile.tuning.max_key = 127;
    assert!(profile.validate().is_err(), "top notes above the string frequency clamp must fail");
    profile.tuning.max_key = 115;
    assert!(profile.validate().is_ok(), "top notes below the string frequency clamp should pass");

    let mut profile = crate::profile::presets::violin();
    profile.strings[0].sympathetic_coupling = 1.5;
    assert!(profile.validate().is_err(), "sympathetic coupling above one must fail");

    let mut profile = crate::profile::presets::violin();
    profile.bow.hair_mass_kg = 0.1;
    assert!(profile.validate().is_err(), "unmodeled bow hair mass must fail");

    let mut profile = crate::profile::presets::violin();
    profile.performance.wolf = Some(WolfNoteSpec {
        frequency_hz: 440.0,
        q: 0.5,
        output_gain: 0.1,
        max_feedback: 0.2,
        clamp_to_body_mode: true,
    });
    assert!(profile.validate().is_err(), "wolf q below one must fail");
}
