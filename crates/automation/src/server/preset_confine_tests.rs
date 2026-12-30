// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! A kit preset's file-backed devices are checked against the agent's read root.

use super::*;
use suhina_model::{Branch, Device, DeviceKind, MAX_DRUM_PADS};

fn kit_preset(device: &str, file: &str) -> Vec<u8> {
    let sampler = Device::new("Sampler", DeviceKind::Builtin("sampler".into()));
    let mut amp = Device::new("Amp", DeviceKind::Builtin(device.into()));
    amp.state = Some(file.as_bytes().to_vec().into());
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

/// The agent's single and batched calls both run through `run_step`, so what it refuses is refused
/// in both; a refused call leaves no trial and no undo step.
#[test]
fn a_kit_presets_nam_file_is_confined_by_the_server() {
    for (device, file) in [("nam-amp-modeler", "Sounds/NAM/amp.nam"), ("nam-cab-loader", "Sounds/IR/cab.wav")] {
        let dir = std::env::temp_dir().join(format!("suhina-server-kit-{device}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (inside, outside) = (dir.join("inside"), dir.join("outside"));
        for root in [&inside, &outside] {
            let model = root.join(file);
            std::fs::create_dir_all(model.parent().unwrap()).unwrap();
            std::fs::write(&model, b"model").unwrap();
        }
        let preset = inside.join("kit.drum-kit.preset.suhina");
        std::fs::write(&preset, kit_preset(device, file)).unwrap();
        let files = Files::Fixed(std::sync::Arc::new(Workspace::new(Some(&inside), None).unwrap()));
        let mut projects = Projects::new();
        let mut session = Session::new(suhina_session::blank_project());
        session.set_library_base(outside.clone());
        projects.add(session, None).unwrap();
        let steps = projects.session_mut(None).unwrap().undo_steps();
        let call = |projects: &mut Projects, id: &str| {
            let mut params = json!({ "preset": preset.display().to_string() });
            if id == "track.add" {
                params["kind"] = json!("midi");
            } else {
                params["track"] = json!(1);
            }
            run_step(projects, &files, None, false, id, Some(params))
        };
        for id in ["device.add", "track.add", "preset.try"] {
            let refused = call(&mut projects, id);
            assert!(refused.is_err(), "{id} {device}: the library's file is outside the read root");
            let session = projects.session_mut(None).unwrap();
            assert!(session.tried_preset().is_none() && session.undo_steps() == steps, "{id} {device}");
        }
        projects.session_mut(None).unwrap().set_library_base(inside.clone());
        for id in ["preset.try", "device.add", "track.add"] {
            call(&mut projects, id).unwrap_or_else(|e| panic!("{id} {device}: {e}"));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
