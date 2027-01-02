// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

fn gain_graph() -> DeviceGraph {
    let mut graph = DeviceGraph::new("org.example.gain", "Example Gain", DeviceRole::Effect);
    graph.parameters.push(Parameter::new("gain", "Gain", (0.0, 2.0), 1.0));
    graph.nodes = vec![Node::audio_input("in"), Node::gain("gain", "gain"), Node::audio_output("out")];
    graph.connections = vec![Connection::new("in", "gain"), Connection::new("gain", "out")];
    graph
}

#[test]
fn gain_graph_round_trips_and_processes_audio() {
    let mut graph = gain_graph();
    graph.parameters[0].smoothing_ms = 0.0;
    let restored = DeviceGraph::from_sd(&graph.to_sd().unwrap_or_default()).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(restored, graph);
    let mut effect = restored.compile().unwrap_or_else(|e| panic!("{e}"));
    effect.set_parameter(0, 0.5);
    let mut buffer = [1.0, -1.0, 0.5, -0.5];
    effect.process(&mut buffer);
    assert_eq!(buffer, [0.5, -0.5, 0.25, -0.25]);
    effect.set_parameter(0, f64::NAN);
    let mut buffer = [1.0, -1.0];
    effect.process(&mut buffer);
    assert_eq!(buffer, [1.0, -1.0]);
}

#[test]
fn device_revisions_are_separate_from_format_versions_and_old_files_default_to_one() {
    let old = DeviceGraph::from_sd(include_str!("../tests/fixtures/gain-v1.sd")).expect("legacy graph loads");
    assert_eq!(old.device_version, 1);
    let encoded = old.to_sd().expect("legacy graph upgrades to current format");
    let json: serde_json::Value = serde_json::from_str(&encoded).expect("valid JSON");
    assert_eq!(json["version"], VERSION, "every file is written as the current version");
    assert_eq!(json["device"]["version"], 1);
    assert_eq!(DeviceGraph::from_sd(&encoded), Ok(old));
}

#[test]
fn a_panel_style_sheet_round_trips_and_older_versions_refuse_it() {
    let mut graph = gain_graph();
    let style = "#gain { color: #ff8800; }\n";
    graph.ui = Some(ui::DeviceUi { style: Some(style.into()), ..ui::DeviceUi::default() });
    let encoded = graph.to_sd().unwrap();
    let json: serde_json::Value = serde_json::from_str(&encoded).unwrap();
    assert_eq!(json["version"], VERSION);
    assert_eq!(json["device"]["ui"]["style"], style);
    assert_eq!(DeviceGraph::from_sd(&encoded), Ok(graph.clone()));
    assert!(DeviceGraph::from_sd(&encoded.replace("\"version\": 7", "\"version\": 5")).is_err());
    // Without a style sheet the file stays version 4, and the key is not written.
    let plain = gain_graph().to_sd().unwrap();
    assert!(!plain.contains("\"style\""));
    let mut huge = graph;
    huge.ui = Some(ui::DeviceUi { style: Some("a".repeat(ui::MAX_STYLE_BYTES + 1)), ..ui::DeviceUi::default() });
    assert!(huge.validate().is_err());
}

#[test]
fn an_inactive_rule_round_trips_as_version_7_and_older_versions_refuse_it() {
    let mut graph = gain_graph();
    let rule = ui::UiValue::parameter("gain", false).equals(1.0);
    let control = ui::CustomControl::number("gain", [0., 0., 60., 24.]).active_when(rule, "Only at unity gain");
    graph.ui = Some(ui::DeviceUi { controls: vec![control], ..ui::DeviceUi::default() });
    let encoded = graph.to_sd().unwrap();
    let json: serde_json::Value = serde_json::from_str(&encoded).unwrap();
    assert_eq!(json["version"], 7);
    assert_eq!(json["device"]["ui"]["controls"][0]["active_when"]["reason"], "Only at unity gain");
    assert_eq!(DeviceGraph::from_sd(&encoded), Ok(graph.clone()));
    assert!(DeviceGraph::from_sd(&encoded.replace("\"version\": 7", "\"version\": 6")).is_err());
    // A control without the rule writes no key, so the rest of a file reads as before.
    let mut plain = graph.clone();
    if let Some(ui) = plain.ui.as_mut() {
        ui.controls[0].active_when = None;
    }
    let plain = plain.to_sd().unwrap();
    assert!(!plain.contains("active_when"));
    assert!(DeviceGraph::from_sd(&plain.replace("\"version\": 7", "\"version\": 6")).is_ok());
}

