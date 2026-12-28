// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! A kit preset's file-backed devices are checked against the agent's read root.

use super::*;
use suhina_model::{Branch, Device, DeviceKind, MAX_DRUM_PADS};

fn kit_preset() -> Vec<u8> {
    let sampler = Device::new("Sampler", DeviceKind::Builtin("sampler".into()));
    let mut amp = Device::new("Amp", DeviceKind::Builtin("nam-amp-modeler".into()));
    amp.state = Some(b"Sounds/NAM/amp.nam".to_vec().into());
    let pads = (0..MAX_DRUM_PADS)
        .map(|i| {
            let mut pad = Branch::pad(format!("Pad {}", i + 1), i as u8);
            if i == 0 {
                pad.devices = vec![sampler.clone(), amp.clone()];
            }
            pad
        })
        .collect();
    suhina_project_file::group_preset_json(&Device::drum_kit("Kit", pads), "Kit").unwrap()
}

#[test]
fn a_kit_presets_nam_file_is_confined_by_the_server() {
    let dir = std::env::temp_dir().join(format!("suhina-server-kit-preset-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let inside = dir.join("inside");
    let outside = dir.join("outside");
    std::fs::create_dir_all(inside.join("pack")).unwrap();
    std::fs::create_dir_all(outside.join("Sounds/NAM")).unwrap();
    let model = outside.join("Sounds/NAM/amp.nam");
    std::fs::write(&model, b"model").unwrap();
    let preset = inside.join("pack/kit.preset.suhina");
    std::fs::write(&preset, kit_preset()).unwrap();
    let params = json!({ "track": 1, "preset": preset.display().to_string() });
    let workspace = Workspace::new(Some(&inside), None).unwrap();
    let mut projects = Projects::new();
    let mut session = Session::new(suhina_session::blank_project());
    session.set_library_base(outside.clone());
    projects.add(session, None).unwrap();
    assert!(
        confine_preset_device_files(&workspace, &mut projects, None, "device.add", &params).is_err(),
        "the library's model is outside the read root"
    );
    let inside_model = inside.join("Sounds/NAM/amp.nam");
    std::fs::create_dir_all(inside_model.parent().unwrap()).unwrap();
    std::fs::write(&inside_model, b"model").unwrap();
    projects.session_mut(None).unwrap().set_library_base(inside.clone());
    assert!(
        confine_preset_device_files(&workspace, &mut projects, None, "device.add", &params).is_ok(),
        "a model inside the read root is allowed"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
