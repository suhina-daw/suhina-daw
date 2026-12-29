// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Matching a project's plug-in devices with the installed plug-ins in the catalog, and what
//! a plug-in's scan says it is.

use super::*;

/// The installed plug-in for `device` and whether it is an instrument; `None` when nothing
/// installed stands for it (or it is not a plug-in).
pub(super) fn find<'a>(catalog: &'a Catalog, device: &Device) -> Option<(suhina_plugins::matching::Match<'a>, bool)> {
    let (found, _) = crate::plugins::device_plugin(catalog, device)?;
    let instrument = is_instrument(found.plugin);
    Some((found, instrument))
}

/// Identify the missing build even when only its sibling is installed.
pub(super) fn missing_name(device: &Device) -> String {
    match device.kind {
        DeviceKind::Vst2 { inputs: Some(suhina_model::Vst2Inputs::Mono), .. } => format!("{} (Mono)", device.name),
        DeviceKind::Vst2 { inputs: Some(suhina_model::Vst2Inputs::Stereo), .. } => format!("{} (Stereo)", device.name),
        _ => device.name.clone(),
    }
}

/// Whether the plug-in plays notes, from the features its scan found (CLAP `instrument`, VST3
/// subcategories such as `Instrument|Synth`).
pub fn is_instrument(plugin: &PluginInfo) -> bool {
    plugin.is_instrument()
}

/// Suhina's group for the plug-in, from the format's own sub-categories, as the browser's
/// group-by-type view shows it ([the plug-in browsing spec](../docs/spec/plugin-browsing.md)):
/// `None` is the type's **Other**. The first of the spec's tables that matches wins, so a
/// VST3's `Fx|Dynamics|Compressor` is Dynamics, not one group per word.
pub fn plugin_group(plugin: &PluginInfo) -> Option<&'static str> {
    // The words one format or the other uses for each group, lower-cased, whole words.
    const GROUPS: [(&str, &[&str]); 12] = [
        ("Synth", &["synth", "synthesizer"]),
        ("Sampler", &["sampler"]),
        ("Drums", &["drum", "drum-machine"]),
        ("Reverb", &["reverb"]),
        ("Delay", &["delay"]),
        ("EQ", &["eq"]),
        ("Filter", &["filter"]),
        ("Dynamics", &["dynamics", "compressor", "limiter", "gate"]),
        ("Distortion", &["distortion", "saturation"]),
        ("Modulation", &["modulator", "chorus", "flanger", "phaser", "tremolo", "vibrato"]),
        ("Analyzer", &["analyzer"]),
        ("Utility", &["utility", "spatial"]),
    ];
    // The features arrive as separate words already (a VST3's sub-categories are split on
    // their `|` in the scan, a CLAP's features are one word each); they are matched whole,
    // case-insensitively. The type words ("Fx", "Instrument", "audio-effect") name no group.
    let features: Vec<String> = plugin.features.iter().map(|f| f.to_ascii_lowercase()).collect();
    GROUPS.iter().find_map(|(group, words)| features.iter().any(|f| words.contains(&f.as_str())).then_some(*group))
}

/// The device kind a project stores for the installed plug-in `plugin`.
pub fn device_kind(plugin: &PluginInfo) -> DeviceKind {
    match plugin.format() {
        "vst3" => DeviceKind::Vst3 { id: plugin.id.clone() },
        "vst2" => DeviceKind::Vst2 {
            id: u32::from_str_radix(&plugin.id, 16).unwrap_or(0),
            inputs: match plugin.build_inputs() {
                Some(1) => Some(suhina_model::Vst2Inputs::Mono),
                Some(2) => Some(suhina_model::Vst2Inputs::Stereo),
                _ => None,
            },
        },
        "au" if plugin.id.starts_with("au3:") => DeviceKind::Au3 { id: plugin.id.clone() },
        "au" => DeviceKind::Au { id: plugin.id.clone() },
        _ => DeviceKind::Clap { id: plugin.id.clone() },
    }
}

#[cfg(test)]
mod group_tests {
    use super::*;

    fn plugin(features: &[&str]) -> PluginInfo {
        PluginInfo {
            path: PathBuf::from("/vst3/Thing.vst3"),
            id: "00000000000000000000000000000000".into(),
            name: "Thing".into(),
            vendor: "Maker".into(),
            version: "1".into(),
            features: features.iter().map(|f| (*f).into()).collect(),
            replaces: Vec::new(),
            ara: false,
        }
    }

