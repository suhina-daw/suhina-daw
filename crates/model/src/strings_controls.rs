// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The bowed-string devices' articulation and harmonic choices as they were before their compact
//! controls (`docs/spec/violin.md` and its siblings), moved onto the compact choices. The old
//! articulation choice was Auto, Detache, Martele, Spiccato, Tremolo, Retake; the old harmonic
//! choice was Off or six natural/artificial intervals. Their old values and lanes map through the
//! choice they played so a saved project or preset sounds as it did.

use crate::{Device, DeviceKind};

/// The built-in bowed-string device ids.
pub const STRING_DEVICES: [&str; 4] = ["violin", "viola", "cello", "double-bass"];

/// Whether `device` is one of the built-in bowed-string devices.
pub fn is_string_device(device: &str) -> bool {
    STRING_DEVICES.contains(&device)
}

/// The old and new control ids whose encoding changed.
fn is_changed_control(param: &str) -> bool {
    matches!(param, "articulation" | "harmonic")
}

/// The range a bowed-string control had before the compact controls.
pub fn string_legacy_range(param: &str) -> Option<(f64, f64)> {
    match param {
        "articulation" => Some((0.0, 5.0)),
        "harmonic" => Some((0.0, 6.0)),
        _ => None,
    }
}

/// The old choice index a stored value played: clamped to the old range and rounded, as a choice
/// parameter's value is kept.
fn legacy_choice(value: f64, max: f64) -> i32 {
    if value.is_finite() { value.clamp(0.0, max).round() as i32 } else { 0 }
}

/// The compact-control value for an old bowed-string value, by parameter id. `None` for another
/// parameter or another device.
pub fn string_legacy_value(device: &str, param: &str, value: f64) -> Option<f64> {
    if !is_string_device(device) {
        return None;
    }
    match param {
        "articulation" => Some(match legacy_choice(value, 5.0) {
            2 => 1.0,
            3 => 2.0,
            4 => 3.0,
            _ => 0.0,
        }),
        "harmonic" => Some(if legacy_choice(value, 6.0) == 0 { 0.0 } else { 1.0 }),
        _ => None,
    }
}

/// The old host-facing plain value for a compact-control value, so an exported plug-in keeps its
/// existing normalized parameter mapping. `None` for another parameter or device.
pub fn string_host_legacy_value(device: &str, param: &str, value: f64) -> Option<f64> {
    if !is_string_device(device) {
        return None;
    }
    match param {
        "articulation" => {
            let current = if value.is_finite() { value.clamp(0.0, 3.0).round() as usize } else { 0 };
            Some([0.0, 2.0, 3.0, 4.0][current.min(3)])
        }
        "harmonic" => Some(if value.is_finite() && value.round() != 0.0 { 1.0 } else { 0.0 }),
        _ => None,
    }
}

/// Moves a bowed-string device's saved values and automation lanes from the old articulation and
/// harmonic choices to the compact controls, so each saved value and lane point plays as it did.
pub fn string_device_legacy_controls(device: &mut Device) {
    let DeviceKind::Builtin(id) = &device.kind else { return };
    if !is_string_device(id) {
        return;
    }
    for param in &mut device.params {
        if let Some(value) = string_legacy_value(id, &param.id, param.value) {
            param.value = value;
        }
    }
    for lane in &mut device.automation {
        if !is_changed_control(&lane.param) {
            continue;
        }
        for point in &mut lane.points {
            if let Some(value) = string_legacy_value(id, &lane.param, point.value) {
                point.value = value;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_articulation_and_harmonic_values_map_through_what_they_played() {
        let articulation: Vec<f64> =
            (0..=5).map(|old| string_legacy_value("violin", "articulation", f64::from(old)).unwrap()).collect();
        assert_eq!(articulation, [0.0, 0.0, 1.0, 2.0, 3.0, 0.0]);
        let harmonic: Vec<f64> =
            (0..=6).map(|old| string_legacy_value("viola", "harmonic", f64::from(old)).unwrap()).collect();
        assert_eq!(harmonic, [0.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0]);
        assert_eq!(string_legacy_value("violin", "articulation", 2.5), Some(2.0), "the old choice rounding");
        assert_eq!(string_legacy_value("violin", "volume", 0.0), None);
        assert_eq!(string_legacy_value("other", "articulation", 2.0), None);
    }

    #[test]
    fn host_legacy_values_keep_the_old_choice_anchors() {
        let articulation: Vec<f64> =
            (0..=3).map(|new| string_host_legacy_value("cello", "articulation", f64::from(new)).unwrap()).collect();
        assert_eq!(articulation, [0.0, 2.0, 3.0, 4.0]);
        assert_eq!(string_host_legacy_value("double-bass", "harmonic", 0.0), Some(0.0));
        assert_eq!(string_host_legacy_value("double-bass", "harmonic", 1.0), Some(1.0));
        assert_eq!(string_legacy_range("articulation"), Some((0.0, 5.0)));
        assert_eq!(string_legacy_range("harmonic"), Some((0.0, 6.0)));
        assert_eq!(string_legacy_range("volume"), None);
    }
}
