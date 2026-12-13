// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The built-in EQ's values as they were before its 24 band slots, moved onto the slots
//! (docs/spec/eq.md › Projects saved with two curves). The EQ had eight bands in two curves, A
//! (`a1…a8`) and B (`b1…b8`), and a global Mode: Stereo ran curve A on both sides, Left/Right ran
//! A on the left and B on the right, Mid/Side A on the mid and B on the side. Now every band has
//! its own placement: curve A stays bands 1–8, curve B becomes bands 9–16, and the Mode becomes
//! the placements of those sixteen bands, so the EQ sounds as it did.

use crate::{AutomationLane, Device, DeviceKind, DeviceParam};

/// The id a two-curve EQ's parameter has now: `b<n><Field>` is band 8 + n; any other id is kept.
pub fn eq_slot_id(id: &str) -> Option<String> {
    let rest = id.strip_prefix('b')?;
    let digits = rest.chars().take_while(char::is_ascii_digit).count();
    let band: usize = rest.get(..digits)?.parse().ok()?;
    let field = rest.get(digits..)?;
    ((1..=8).contains(&band) && ["On", "Type", "Frequency", "Gain", "Q", "Slope"].contains(&field))
        .then(|| format!("a{}{field}", band + 8))
}

/// Moves a two-curve EQ's values onto the band slots: curve B's to bands 9–16, and the Mode, which
/// it removes, to the bands' placements (Left/Right: 1–8 Left, 9–16 Right; Mid/Side: 1–8 Mid,
/// 9–16 Side) with bands 9–16 in use. Values already in the slots' ids are left as they are, so
/// it does nothing to an EQ saved with slots.
pub fn eq_two_curves_to_slots(params: &mut Vec<DeviceParam>) {
    let mode = params.iter().find(|p| p.id == "mode").map(|p| p.value.round());
    params.retain(|p| p.id != "mode");
    for param in params.iter_mut() {
        if let Some(id) = eq_slot_id(&param.id) {
            param.id = id;
        }
    }
    let places = match mode.map(|m| m as i64) {
        Some(1) => Some((1.0, 2.0)),
        Some(2) => Some((3.0, 4.0)),
        _ => None,
    };

    if let Some((first, second)) = places {
        let mut set = |id: String, value: f64| match params.iter_mut().find(|p| p.id == id) {
            Some(param) => param.value = value,
            None => params.push(DeviceParam::new(id, value)),
        };
        for band in 1..=8 {
            set(format!("a{band}Place"), first);
            set(format!("a{}Place", band + 8), second);
            set(format!("a{}InUse", band + 8), 1.0);
        }
    }
}

/// The placements of bands 1–8 and 9–16, and whether 9–16 are in use, for a Mode value.
fn placements(mode: f64) -> (f64, f64, f64) {
    match mode.round() as i64 {
        1 => (1.0, 2.0, 1.0),
        2 => (3.0, 4.0, 1.0),
        _ => (0.0, 0.0, 0.0),
    }
}

/// A lane of the Mode as the lanes of the placements and In Use flags it sets: the same points at
/// the same beats, each value the placement (or flag) that Mode value gives, so the routing changes
/// at the times it did. The lanes are stepped as the Mode's choice was.
fn mode_lanes(lane: &AutomationLane) -> Vec<AutomationLane> {
    let mapped = |param: String, pick: fn((f64, f64, f64)) -> f64| {
        let mut points = lane.points.clone();
        for point in points.iter_mut() {
            point.value = pick(placements(point.value));
        }
        AutomationLane { param, points, enabled: lane.enabled }
    };
    let mut lanes = Vec::with_capacity(24);
    for band in 1..=8 {
        lanes.push(mapped(format!("a{band}Place"), |p| p.0));
        lanes.push(mapped(format!("a{}Place", band + 8), |p| p.1));
        lanes.push(mapped(format!("a{}InUse", band + 8), |p| p.2));
    }
    lanes
}

/// The built-in EQ's passing state: the band heard alone, its level and what it plays. Only
/// `device.audition` sets them, while a band is held; a project or a preset never holds them.
pub const EQ_PASSING: [&str; 3] = ["audition", "auditionLevel", "auditionKind"];

/// Drops [`EQ_PASSING`]'s values and lanes from `device`, when it is the built-in EQ: a file
/// written by hand or by another program that holds one would keep a band heard alone for good.
pub fn eq_drop_passing(device: &mut Device) {
    if device.kind != DeviceKind::Builtin("eq".into()) {
        return;
    }
    device.params.retain(|p| !EQ_PASSING.contains(&p.id.as_str()));
    device.automation.retain(|lane| !EQ_PASSING.contains(&lane.param.as_str()));
}