    #[test]
    fn a_plugins_group_comes_from_its_formats_categories() {
        // A VST3's sub-categories, as the scan splits them; the first group in the table wins.
        assert_eq!(plugin_group(&plugin(&["Fx", "Dynamics", "Compressor"])), Some("Dynamics"));
        assert_eq!(plugin_group(&plugin(&["Instrument", "Synth"])), Some("Synth"));
        // Case-insensitive, whole words: "Spectrum" is no group, so Other.
        assert_eq!(plugin_group(&plugin(&["Fx", "Spectrum"])), None);
        assert_eq!(plugin_group(&plugin(&["ANALYZER"])), Some("Analyzer"));
        // A CLAP's features.
        assert_eq!(plugin_group(&plugin(&["audio-effect", "reverb"])), Some("Reverb"));
        assert_eq!(plugin_group(&plugin(&["instrument", "synthesizer"])), Some("Synth"));
        assert_eq!(plugin_group(&plugin(&["instrument", "drum-machine"])), Some("Drums"));
        // The type words name no group; a plug-in with none is Other.
        assert_eq!(plugin_group(&plugin(&["audio-effect"])), None);
        assert_eq!(plugin_group(&plugin(&["Instrument", "External"])), None);
        assert_eq!(plugin_group(&plugin(&[])), None);
    }
}

/// Imported parameter indices cannot be sent to a replacement in another plug-in format.
/// A saved state being compatible does not establish a parameter-id mapping.
pub(super) fn parameter_identity_matches(device: &Device, installed: &PluginInfo) -> bool {
    !device.extensions.0.iter().any(|e| e.format == "flp" && e.key == "wrapper") || same_plugin(device, installed)
}

/// Whether `installed` is the very plug-in `device` names, not one standing in for it.
fn same_plugin(device: &Device, installed: &PluginInfo) -> bool {
    match &device.kind {
        DeviceKind::Vst2 { id, .. } => {
            installed.format() == "vst2" && u32::from_str_radix(&installed.id, 16).ok() == Some(*id)
        }
        DeviceKind::Vst3 { id } => installed.format() == "vst3" && installed.id.eq_ignore_ascii_case(id),
        DeviceKind::Au { id } => installed.format() == "au" && installed.id.eq_ignore_ascii_case(id),
        DeviceKind::Au3 { id } => installed.format() == "au" && installed.id.eq_ignore_ascii_case(id),
        _ => true,
    }
}

/// The shortest name taken as one cut off: a VST2 plug-in's parameter names may stop after eight
/// characters.
const CUT_NAME: usize = 8;

/// A parameter an import gave a lane for: its id and name in the plug-in the file named, and the
/// [`suhina_model::AutomationLane::fingerprint`] of the lane imported, `None` when the project
/// kept none (one saved before the mark was kept), which stands for any lane of the parameter.
pub(super) type ImportedParam = (u32, String, Option<u64>);

/// The parameters an import gave `device` lanes for, by the id and the name its own plug-in has
/// for them (extension `als` `ParameterIds`, a line of id, tab, name and, after another tab, the
/// imported lane's mark in hex for each), when `installed` is another plug-in standing in for it;
/// empty when it is the same one. An import makes lanes for at most
/// [`MAX_PARAMS`](suhina_plugins::protocol::MAX_PARAMS), but a project may have more (one saved
/// before that limit): those past it are not read, and [`suhina_engine::EVERY_LANE`] after the
/// others has all of the device's lanes wait, since one not checked could play unchecked.
pub(super) fn imported_parameters(device: &Device, installed: &PluginInfo) -> Vec<ImportedParam> {
    if same_plugin(device, installed) {
        return Vec::new();
    }
    parameter_ids(device)
}

/// The bytes of `device`'s `als` `ParameterIds` extension, empty when it has none.
pub(super) fn parameter_ids_bytes(device: &Device) -> &[u8] {
    device.extensions.0.iter().find(|e| e.format == "als" && e.key == "ParameterIds").map_or(&[], |e| e.data.as_slice())
}