#[test]
fn an_expanded_panel_round_trips_and_older_versions_refuse_it() {
    let mut graph = gain_graph();
    graph.ui = Some(ui::DeviceUi { size: [260., 168.], ..ui::DeviceUi::default() });
    graph.expanded = Some(ui::DeviceUi { size: [720., 400.], ..ui::DeviceUi::default() });
    let encoded = graph.to_sd().unwrap();
    let json: serde_json::Value = serde_json::from_str(&encoded).unwrap();
    assert_eq!(json["version"], VERSION);
    assert_eq!(json["device"]["expanded"]["size"], serde_json::json!([720.0, 400.0]));
    assert_eq!(DeviceGraph::from_sd(&encoded), Ok(graph.clone()));
    assert!(DeviceGraph::from_sd(&encoded.replace("\"version\": 7", "\"version\": 4")).is_err());
    // The expanded panel is checked against the parameters like the compact one.
    let mut bad = graph;
    bad.expanded = Some(ui::DeviceUi { hidden_parameters: vec!["missing".into()], ..ui::DeviceUi::default() });
    assert!(bad.validate().is_err());
}

#[test]
fn device_migration_renames_parameter_ids_and_clamps_saved_values() {
    let mut graph = gain_graph();
    graph.device_version = 2;
    graph.migrations.push(DeviceMigration {
        from_version: 1,
        parameter_ids: vec![ParameterIdMigration { from: "gain".into(), to: "level".into() }],
    });
    graph.parameters[0].id = "level".into();
    graph.parameters[0].max = 1.0;
    graph.nodes[1].kind = NodeKind::Gain { parameter: "level".into() };

    let encoded = graph.to_sd().expect("migration serializes");
    let loaded = DeviceGraph::from_sd(&encoded).expect("migration loads");
    assert_eq!(loaded, graph);
    assert_eq!(loaded.migrate_parameter_values(1, &[("gain".into(), 1.5)]), Ok(vec![("level".into(), 1.0)]));
    assert_eq!(loaded.migrate_parameter_values(1, &[]), Ok(vec![("level".into(), 1.0)]));
}

#[test]
fn a_device_revision_bump_requires_a_previous_revision_migration() {
    let mut graph = gain_graph();
    graph.device_version = 2;
    assert!(graph.validate().is_err());
    graph.migrations.push(DeviceMigration { from_version: 1, parameter_ids: Vec::new() });
    assert!(graph.validate().is_ok());
    assert!(graph.migrate_parameter_values(1, &[]).is_ok());
    assert!(graph.migrate_parameter_values(3, &[]).is_err());
}

#[test]
fn compiled_gains_follow_connections_regardless_of_storage_order() {
    let mut graph = DeviceGraph::new("org.example.chain", "Gain Chain", DeviceRole::Effect);
    graph.parameters =
        vec![Parameter::new("up", "Up", (0.0, 1e30), 1e30), Parameter::new("down", "Down", (0.0, 1.0), 1e-30)];
    graph.nodes = vec![
        Node::audio_input("in"),
        Node::gain("up1", "up"),
        Node::gain("up2", "up"),
        Node::gain("down1", "down"),
        Node::gain("down2", "down"),
        Node::audio_output("out"),
    ];
    graph.connections = vec![
        Connection::new("in", "up1"),
        Connection::new("up1", "down1"),
        Connection::new("down1", "up2"),
        Connection::new("up2", "down2"),
        Connection::new("down2", "out"),
    ];
    let restored = DeviceGraph::from_sd(&graph.to_sd().unwrap()).unwrap();
    let mut effect = restored.compile().unwrap();
    let mut buffer = [1.0, -1.0];
    effect.process(&mut buffer);
    for (sample, expected) in buffer.into_iter().zip([1.0, -1.0]) {
        assert!(sample.is_finite());
        assert!((sample - expected).abs() < 1e-5, "{sample}");
    }
}

