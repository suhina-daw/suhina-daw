// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! `suhina-cli audio`: device discovery and offline measurements.

use crate::*;

use serde_json::{Value, json};

pub(crate) fn audio(args: &[String]) -> Result<(), String> {
    if let [command, rest @ ..] = args
        && command == "analyze"
    {
        let result = analyze(rest)?;
        println!("{}", serde_json::to_string_pretty(&result).map_err(|e| e.to_string())?);
        return Ok(());
    }
    if args.iter().map(String::as_str).ne(["devices"]) {
        return Err(format!("unknown audio command\n\n{USAGE}"));
    }
    let mut projects = suhina_session::Projects::new();
    projects.set_audio_system(std::sync::Arc::new(suhina_output::DeviceOutput::new()));
    let result = projects.execute("audio.devices", &serde_json::json!({})).map_err(|e| e.message().to_owned())?;
    println!("{}", serde_json::to_string_pretty(&result).map_err(|e| e.to_string())?);
    Ok(())
}

fn analyze(args: &[String]) -> Result<Value, String> {
    let mut args = args.iter();
    let source = args.next().ok_or(USAGE)?;
    let mut params = json!({});
    let mut session = match source.as_str() {
        "--sample" | "--reference" => {
            params[source.trim_start_matches('-')] = json!(args.next().ok_or(USAGE)?);
            suhina_session::Session::new(Project::default())
        }
        _ => {
            let parsed = parse_args(std::slice::from_ref(source), Command::Play)?;
            let mut session = open_session(&parsed, true)?;
            if matches!(parsed.source, Source::Demo) {
                session.set_implicit_tones(true);
            }
            let mut library = suhina_plugins::library::Library::default();
            session.rack_mut().set_env(std::sync::Arc::new(suhina_session::PluginEnv::from_library(&mut library)));
            session
        }
    };
    while let Some(flag) = args.next() {
        let key = flag.strip_prefix("--").ok_or(USAGE)?;
        if params.get(key).is_some() {
            return Err(format!("duplicate {flag}"));
        }
        let value = args.next().ok_or(USAGE)?;
        params[key] = match key {
            "track" | "clip" => value.parse::<u32>().map_or_else(|_| json!(value), |id| json!(id)),
            "start" | "seconds" => json!(value.parse::<f64>().ok().filter(|v| v.is_finite()).ok_or(USAGE)?),
            _ => return Err(format!("unknown option {flag}")),
        };
    }
    session.execute("audio.analyze", &params).map_err(String::from)
}

#[test]
fn analyze_demo_prints_measurements_without_opening_a_device() {
    let result = analyze(&["--demo".into(), "--seconds".into(), "0.5".into()]).unwrap();
    assert_eq!(result["seconds"], 0.5);
    assert!(result["channels"][0]["peak_dbfs"].is_number());
    assert!(analyze(&["--demo".into(), "--start".into(), "NaN".into()]).is_err());
}