/// The parameters in `device`'s `als` `ParameterIds` extension, whether or not another plug-in
/// stands in for it, with the same bound on what is read as [`imported_parameters`].
pub(super) fn parameter_ids(device: &Device) -> Vec<ImportedParam> {
    let Some(list) = device.extensions.0.iter().find(|e| e.format == "als" && e.key == "ParameterIds") else {
        return Vec::new();
    };
    let text = String::from_utf8_lossy(&list.data);
    let mut lines = text.lines().filter_map(|line| {
        let (id, rest) = line.split_once('\t')?;
        // A mark that cannot be read is none: the lane waits whatever its points.
        let (name, mark) = match rest.split_once('\t') {
            Some((name, mark)) => (name, u64::from_str_radix(mark.trim(), 16).ok()),
            None => (rest, None),
        };
        Some((id.parse().ok()?, name.to_string(), mark))
    });
    let mut imported: Vec<ImportedParam> = lines.by_ref().take(suhina_plugins::protocol::MAX_PARAMS).collect();
    if lines.next().is_some() {
        let (id, mark) = suhina_engine::EVERY_LANE;
        imported.push((id, String::new(), mark));
    }
    imported
}

/// Moves the lanes of `device` with `shift`, and renews the mark in its `als` `ParameterIds`
/// extension of every lane that was still the imported one before the move: inserting time
/// (`range.insertTime`) shifts the points of whole lanes without editing them, so their mark
/// must follow or the lane would play on a stand-in's unmatched parameter (#1810). A lane whose
/// points did not match its mark before the move (drawn or edited in Suhina) keeps the old mark,
/// so it still plays; a legacy line without a mark still holds any lane of its parameter.
pub(crate) fn renew_marks_after_shift(
    device: &mut Device,
    shift: &mut impl FnMut(&mut Vec<suhina_model::AutomationLane>),
) {
    let Some(extension) = device.extensions.0.iter().position(|e| e.format == "als" && e.key == "ParameterIds") else {
        shift(&mut device.automation);
        return;
    };
    let data = device.extensions.0[extension].data.clone();
    let Ok(text) = std::str::from_utf8(&data) else {
        shift(&mut device.automation);
        return;
    };
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let mut lanes: HashMap<u32, Vec<(u64, usize)>> = HashMap::new();
    for (index, lane) in device.automation.iter().enumerate() {
        if let Some(id) = suhina_engine::param_id(&lane.param) {
            lanes.entry(id).or_default().push((lane.fingerprint(), index));
        }
    }
    // Which imported lane each marked line still matches before the shift, by line index.
    let mut matched: Vec<Option<(usize, u64)>> = vec![None; lines.len()];
    for (line_index, line) in lines.iter().enumerate() {
        let body = line.strip_suffix('\n').map_or(*line, |body| body.strip_suffix('\r').unwrap_or(body));
        let Some((id, rest)) = body.split_once('\t') else { continue };
        let Some((_, mark)) = rest.split_once('\t') else { continue };
        let (Ok(id), Ok(mark)) = (id.parse::<u32>(), u64::from_str_radix(mark.trim(), 16)) else { continue };
        let lane =
            lanes.get(&id).and_then(|lanes| lanes.iter().find(|(print, _)| *print == mark).map(|&(_, lane)| lane));
        matched[line_index] = lane.map(|lane| (lane, mark));
    }
    shift(&mut device.automation);
    let mut renewed = false;
    let mut out = String::with_capacity(text.len());
    for (line_index, line) in lines.iter().enumerate() {
        let Some((lane, old_mark)) = matched[line_index] else {
            out.push_str(line);
            continue;
        };
        let mark = device.automation.get(lane).map_or(old_mark, |lane| lane.fingerprint());
        if mark == old_mark {
            out.push_str(line);
            continue;
        }
        let (body, ending) = match line.strip_suffix('\n') {
            Some(before) => match before.strip_suffix('\r') {
                Some(body) => (body, "\r\n"),
                None => (before, "\n"),
            },
            None => (*line, ""),
        };
        let Some((id, rest)) = body.split_once('\t') else {
            out.push_str(line);
            continue;
        };
        let Some((name, _)) = rest.split_once('\t') else {
            out.push_str(line);
            continue;
        };
        out.push_str(id);
        out.push('\t');
        out.push_str(name);
        out.push('\t');
        out.push_str(&format!("{mark:016x}"));
        out.push_str(ending);
        renewed = true;
    }
    if renewed {
        device.extensions.0[extension].data = out.into_bytes();
    }
}