#[test]
fn hidden_nodes_round_trip_without_changing_the_graph() {
    let mut graph = gain_graph();
    graph.nodes[0].visible = false;
    graph.nodes[1].visible = false;
    graph.nodes[2].visible = false;
    let text = graph.to_sd().unwrap_or_default();
    assert_eq!(text.matches("\"visible\": false").count(), 3);
    assert_eq!(DeviceGraph::from_sd(&text).map(|restored| restored.nodes), Ok(graph.nodes));
}

#[test]
fn invalid_graphs_and_oversized_files_are_refused() {
    let mut graph = gain_graph();
    graph.connections.pop();
    assert!(graph.validate().is_err());
    let too_large = " ".repeat(MAX_FILE_BYTES + 1);
    assert!(DeviceGraph::from_sd(&too_large).is_err());
    assert!(DeviceGraph::from_sd("not json").is_err());
    assert!(DeviceGraph::from_sd(r#"{"format":"suhina-device","version":99}"#).is_err());
}

#[test]
fn malformed_parameters_and_missing_gain_parameters_are_refused() {
    let mut graph = gain_graph();
    graph.parameters[0].default = 3.0;
    assert!(graph.validate().is_err());
    graph.parameters[0].default = 1.0;
    graph.nodes[1] = Node::gain("gain", "missing");
    assert!(graph.validate().is_err());
}

#[test]
fn non_audio_roles_are_serializable_but_not_audio_effects() {
    let mut graph = DeviceGraph::new("org.test.instrument", "Instrument", DeviceRole::Instrument);
    graph.nodes = vec![Node::new("gate", NodeKind::MidiGate), Node::audio_output("out")];
    graph.connections = vec![Connection::new("gate", "out")];
    let encoded = graph.to_sd().expect("valid instrument graph serializes");
    assert_eq!(DeviceGraph::from_sd(&encoded).map(|g| g.role), Ok(DeviceRole::Instrument));
    assert!(graph.compile().is_err());
}

#[test]
fn midi_effect_transposes_events_and_preserves_frames_and_controls() {
    use suhina_device_api::NoteEvent;
    let mut graph = DeviceGraph::new("org.test.transpose", "Transpose", DeviceRole::MidiEffect);
    graph.nodes = vec![
        Node::new("in", NodeKind::MidiInput),
        Node::new("shift", NodeKind::MidiTranspose { semitones: 12 }),
        Node::new("out", NodeKind::MidiOutput),
    ];
    graph.connections = vec![Connection::new("in", "shift"), Connection::new("shift", "out")];
    let encoded = graph.to_sd().expect("valid MIDI graph serializes");
    assert_eq!(DeviceGraph::from_sd(&encoded).map(|g| g.role), Ok(DeviceRole::MidiEffect));
    let mut prepared = graph.compile_midi().expect("valid MIDI graph");
    let input = [
        (5, NoteEvent::On { key: 60, velocity: 0.75 }),
        (9, NoteEvent::Off { key: 60, velocity: 0.25 }),
        (12, NoteEvent::Controller { number: 64, value: 1.0 }),
        (16, NoteEvent::On { key: 120, velocity: 1.0 }),
    ];
    let mut output = [(0, NoteEvent::AllNotesOff); 4];
    let count = prepared.process(&input, &mut output);
    assert_eq!(count, 3);
    assert_eq!(output[0], (5, NoteEvent::On { key: 72, velocity: 0.75 }));
    assert_eq!(output[1], (9, NoteEvent::Off { key: 72, velocity: 0.25 }));
    assert_eq!(output[2], (12, NoteEvent::Controller { number: 64, value: 1.0 }));
}

#[test]
fn instrument_graph_reads_midi_gate_at_exact_event_frames() {
    use suhina_device_api::NoteEvent;
    let mut graph = DeviceGraph::new("org.test.instrument", "Gated Tone", DeviceRole::Instrument);
    graph.nodes = vec![
        Node::new("gate", NodeKind::MidiGate),
        Node::new("frequency", NodeKind::Constant { value: 440.0 }),
        Node::new("osc", NodeKind::Oscillator { shape: Waveform::Sine }),
        Node::new("amp", NodeKind::Multiply),
        Node::audio_output("out"),
    ];
    graph.connections = vec![
        Connection::ports("frequency", "out", "osc", "frequency"),
        Connection::ports("gate", "out", "amp", "a"),
        Connection::ports("osc", "out", "amp", "b"),
        Connection::new("amp", "out"),
    ];
    let mut instrument = graph.compile_instrument_at(48_000.0).expect("valid instrument graph");
    let events = [(0, NoteEvent::On { key: 60, velocity: 1.0 }), (16, NoteEvent::Off { key: 60, velocity: 0.5 })];
    let mut audio = [0.0; 64];
    instrument.process_instrument_context(&ProcessContext::default(), &events, &mut audio);
    assert!(audio[..32].iter().any(|sample| sample.abs() > 0.01));
    assert!(audio[32..].iter().all(|sample| *sample == 0.0));
}

#[test]
fn midi_effect_keeps_notes_apart_per_channel_and_resends_the_channel() {
    use suhina_device_api::NoteEvent::{Channel, Off, On};
    let mut graph = DeviceGraph::new("org.test.transpose", "Transpose", DeviceRole::MidiEffect);
    graph.nodes = vec![
        Node::new("in", NodeKind::MidiInput),
        Node::new("shift", NodeKind::MidiTranspose { semitones: 2 }),
        Node::new("out", NodeKind::MidiOutput),
    ];
    graph.connections = vec![Connection::new("in", "shift"), Connection::new("shift", "out")];
    let mut prepared = graph.compile_midi().expect("valid MIDI graph");
    let mut output = [(0, suhina_device_api::NoteEvent::AllNotesOff); 16];
    let input = [
        (0, Channel(1)),
        (0, On { key: 60, velocity: 1.0 }),
        (1, Channel(2)),
        (1, On { key: 60, velocity: 1.0 }),
        // Played again on channel 2: the release and the new note both keep the channel.
        (2, Channel(2)),
        (2, On { key: 60, velocity: 0.5 }),
        (3, Channel(1)),
        (3, Off { key: 60, velocity: 0.5 }),
        (4, Channel(2)),
        (4, Off { key: 60, velocity: 0.5 }),
    ];
    let count = prepared.process(&input, &mut output);
    assert_eq!(
        output[..count],
        [
            (0, Channel(1)),
            (0, On { key: 62, velocity: 1.0 }),
            (1, Channel(2)),
            (1, On { key: 62, velocity: 1.0 }),
            (2, Channel(2)),
            (2, Off { key: 62, velocity: 0.0 }),
            (2, Channel(2)),
            (2, On { key: 62, velocity: 0.5 }),
            (3, Channel(1)),
            (3, Off { key: 62, velocity: 0.5 }),
            (4, Channel(2)),
            (4, Off { key: 62, velocity: 0.5 }),
        ]
    );
}

/// A key no reader knows is refused at every level of a file, never dropped (#1360).
#[test]
fn unknown_keys_are_refused_at_every_level() {
    let encoded = gain_graph().to_sd().unwrap();
    let json: serde_json::Value = serde_json::from_str(&encoded).unwrap();
    for at in ["", "/device", "/device/parameters/0", "/nodes/0", "/nodes/1", "/connections/0"] {
        let mut file = json.clone();
        file.pointer_mut(at).unwrap()["smoothing"] = 0.into();
        let refused = DeviceGraph::import_sd(&file.to_string()).unwrap_err();
        assert!(refused.to_string().contains("smoothing"), "{at}: {refused}");
    }
}

/// A project keeps the text of an embedded graph as it was imported. One with a key no reader
/// knows, taken before such keys were refused, still plays as it did; a file with one is refused.
#[test]
fn a_saved_graph_with_an_unknown_key_inside_still_plays() {
    let child = gain_graph().to_sd().unwrap();
    let parent = |child: String| {
        let mut graph = gain_graph();
        graph.nodes[1] = Node::new("gain", NodeKind::Component { name: "Gain".into(), version: 1, graph: child });
        graph.parameters.clear();
        graph.to_sd().unwrap()
    };
    let render = |text: &str| {
        let mut effect = DeviceGraph::from_sd(text).unwrap().compile().unwrap();
        let mut audio: Vec<f32> = (0..512).map(|n| (n as f32 * 0.1).sin()).collect();
        effect.process(&mut audio);
        audio
    };
    let clean = parent(child.clone());
    DeviceGraph::import_sd(&clean).unwrap();
    // A number too large for a float and arrays past the parser's depth limit are skipped too, not
    // read; a node's own keys never took them.
    let nested = format!("{}0{}", "[".repeat(200), "]".repeat(200));
    for at in ["", "/device", "/device/parameters/0", "/nodes/0"] {
        for value in ["0", "1e400", &nested] {
            if at.starts_with("/nodes") && value != "0" {
                continue;
            }
            let mut json: serde_json::Value = serde_json::from_str(&child).unwrap();
            json.pointer_mut(at).unwrap()["smoothing"] = "VALUE".into();
            let saved = parent(json.to_string().replace("\"VALUE\"", value));
            assert_eq!(render(&saved), render(&clean), "{at}");
            let refused = DeviceGraph::import_sd(&saved).unwrap_err().to_string();
            assert!(refused.contains("node \"gain\"") && refused.contains("smoothing"), "{at}: {refused}");
        }
    }
}

/// A node that names a key twice is refused, not read with the last one.
#[test]
fn a_node_key_written_twice_is_refused() {
    let encoded: String = gain_graph().to_sd().unwrap().split_whitespace().collect();
    for (once, twice) in [
        (r#""parameter":"gain""#, r#""parameter":"other","parameter":"gain""#),
        (r#""kind":"gain""#, r#""kind":"audio_input","kind":"gain""#),
    ] {
        assert!(encoded.contains(once), "{encoded}");
        let refused = DeviceGraph::from_sd(&encoded.replace(once, twice)).unwrap_err();
        assert!(refused.to_string().contains("duplicate field"), "{refused}");
    }
}

/// The edits of setting `id` to 1 in a graph of three toggles `a`, `b` and `t`, with `links` given
/// as (parameter, peer, toggle that turns the link on).
fn link_edits(links: &[(usize, &str, &str)], id: &str, current: [f64; 3]) -> Vec<(usize, f64)> {
    let mut graph = gain_graph();
    graph.parameters = ["a", "b", "t"].map(|id| Parameter::new(id, id, (0.0, 1.0), 0.0)).to_vec();
    for parameter in &mut graph.parameters {
        parameter.control = ParameterControl::Toggle;
    }
    for (index, peer, enabled_by) in links {
        let link = ParameterLink { enabled_by: (*enabled_by).into(), peer: (*peer).into() };
        graph.parameters[*index].ui.link = Some(link);
    }
    validate_parameters(&graph.parameters).unwrap();
    let index = |id: &str| graph.parameters.iter().position(|p| p.id == id).unwrap();
    graph.parameter_edits(id, 1.0, |id| current[index(id)])
}

/// Turning a link on copies a one-way link's parameter to its peer whichever comes first, and a
/// pair linked both ways once, the earlier to the later (#1360).
#[test]
fn turning_a_link_on_copies_each_pair_once() {
    let now = [0.0, 1.0, 0.0];
    assert_eq!(link_edits(&[(0, "b", "t")], "t", now), [(2, 1.0), (1, 0.0)]);
    assert_eq!(link_edits(&[(1, "a", "t")], "t", now), [(2, 1.0), (0, 1.0)]);
    assert_eq!(link_edits(&[(0, "b", "t"), (1, "a", "t")], "t", now), [(2, 1.0), (1, 0.0)]);
}

/// Two links between the same parameters with a toggle each are two one-way links.
#[test]
fn a_link_back_with_another_toggle_does_not_stop_the_copy() {
    let links = [(0, "b", "a"), (1, "a", "t")];
    assert_eq!(link_edits(&links, "t", [0.0, 1.0, 0.0]), [(2, 1.0), (0, 1.0)]);
    let links = [(0, "b", "t"), (1, "a", "b")];
    assert_eq!(link_edits(&links, "t", [1.0, 0.0, 0.0]), [(2, 1.0), (1, 1.0)]);
}

/// A toggle that is one of the two parameters it links keeps the value it is set to, and copies
/// that one, not the value it had.
#[test]
fn a_toggle_linked_to_a_parameter_keeps_the_value_it_is_set_to() {
    // The toggle is the peer: `a` before it, then `b` after it.
    assert_eq!(link_edits(&[(0, "t", "t")], "t", [0.0; 3]), [(2, 1.0)]);
    assert_eq!(link_edits(&[(1, "a", "a")], "a", [0.0; 3]), [(0, 1.0)]);
    // The toggle is the source, after its peer and before it.
    assert_eq!(link_edits(&[(2, "b", "t")], "t", [0.0; 3]), [(2, 1.0), (1, 1.0)]);
    assert_eq!(link_edits(&[(0, "b", "a")], "a", [0.0; 3]), [(0, 1.0), (1, 1.0)]);
    // Linked both ways, the other one follows the toggle.
    assert_eq!(link_edits(&[(1, "t", "t"), (2, "b", "t")], "t", [0.0; 3]), [(2, 1.0), (1, 1.0)]);
}

/// A release of an earlier key, written as a note-on without velocity too, leaves the gate open
/// while the last key is held.
#[test]
fn only_the_last_key_closes_the_midi_gate() {
    use suhina_device_api::NoteEvent;
    let mut graph = DeviceGraph::new("org.test.gate", "Gate", DeviceRole::Instrument);
    graph.nodes = vec![Node::new("gate", NodeKind::MidiGate), Node::audio_output("out")];
    graph.connections = vec![Connection::new("gate", "out")];
    for release in [|key| NoteEvent::On { key, velocity: 0.0 }, |key| NoteEvent::Off { key, velocity: 0.5 }] {
        let mut instrument = graph.compile_instrument_at(48_000.0).unwrap();
        let on = |key| NoteEvent::On { key, velocity: 1.0 };
        let events = [(0, on(60)), (4, on(62)), (8, release(60)), (16, release(62))];
        let mut audio = [0.0; 64];
        instrument.process_instrument_context(&ProcessContext::default(), &events, &mut audio);
        assert!(audio[..32].iter().all(|sample| *sample == 1.0), "{audio:?}");
        assert!(audio[32..].iter().all(|sample| *sample == 0.0), "{audio:?}");
    }
}

/// `midi_key` keeps the key after its release, as its reference says (#1360).
#[test]
fn the_midi_key_stays_after_its_release() {
    use suhina_device_api::NoteEvent;
    let mut graph = DeviceGraph::new("org.test.key", "Key", DeviceRole::Instrument);
    graph.nodes = vec![Node::new("key", NodeKind::MidiKey), Node::audio_output("out")];
    graph.connections = vec![Connection::new("key", "out")];
    let mut instrument = graph.compile_instrument_at(48_000.0).unwrap();
    let events = [(8, NoteEvent::On { key: 60, velocity: 1.0 }), (16, NoteEvent::Off { key: 60, velocity: 0.5 })];
    let mut audio = [0.0; 64];
    instrument.process_instrument_context(&ProcessContext::default(), &events, &mut audio);
    assert!(audio[..16].iter().all(|sample| *sample == 0.0));
    assert!(audio[16..].iter().all(|sample| *sample == 60.0));
}
