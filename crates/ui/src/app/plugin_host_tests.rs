// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use serde_json::json;

use super::plugin_row;

/// The manager names a mono build `(mono)` after the name it reports, so it is told from its
/// stereo twin of the same name (#1816), and keeps the spec its switches go by.
#[test]
fn the_manager_names_a_mono_plugin_with_mono_after_it() {
    let entry = |file: &str, id: &str, features: serde_json::Value| {
        json!({ "format": "vst2", "id": id, "name": "Comp", "vendor": "Maker", "type": "effect",
                "version": "1000", "features": features, "file": file })
    };
    let stereo = plugin_row(&entry("/vst2/Comp.dll", "35334155", json!(["audio-effect", "stereo"])));
    let mono = plugin_row(&entry("/vst2/Mono/Comp(m).dll", "36334155", json!(["audio-effect", "mono"])));
    assert_eq!((stereo.name.as_str(), mono.name.as_str()), ("Comp", "Comp (mono)"));
    assert_eq!(mono.spec, "vst2:/vst2/Mono/Comp(m).dll#36334155", "the switches still name the plug-in itself");
    let unknown = plugin_row(&entry("/vst2/Old.dll", "4F6C6431", json!(null)));
    assert_eq!(unknown.name, "Comp", "an entry without features keeps its name");
}