/// Those of the `imported` parameters that are not the same in the plug-in standing in, which
/// lists `listed`: a lane is played on it only when it has a parameter of that id and that name.
/// All of them when it listed none. A saved name of [`CUT_NAME`] characters or more, spaces and
/// punctuation counted, may be the start of the installed one.
pub(super) fn unmatched_parameters(
    imported: &[ImportedParam],
    listed: Option<&[suhina_plugins::ParamInfo]>,
) -> Vec<ImportedParam> {
    let plain = |name: &str| name.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect();
    let same = |saved: &str, installed: &str| {
        let cut = saved.chars().count() >= CUT_NAME;
        let (saved, installed): (String, String) = (plain(saved), plain(installed));
        !saved.is_empty() && (saved == installed || (cut && installed.starts_with(&saved)))
    };
    let mut names: std::collections::HashMap<u32, Vec<&str>> = std::collections::HashMap::new();
    for param in listed.unwrap_or_default() {
        names.entry(param.id).or_default().push(&param.name);
    }
    let known = |id: &u32, name: &str| names.get(id).is_some_and(|l| l.iter().any(|listed| same(name, listed)));
    imported.iter().filter(|(id, name, _)| !known(id, name)).cloned().collect()
}

/// The imported lanes the engine is not to play, from the `unmatched` parameters.
pub(super) fn held_lanes(unmatched: &[ImportedParam]) -> std::sync::Arc<[suhina_engine::HeldLane]> {
    unmatched.iter().map(|(id, _, mark)| (*id, *mark)).collect()
}

/// What is said about the `unmatched` parameters of `device` whose imported lanes are still among
/// its `lanes`, and so are not played; nothing about one drawn anew, edited or deleted since.
pub(super) fn unmatched_notice(
    device: &str,
    unmatched: &[ImportedParam],
    lanes: &[suhina_model::AutomationLane],
) -> Option<String> {
    let waits = held_lanes(unmatched);
    let held = suhina_engine::HeldBack::new(&waits);
    if waits.contains(&suhina_engine::EVERY_LANE) {
        return lanes.iter().any(|l| held.contains(l)).then(|| {
            format!(
                "{device}: none of its automation is played, because it has more imported parameters than can be checked with the installed version of the plug-in."
            )
        });
    }
    let waiting: std::collections::HashSet<u32> =
        lanes.iter().filter(|l| held.contains(l)).filter_map(|l| suhina_engine::param_id(&l.param)).collect();
    let names: Vec<&str> =
        unmatched.iter().filter(|(id, ..)| waiting.contains(id)).map(|(_, name, _)| name.as_str()).collect();
    (!names.is_empty()).then(|| {
        format!(
            "{device}: the imported automation of {} is not played, because the installed version of the plug-in has no such parameter.",
            names.join(", ")
        )
    })
}

#[cfg(test)]
mod identity_tests {
    use super::*;
    #[test]
    fn an_audio_unit_catalog_entry_makes_an_au_device() {
        let p = PluginInfo {
            path: PathBuf::from("au:aufx/lpas/appl"),
            id: "aufx/lpas/appl".into(),
            name: "AULowpass".into(),
            vendor: "Apple".into(),
            version: "1.0.0".into(),
            features: vec!["audio-effect".into()],
            replaces: Vec::new(),
            ara: false,
        };
        assert_eq!(device_kind(&p), DeviceKind::Au { id: "aufx/lpas/appl".into() });
    }

    #[test]
    fn an_au_v3_catalog_entry_makes_an_au_v3_device() {
        let p = PluginInfo {
            path: PathBuf::from("au3:aufx/tsu3/Suhn"),
            id: "au3:aufx/tsu3/Suhn".into(),
            name: "Test AUv3".into(),
            vendor: "Suhina".into(),
            version: "1.0.0".into(),
            features: vec!["audio-effect".into()],
            replaces: Vec::new(),
            ara: false,
        };
        assert_eq!(device_kind(&p), DeviceKind::Au3 { id: "au3:aufx/tsu3/Suhn".into() });
    }

