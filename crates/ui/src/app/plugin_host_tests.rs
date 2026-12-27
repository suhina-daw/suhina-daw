// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use serde_json::json;

use super::plugin_row;

#[test]
fn the_manager_uses_the_display_name_and_keeps_the_spec_for_its_switches() {
    let entry = |file: &str, shown: &str| json!({ "format": "vst2", "id": "35334155", "name": "Comp", "shown_name": shown, "file": file });
    let stereo = plugin_row(&entry("/vst2/Comp.dll", "Comp (Stereo)"));
    let mono = plugin_row(&entry("/vst2/Mono/Comp.dll", "Comp (Mono)"));
    assert_eq!((stereo.name.as_str(), mono.name.as_str()), ("Comp (Stereo)", "Comp (Mono)"));
    assert_eq!(mono.spec, "vst2:/vst2/Mono/Comp.dll#35334155");
    assert_ne!(stereo.spec, mono.spec);
    assert_eq!(plugin_row(&json!({"name": "Comp"})).name, "Comp");
}
