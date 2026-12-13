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

/// Whether the plug-in plays notes, from the features its scan found (CLAP `instrument`, VST3
/// subcategories such as `Instrument|Synth`).
pub fn is_instrument(plugin: &PluginInfo) -> bool {
    plugin.features.iter().any(|f| f.to_ascii_lowercase().contains("instrument"))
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
        "vst2" => DeviceKind::Vst2 { id: u32::from_str_radix(&plugin.id, 16).unwrap_or(0) },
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
        DeviceKind::Vst2 { id } => {
            installed.format() == "vst2" && u32::from_str_radix(&installed.id, 16).ok() == Some(*id)
        }
        DeviceKind::Vst3 { id } => installed.format() == "vst3" && installed.id.eq_ignore_ascii_case(id),
        DeviceKind::Au { id } => installed.format() == "au" && installed.id.eq_ignore_ascii_case(id),
        DeviceKind::Au3 { id } => installed.format() == "au" && installed.id.eq_ignore_ascii_case(id),
        _ => true,
    }
}

/// Most imported parameters read from a device: more lanes than the engine plays.
const MAX_IMPORTED: usize = 256;

/// The shortest name taken as one cut off: a VST2 plug-in's parameter names may stop after eight
/// characters.
const CUT_NAME: usize = 8;

/// The parameters an import gave `device` lanes for, by the id and the name its own plug-in has
/// for them (extension `als` `ParameterIds`, a line of id, tab and name for each), when
/// `installed` is another plug-in standing in for it; empty when it is the same one.
pub(super) fn imported_parameters(device: &Device, installed: &PluginInfo) -> Vec<(u32, String)> {
    if same_plugin(device, installed) {
        return Vec::new();
    }
    let Some(list) = device.extensions.0.iter().find(|e| e.format == "als" && e.key == "ParameterIds") else {
        return Vec::new();
    };
    String::from_utf8_lossy(&list.data)
        .lines()
        .filter_map(|line| {
            let (id, name) = line.split_once('\t')?;
            Some((id.parse().ok()?, name.to_string()))
        })
        .take(MAX_IMPORTED)
        .collect()
}

/// Those of the `imported` parameters that are not the same in the plug-in standing in, which
/// lists `listed`: a lane is played on it only when it has a parameter of that id and that name.
/// All of them when it listed none.
pub(super) fn unmatched_parameters(
    imported: Vec<(u32, String)>,
    listed: Option<&[suhina_plugins::ParamInfo]>,
) -> Vec<(u32, String)> {
    let plain = |name: &str| name.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect();
    let same = |saved: &str, installed: &str| {
        let (saved, installed): (String, String) = (plain(saved), plain(installed));
        !saved.is_empty()
            && (saved == installed || (saved.chars().count() >= CUT_NAME && installed.starts_with(&saved)))
    };
    let known = |id: u32, name: &str| listed.is_some_and(|l| l.iter().any(|p| p.id == id && same(name, &p.name)));
    imported.into_iter().filter(|(id, name)| !known(*id, name)).collect()
}

/// What is said about the `unmatched` parameters of `device`, whose lanes are not played.
pub(super) fn unmatched_notice(device: &str, unmatched: &[(u32, String)]) -> Option<String> {
    let names: Vec<&str> = unmatched.iter().map(|(_, name)| name.as_str()).collect();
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
        let mut d = Device::new("Synth", DeviceKind::Vst2 { id: 0x12345678 });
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
        let mut d = Device::new("Effect", DeviceKind::Vst2 { id: 0x12345678 });
        let data = "1\tGain (Basic)\n2\tPanorama l\n3\tMix\n4\tWidth\n5\t\nx\tbroken\nbroken".as_bytes().to_vec();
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
        let list = [
            listed(1, "Gain (basic)"),
            listed(2, "Panorama law (Basic)"),
            listed(3, "Mix lock"),
            listed(9, "Width"),
            listed(5, "Other"),
        ];
        let unmatched = unmatched_parameters(imported.clone(), Some(&list));
        assert_eq!(unmatched.iter().map(|i| i.0).collect::<Vec<_>>(), [3, 4, 5]);
        assert!(unmatched_notice("Effect", &unmatched).is_some_and(|n| n.contains("Mix, Width")));
        assert_eq!(unmatched_parameters(imported, None).len(), 5, "without a list nothing is known to match");
        assert!(unmatched_notice("Effect", &[]).is_none());
        d.extensions.0.clear();
        assert!(imported_parameters(&d, &p).is_empty());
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
