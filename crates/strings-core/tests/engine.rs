// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Deterministic engine smoke tests across instrument profiles and host rates.

use strings_core::profile::hooks::{InstrumentHooks, PrepState};
use strings_core::profile::presets;
use strings_core::{Controls, EngineError, InstrumentProfile, StringsEngine};

fn rms(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let sum: f64 = samples.iter().map(|&s| f64::from(s) * f64::from(s)).sum();
    (sum / samples.len() as f64).sqrt() as f32
}

fn peak(samples: &[f32]) -> f32 {
    samples.iter().fold(0.0f32, |peak, &sample| peak.max(sample.abs()))
}

fn render_note(
    profile: InstrumentProfile,
    rate: f64,
    key: u8,
    frames: usize,
) -> Result<(StringsEngine, Vec<f32>), EngineError> {
    let mut engine = StringsEngine::new(profile, rate)?;
    engine.note_on(key, 0.85);
    let controls = Controls::DEFAULT;
    let mut output = vec![0.0f32; frames];
    engine.process_block(&mut output, &controls);
    Ok((engine, output))
}

#[test]
fn stub_profiles_render_bounded_at_48_and_96_khz() -> Result<(), EngineError> {
    for profile in [
        presets::violin(),
        presets::viola(),
        presets::cello(),
        presets::double_bass(),
        presets::double_bass_five_string(),
    ] {
        profile.validate()?;
        let key = profile.strings.last().map_or(69, |string| string.open_note);
        for rate in [48_000.0, 96_000.0] {
            let frames = (rate * 0.35) as usize;
            let (engine, output) = render_note(profile.clone(), rate, key, frames)?;
            assert!(
                output.iter().all(|sample| sample.is_finite()),
                "{} at {rate} produced non-finite output",
                profile.id
            );
            let level = rms(&output);
            assert!(level > 1.0e-5, "{} at {rate} was silent", profile.id);
            assert!(peak(&output) < 1_000.0, "{} at {rate} ran away", profile.id);
            assert_eq!(engine.profile().id, profile.id);
            assert!(engine.solver_rate_hz() >= 96_000.0);
        }
    }
    Ok(())
}

#[test]
fn five_string_bass_accepts_the_low_b_string_while_four_string_ignores_it() -> Result<(), EngineError> {
    let five = presets::double_bass_five_string();
    let (engine_five, output_five) = render_note(five, 48_000.0, 23, 6_000)?;
    assert!(output_five.iter().all(|sample| sample.is_finite()));
    let held = engine_five.bowed_strings();
    assert!(held[0].1 && held[0].0 == 23, "low B string was not allocated: {:?}", held[0]);

    let (engine_four, _) = render_note(presets::double_bass(), 48_000.0, 23, 6_000)?;
    let held_four = engine_four.bowed_strings();
    assert!(!held_four.iter().any(|&(_, active)| active), "4-string bass accepted out-of-range B0");
    Ok(())
}

struct ForceHook {
    prep: PrepState,
}

impl InstrumentHooks for ForceHook {
    fn bow_force_scale(&self, _profile: &InstrumentProfile) -> f64 {
        1.7
    }

    fn string_prep(&self, _profile: &InstrumentProfile, _string: usize) -> PrepState {
        self.prep
    }
}

#[test]
fn hooks_and_reprofile_are_wired_without_changing_neutral_behavior() -> Result<(), EngineError> {
    let profile = presets::violin();
    let controls = Controls::DEFAULT;
    let frames = 9_600usize;
    let (mut plain, plain_output) = render_note(profile.clone(), 48_000.0, 69, frames)?;
    let mut hooked =
        StringsEngine::with_hooks(profile.clone(), 48_000.0, Box::new(ForceHook { prep: PrepState::ZERO }))?;
    hooked.note_on(69, 0.85);
    let mut hooked_output = vec![0.0f32; frames];
    hooked.process_block(&mut hooked_output, &controls);
    assert!(hooked_output.iter().all(|sample| sample.is_finite()));
    assert!(rms(&plain_output) > 1.0e-5 && rms(&hooked_output) > 1.0e-5);
    assert!((rms(&plain_output) - rms(&hooked_output)).abs() > 1.0e-4, "hook did not affect render");

    plain.reprofile(&presets::viola())?;
    assert_eq!(plain.profile().id, "viola");
    plain.reset();
    plain.note_on(60, 0.8);
    let mut viola_output = vec![0.0f32; 4_800];
    plain.process_block(&mut viola_output, &controls);
    assert!(viola_output.iter().all(|sample| sample.is_finite()));

    let mut malformed = presets::violin();
    malformed.performance.bow_force_scale = f64::NAN;
    assert!(matches!(StringsEngine::new(malformed, 48_000.0), Err(EngineError::Profile(_))));
    Ok(())
}

#[test]
fn engine_render_is_deterministic_after_reset() -> Result<(), EngineError> {
    fn render(engine: &mut StringsEngine) -> Vec<f32> {
        engine.reset();
        engine.note_on(69, 0.8);
        let controls = Controls::DEFAULT;
        let mut first = vec![0.0f32; 4_000];
        engine.process_block(&mut first, &controls);
        engine.note_on(62, 0.7);
        let mut second = vec![0.0f32; 4_000];
        engine.process_block(&mut second, &controls);
        engine.note_off(69);
        let mut third = vec![0.0f32; 4_000];
        engine.process_block(&mut third, &controls);
        [first, second, third].concat()
    }

    let mut engine = StringsEngine::new(presets::violin(), 48_000.0)?;
    let first = render(&mut engine);
    let second = render(&mut engine);
    assert_eq!(first.len(), second.len());
    assert!(first.iter().zip(second.iter()).all(|(a, b)| a.to_bits() == b.to_bits()));
    assert!(rms(&first) > 1.0e-4);
    Ok(())
}