    #[test]
    fn imported_indices_require_the_same_identity_and_format() {
        let mut d = Device::new("Synth", DeviceKind::Vst2 { id: 0x12345678, inputs: None });
        d.extensions.0.push(suhina_model::Extension { format: "flp".into(), key: "wrapper".into(), data: vec![] });
        // `test:vst2` is a VST2 on every platform; a `.dll` is one only on Windows.
        let mut p = PluginInfo {
            path: PathBuf::from("test:vst2"),
            id: "12345678".into(),
            name: "Synth".into(),
            vendor: String::new(),
            version: String::new(),
            features: vec![],
            replaces: vec![],
            ara: false,
        };
        assert!(parameter_identity_matches(&d, &p));
        p.path = PathBuf::from("/Synth.vst3");
        assert!(!parameter_identity_matches(&d, &p));
        d.extensions.0.clear();
        assert!(parameter_identity_matches(&d, &p));
    }

    fn listed(id: u32, name: &str) -> suhina_plugins::ParamInfo {
        suhina_plugins::ParamInfo {
            id,
            name: name.into(),
            group: String::new(),
            min: 0.0,
            max: 1.0,
            default: 0.0,
            value: 0.0,
            text: String::new(),
            steps: 0,
            list: false,
            automatable: true,
            read_only: false,
            hidden: false,
        }
    }

    /// An imported lane plays on a plug-in standing in only for the parameter it was made for: the
    /// same id and the same name, which a VST2 plug-in may have cut off.
    #[test]
    fn an_imported_lane_plays_on_a_stand_in_only_for_the_same_parameter() {
        let mut d = Device::new("Effect", DeviceKind::Vst2 { id: 0x12345678, inputs: None });
        let data = "1\tGain (Basic)\t00000000000000ff\n2\tPanorama l\n3\tMix\tzz\n4\tWidth\n5\t\nx\tbroken\nbroken"
            .as_bytes()
            .to_vec();
        d.extensions.0.push(suhina_model::Extension { format: "als".into(), key: "ParameterIds".into(), data });
        let mut p = PluginInfo {
            path: PathBuf::from("test:vst2"),
            id: "12345678".into(),
            name: "Effect".into(),
            vendor: String::new(),
            version: String::new(),
            features: vec![],
            replaces: vec![],
            ara: false,
        };
        assert!(imported_parameters(&d, &p).is_empty(), "the plug-in itself takes every lane");
        p.path = PathBuf::from("/Effect.vst3");
        let imported = imported_parameters(&d, &p);
        assert_eq!(imported.iter().map(|i| i.0).collect::<Vec<_>>(), [1, 2, 3, 4, 5]);
        // The mark of the lane imported, when there is one that can be read.
        assert_eq!(imported.iter().map(|i| i.2).collect::<Vec<_>>(), [Some(0xff), None, None, None, None]);
        assert_eq!(imported[0].1, "Gain (Basic)");
        let list = [
            listed(1, "Gain (basic)"),
            listed(2, "Panorama law (Basic)"),
            listed(3, "Mix lock"),
            listed(9, "Width"),
            listed(5, "Other"),
        ];
        let unmatched = unmatched_parameters(&imported, Some(&list));
        assert_eq!(unmatched.iter().map(|i| i.0).collect::<Vec<_>>(), [3, 4, 5]);
        let lanes = ["3", "4"].map(suhina_model::AutomationLane::new);
        assert_eq!(&held_lanes(&unmatched)[..], [(3, None), (4, None), (5, None)]);
        // A name cut off at eight characters counts its space and punctuation (#1841).
        let cut = vec![(6, "Pan. law".to_string(), None)];
        assert!(unmatched_parameters(&cut, Some(&[listed(6, "Pan. law (Basic)")])).is_empty());
        assert!(unmatched_notice("Effect", &unmatched, &lanes).is_some_and(|n| n.contains("Mix, Width")));
        // Only lanes that are there and wait are named.
        assert!(unmatched_notice("Effect", &unmatched, &lanes[..1]).is_some_and(|n| !n.contains("Width")));
        let edited = vec![(3, "Mix".to_string(), Some(lanes[0].fingerprint() ^ 1))];
        assert!(unmatched_notice("Effect", &edited, &lanes).is_none(), "an edited lane plays");
        assert_eq!(unmatched_parameters(&imported, None).len(), 5, "without a list nothing is known to match");
        assert!(unmatched_notice("Effect", &[], &lanes).is_none());
        d.extensions.0.clear();
        assert!(imported_parameters(&d, &p).is_empty());
    }
}