/// [`eq_two_curves_to_slots`] for a device, when it is the built-in EQ and saved with two
/// curves: its values, and its automation lanes' parameters with them. A lane of the Mode becomes
/// lanes of the placements and In Use flags that give the same routing at the same times.
pub fn eq_device_to_slots(device: &mut Device) {
    if device.kind != DeviceKind::Builtin("eq".into()) {
        return;
    }
    let legacy = |id: &str| id == "mode" || eq_slot_id(id).is_some();
    if !device.params.iter().any(|p| legacy(&p.id)) && !device.automation.iter().any(|l| legacy(&l.param)) {
        return;
    }
    eq_two_curves_to_slots(&mut device.params);
    let from_mode: Vec<AutomationLane> =
        device.automation.iter().filter(|lane| lane.param == "mode").flat_map(mode_lanes).collect();
    device.automation.retain(|lane| lane.param != "mode");
    // A lane the project already has for one of these parameters is kept as it is.
    for lane in from_mode {
        if !device.automation.iter().any(|kept| kept.param == lane.param) {
            device.automation.push(lane);
        }
    }
    for lane in &mut device.automation {
        if let Some(id) = eq_slot_id(&lane.param) {
            lane.param = id;
        }
    }
}

/// A band type of an EQ saved before the cut slopes (project version 18 and older, preset
/// version 1, and the imported EQ's own order): Low Cut 48, Low Cut 12, Low Shelf, Bell, Notch,
/// High Shelf, High Cut 12, High Cut 48, Tilt Shelf, Flat Tilt. Gives the type it is now (Low Cut,
/// Low Shelf, Bell, Notch, High Shelf, High Cut, Tilt Shelf, Flat Tilt) and, for a cut, its Slope
/// (1 is 12 dB/octave, 6 is 48), so the band sounds as it did (docs/spec/eq.md › Projects saved
/// before the cut slopes). A value it does not know is a bell, as the device read one.
pub fn eq_legacy_type(old: f64) -> (f64, Option<f64>) {
    match old.round() as i64 {
        0 => (0.0, Some(6.0)),
        1 => (0.0, Some(1.0)),
        2 => (1.0, None),
        4 => (3.0, None),
        5 => (4.0, None),
        6 => (5.0, Some(1.0)),
        7 => (5.0, Some(6.0)),
        8 => (6.0, None),
        9 => (7.0, None),
        _ => (2.0, None),
    }
}

/// Whether band `band` (from 1) of an EQ is a cut by default: bands 8, 9 and 16, 12 dB cuts, which
/// a project leaves out as defaults.
fn cut_by_default(band: usize) -> bool {
    matches!(band, 8 | 9 | 16)
}

/// The band of an EQ parameter id `a<n><field>`, when it is that field.
fn band_of(id: &str, field: &str) -> Option<usize> {
    let digits = id.strip_prefix('a')?.strip_suffix(field)?;
    digits.parse().ok().filter(|band| (1..=24).contains(band))
}

/// [`eq_legacy_type`] for a whole EQ's values, by id: each band's Type moves to the type it is
/// now, and a cut's steepness to its Slope. For a project of version 18 or older, a preset of
/// version 1 and an import.
pub fn eq_legacy_types(params: &mut Vec<DeviceParam>) {
    let mut slopes = Vec::new();
    for param in params.iter_mut() {
        if let Some(band) = band_of(&param.id, "Type") {
            let (kind, slope) = eq_legacy_type(param.value);
            param.value = kind;
            if let Some(slope) = slope {
                slopes.push((format!("a{band}Slope"), slope));
            }
        }
    }
    for (id, slope) in slopes {
        match params.iter_mut().find(|p| p.id == id) {
            Some(param) => param.value = slope,
            None => params.push(DeviceParam::new(id, slope)),
        }
    }
}

