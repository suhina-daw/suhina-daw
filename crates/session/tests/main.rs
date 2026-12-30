// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Every test of the session's commands, in one binary: one module per file in this folder.
//!
//! One binary is linked once, where a binary per file linked 40 times (most of this crate's
//! test build time). `autotests = false` in `Cargo.toml` keeps Cargo from building each file on
//! its own as well, so a new file is listed here; `every_test_file_is_a_module` fails until it is.

mod audio;
mod audio_input;
mod automation;
mod capture;
mod clip_ara;
mod clip_audio;
mod clip_automation;
mod clip_color;
mod clip_edges;
mod clip_edits;
mod clip_shape;
mod commands;
mod comping;
mod crossfader;
mod cue;
mod dawproject;
mod device_groups;
mod devices;
mod editing;
mod export;
mod extensions;
mod files;
mod flp_import;
mod follow;
mod freeze;
mod ids;
mod instrument;
mod instrument_analysis;
mod instrument_presets;
mod instrument_profile;
mod launch_mappings;
mod launch_settings;
mod launcher;
mod launcher_order;
mod library;
mod macros;
mod main_channel;
mod meters;
mod metronome_sounds;
mod midi;
mod midi_output;
mod modulation;
mod note_expression;
mod note_gestures;
mod note_ids;
mod note_quantize;
mod note_tools;
mod notes;
mod plugins;
mod preset_collections;
mod presets;
mod project_paths;
mod projects;
mod range;
mod recording;
mod relink;
mod reverse;
mod routing;
mod sampler;
mod save;
mod scales;
mod scenes;
mod selection;
mod sends;
mod soundmap;
mod stems;
mod support;
mod swing;
mod temp_dir;
mod tempo;
mod track_colors;
mod track_copy;
mod track_input;
mod track_names;
mod trusted_audio;
mod warp_markers;

#[test]
fn every_test_file_is_a_module() {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let listed = include_str!("main.rs").replace('\r', "");
    let own_binaries = include_str!("../Cargo.toml").replace('\r', "");
    let mut missing = Vec::new();
    for entry in std::fs::read_dir(&folder).unwrap() {
        let path = entry.unwrap().path();
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else { continue };
        if path.extension().is_some_and(|e| e == "rs")
            && stem != "main"
            && !listed.contains(&format!("\nmod {stem};\n"))
            && !own_binaries.contains(&format!("path = \"tests/{stem}.rs\""))
        {
            missing.push(stem.to_string());
        }
    }
    assert!(missing.is_empty(), "add `mod NAME;` to tests/main.rs (or a `[[test]]` to Cargo.toml) for: {missing:?}");
}