#[cfg(test)]
mod mark_shift_tests {
    use super::*;
    use suhina_model::{AutomationLane, AutomationPoint};

    fn lane(param: &str, points: &[(f64, f64)]) -> AutomationLane {
        AutomationLane {
            param: param.into(),
            points: points.iter().map(|&(beat, value)| AutomationPoint::new(beat, value)).collect::<Vec<_>>().into(),
            enabled: true,
        }
    }

    /// A lane whose points match its mark gets a new mark when a timeline edit shifts it; a
    /// drawn lane whose points never matched its mark keeps it, and a legacy line without a mark
    /// stays as it was. The new mark still holds the shifted imported lane on a stand-in (#1810).
    #[test]
    fn a_shifted_imported_lane_renews_its_mark_and_a_drawn_one_does_not() {
        let imported = lane("0", &[(0.0, 0.0), (4.0, 1.0)]);
        let old_mark = imported.fingerprint();
        let drawn = lane("1", &[(0.0, 0.5), (6.0, 0.5)]);
        let drawn_mark = drawn.fingerprint() ^ 0x55;
        let data = format!("0\tGain\t{old_mark:016x}\n1\tMix\t{drawn_mark:016x}\n2\tWidth\n");
        let mut device = Device::new("Effect", DeviceKind::Vst2 { id: 1, inputs: None });
        device.automation = vec![imported, drawn];
        device.extensions.0.push(suhina_model::Extension {
            format: "als".into(),
            key: "ParameterIds".into(),
            data: data.into_bytes(),
        });
        let mut shift = |lanes: &mut Vec<AutomationLane>| {
            for point in lanes.iter_mut().flat_map(|lane| &mut lane.points) {
                if point.beat >= 2.0 {
                    point.beat += 4.0;
                }
            }
        };
        renew_marks_after_shift(&mut device, &mut shift);
        let lines: Vec<&str> = std::str::from_utf8(&device.extensions.0[0].data).unwrap().lines().collect();
        let new_mark = device.automation[0].fingerprint();
        assert_ne!(new_mark, old_mark);
        assert_eq!(lines[0], format!("0\tGain\t{new_mark:016x}"));
        assert_eq!(lines[1], format!("1\tMix\t{drawn_mark:016x}"), "a drawn lane keeps the old mark");
        assert_eq!(lines[2], "2\tWidth", "a legacy line has no mark to renew");
        let imported = imported_parameters(
            &device,
            &PluginInfo {
                path: "test:vst3".into(),
                id: "x".into(),
                name: "Stand-in".into(),
                vendor: String::new(),
                version: String::new(),
                features: Vec::new(),
                replaces: Vec::new(),
                ara: false,
            },
        );
        let held = held_lanes(&imported);
        let held = suhina_engine::HeldBack::new(&held);
        assert!(held.contains(&device.automation[0]), "the shifted imported lane is still held");
        assert!(!held.contains(&device.automation[1]), "the drawn lane still plays");
    }
}

#[cfg(test)]
mod replacement_host_tests {
    use super::*;
    #[test]
    fn a_guessed_newer_version_cannot_join_the_originals_host_group() {
        use suhina_plugins::matching::{How, Match};
        let env = PluginEnv::new(Catalog::default(), PathBuf::from("host"));
        let plugin = PluginInfo {
            path: PathBuf::from("/Synth.vst3"),
            id: "0123456789ABCDEF0123456789ABCDEF".into(),
            name: "Synth 2".into(),
            vendor: "Suhina".into(),
            version: "2".into(),
            features: vec![],
            replaces: vec![],
            ara: false,
        };
        for how in [How::Same, How::Declared, How::Vst2Id, How::Itself, How::SameName] {
            assert_eq!(env.launch_group(&Match { plugin: &plugin, how }), (env.group)(&plugin));
        }
        assert!(env.launch_group(&Match { plugin: &plugin, how: How::NewerVersion }).is_none());
    }
}