/// [`eq_legacy_types`] for a device saved in a project of version 18 or older, when it is the
/// built-in EQ: its values, and its lanes of the bands' types with them. A lane's points take the
/// types they are now; where its cuts are steeper or gentler than the band's Slope, the Slope
/// follows them: set to theirs when they are all one steepness and the band is no cut by itself,
/// else by a lane of the Slope with the same points, so every point sounds as it did.
pub fn eq_device_legacy_types(device: &mut Device) {
    if device.kind != DeviceKind::Builtin("eq".into()) {
        return;
    }
    eq_legacy_types(&mut device.params);
    let mut slope_lanes = Vec::new();
    for lane in &mut device.automation {
        let Some(band) = band_of(&lane.param, "Type") else { continue };
        let mut cut_slopes = Vec::new();
        for point in lane.points.iter_mut() {
            let (kind, slope) = eq_legacy_type(point.value);
            point.value = kind;
            cut_slopes.push(slope);
        }
        if cut_slopes.iter().all(Option::is_none) {
            continue;
        }
        let slope_id = format!("a{band}Slope");
        let set_slope = device.params.iter().find(|p| p.id == slope_id).map_or(1.0, |p| p.value);
        let set_type = device.params.iter().find(|p| p.id == format!("a{band}Type")).map(|p| p.value);
        let set_is_cut = set_type.map_or(cut_by_default(band), |kind| kind == 0.0 || kind == 5.0);
        let first = cut_slopes.iter().flatten().next().copied().unwrap_or(set_slope);
        let uniform = cut_slopes.iter().flatten().all(|slope| *slope == first);
        if uniform && first == set_slope {
            continue;
        }
        if uniform && !set_is_cut {
            match device.params.iter_mut().find(|p| p.id == slope_id) {
                Some(param) => param.value = first,
                None => device.params.push(DeviceParam::new(slope_id, first)),
            }
            continue;
        }
        let mut points = lane.points.clone();
        for (point, slope) in points.iter_mut().zip(&cut_slopes) {
            point.value = slope.unwrap_or(set_slope);
        }
        slope_lanes.push(AutomationLane { param: slope_id, points, enabled: lane.enabled });
    }
    for lane in slope_lanes {
        if !device.automation.iter().any(|kept| kept.param == lane.param) {
            device.automation.push(lane);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The types of an EQ saved before the slopes take their places now, a cut its steepness
    /// with it (docs/spec/eq.md › Projects saved before the cut slopes).
    #[test]
    fn a_legacy_type_is_its_type_now_and_a_cut_its_slope() {
        assert_eq!(eq_legacy_type(0.0), (0.0, Some(6.0)), "Low Cut 48");
        assert_eq!(eq_legacy_type(1.0), (0.0, Some(1.0)), "Low Cut 12");
        assert_eq!(eq_legacy_type(3.0), (2.0, None), "Bell");
        assert_eq!(eq_legacy_type(6.0), (5.0, Some(1.0)), "High Cut 12");
        assert_eq!(eq_legacy_type(7.0), (5.0, Some(6.0)), "High Cut 48");
        assert_eq!(eq_legacy_type(9.0), (7.0, None), "Flat Tilt");
        let mut params =
            vec![DeviceParam::new("a1Type", 0.0), DeviceParam::new("a12Type", 5.0), DeviceParam::new("a1Gain", 3.0)];
        eq_legacy_types(&mut params);
        assert_eq!(value(&params, "a1Type"), Some(0.0));
        assert_eq!(value(&params, "a1Slope"), Some(6.0));
        assert_eq!(value(&params, "a12Type"), Some(4.0));
        assert_eq!(value(&params, "a12Slope"), None, "a shelf has no slope to keep");
        assert_eq!(value(&params, "a1Gain"), Some(3.0));
    }

    /// A lane of an old EQ's type: its points take the types they are now, and where its cuts'
    /// steepness differs from the band's, a Slope (or a lane of it) follows them.
    #[test]
    fn a_legacy_type_lane_brings_its_slopes() {
        let lane = |values: &[f64]| {
            let mut lane = AutomationLane::new("a3Type");
            for (i, v) in values.iter().enumerate() {
                lane.insert(crate::AutomationPoint::new(i as f64 * 4.0, *v));
            }
            lane
        };
        let eq = |params: Vec<DeviceParam>, lanes: Vec<AutomationLane>| {
            let mut device = Device::new("EQ", DeviceKind::Builtin("eq".into()));
            device.params = params;
            device.automation = lanes;
            eq_device_legacy_types(&mut device);
            device
        };
        // A bell that a lane makes a 48 dB low cut: the band's Slope becomes 48.
        let device = eq(vec![DeviceParam::new("a3Type", 3.0)], vec![lane(&[3.0, 0.0])]);
        assert_eq!(value(&device.params, "a3Type"), Some(2.0));
        assert_eq!(value(&device.params, "a3Slope"), Some(6.0));
        let points: Vec<f64> = device.automation[0].points.iter().map(|p| p.value).collect();
        assert_eq!(points, [2.0, 0.0]);
        assert_eq!(device.automation.len(), 1, "no Slope lane is needed");
        // A lane moving between a 12 and a 48 dB cut: a lane of the Slope beside it.
        let device = eq(vec![], vec![lane(&[1.0, 0.0, 3.0])]);
        let slope = device
            .automation
            .iter()
            .find(|l| l.param == "a3Slope")
            .map(|l| l.points.iter().map(|p| p.value).collect::<Vec<_>>());
        assert_eq!(slope, Some(vec![1.0, 6.0, 1.0]));
        // Another device is left as it is.
        let mut other = Device::new("Utility", DeviceKind::Builtin("utility".into()));
        other.params = vec![DeviceParam::new("a3Type", 0.0)];
        eq_device_legacy_types(&mut other);
        assert_eq!(value(&other.params, "a3Type"), Some(0.0));
    }

    fn value(params: &[DeviceParam], id: &str) -> Option<f64> {
        params.iter().find(|p| p.id == id).map(|p| p.value)
    }

    #[test]
    fn curve_b_lands_on_bands_9_to_16() {
        assert_eq!(eq_slot_id("b1Frequency").as_deref(), Some("a9Frequency"));
        assert_eq!(eq_slot_id("b8Q").as_deref(), Some("a16Q"));
        assert_eq!(eq_slot_id("a3Gain"), None);
        assert_eq!(eq_slot_id("b9Gain"), None);
        assert_eq!(eq_slot_id("b1InUse"), None);
        assert_eq!(eq_slot_id("balance"), None);
    }

    #[test]
    fn the_mode_becomes_the_placements() {
        for (mode, first, second) in [(1.0, 1.0, 2.0), (2.0, 3.0, 4.0)] {
            let mut params =
                vec![DeviceParam::new("mode", mode), DeviceParam::new("a3Gain", 6.0), DeviceParam::new("b4Gain", -3.0)];
            eq_two_curves_to_slots(&mut params);
            assert_eq!(value(&params, "mode"), None);
            assert_eq!(value(&params, "a3Gain"), Some(6.0));
            assert_eq!(value(&params, "a12Gain"), Some(-3.0));
            for band in 1..=8 {
                assert_eq!(value(&params, &format!("a{band}Place")), Some(first));
                assert_eq!(value(&params, &format!("a{}Place", band + 8)), Some(second));
                assert_eq!(value(&params, &format!("a{}InUse", band + 8)), Some(1.0));
            }
        }
        // Stereo used curve A only: curve B's values move but its bands stay unused.
        let mut params = vec![DeviceParam::new("mode", 0.0), DeviceParam::new("b1On", 1.0)];
        eq_two_curves_to_slots(&mut params);
        assert_eq!(params, vec![DeviceParam::new("a9On", 1.0)]);
    }

    #[test]
    fn a_mode_lane_becomes_the_placements_lanes() {
        let mut device = Device::new("EQ", DeviceKind::Builtin("eq".into()));
        device.params = vec![DeviceParam::new("mode", 0.0)];
        let mut points = crate::IdList::default();
        for (beat, value) in [(0.0, 0.0), (4.0, 1.0), (8.0, 2.0)] {
            points.push(crate::AutomationPoint { beat, value, curve: Default::default() });
        }
        device.automation = vec![crate::AutomationLane { param: "mode".into(), points, enabled: true }];
        eq_device_to_slots(&mut device);
        assert!(device.automation.iter().all(|l| l.param != "mode"));
        assert_eq!(device.automation.len(), 24, "8 placements, 8 placements and 8 In Use flags");
        let values = |param: &str| -> Vec<(f64, f64)> {
            let lane = device.automation.iter().find(|l| l.param == param).unwrap();
            lane.points.entries().map(|(_, p)| (p.beat, p.value)).collect()
        };
        assert_eq!(values("a1Place"), [(0.0, 0.0), (4.0, 1.0), (8.0, 3.0)], "Stereo, Left, Mid");
        assert_eq!(values("a16Place"), [(0.0, 0.0), (4.0, 2.0), (8.0, 4.0)], "unused, Right, Side");
        assert_eq!(values("a9InUse"), [(0.0, 0.0), (4.0, 1.0), (8.0, 1.0)], "curve B joins from Left/Right");
    }

    #[test]
    fn a_devices_automation_moves_with_its_values() {
        let mut device = Device::new("EQ", DeviceKind::Builtin("eq".into()));
        device.params = vec![DeviceParam::new("mode", 2.0)];
        let lane =
            |param: &str| crate::AutomationLane { param: param.into(), points: Default::default(), enabled: true };
        device.automation = vec![lane("b2Frequency"), lane("a1Gain")];
        eq_device_to_slots(&mut device);
        let lanes: Vec<_> = device.automation.iter().map(|l| l.param.as_str()).collect();
        assert_eq!(lanes, ["a10Frequency", "a1Gain"]);
        assert_eq!(value(&device.params, "a9InUse"), Some(1.0));
        // Another device's ids are not touched.
        let mut other = Device::new("Utility", DeviceKind::Builtin("utility".into()));
        other.params = vec![DeviceParam::new("mode", 1.0)];
        eq_device_to_slots(&mut other);
        assert_eq!(other.params, vec![DeviceParam::new("mode", 1.0)]);
    }
}
