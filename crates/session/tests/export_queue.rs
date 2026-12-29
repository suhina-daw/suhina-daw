// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use crate::support::{run, toned};
use crate::temp_dir::TempDir;
use serde_json::json;
use suhina_session::{Session, blank_project, demo_project, export_queue};

#[test]
fn queue_commands_render_an_unsaved_snapshot_without_touching_project_or_history() {
    let dir = TempDir::new("queue-commands");
    export_queue::set_data_folder(dir.join("data"));
    let mut session = toned(demo_project());
    let before = session.project().clone();
    let state = (session.has_unsaved_changes(), session.can_undo());
    let matrix = json!({"pattern":"{source}","formats":[{"format":"wav"}],
        "ranges":[{"name":"Intro","start":0,"end":1024,"frameRate":48000,"sources":[1]}]});
    let result = run(&mut session, "queue.add", json!({"path":dir.join("outputs"),"matrix":matrix})).unwrap();
    assert_eq!(result["jobs"][0]["status"], "pending", "{result}");
    assert_eq!(session.project(), &before);
    assert_eq!(state, (session.has_unsaved_changes(), session.can_undo()));
    assert!(session.source().is_none());
    run(&mut session, "transport.setTempo", json!({"bpm":32})).unwrap();
    drop(session);
    let mut other = Session::new(blank_project());
    let result = run(&mut other, "queue.run", json!({})).unwrap();
    assert_eq!(result["jobs"][0]["status"], "finished", "{result}");
    let audio = suhina_media::decode_file(&dir.join("outputs/Drums.wav")).unwrap();
    assert_eq!(audio.frames(), 1024);
    assert!(audio.samples.iter().any(|s| *s != 0.0));
    for (command, args) in [
        ("queue.add", json!({"path":"x"})),
        ("queue.add", json!({"matrix":[],"path":"x"})),
        ("queue.edit", json!({"job":999})),
        ("queue.list", json!({"job":1})),
        ("queue.remove", json!({"job":"one"})),
        ("queue.move", json!({"job":1,"index":99})),
        ("queue.cancel", json!({"job":1})),
        ("queue.retry", json!({"job":1})),
        ("queue.relink", json!({"job":1,"source":"missing"})),
        ("queue.duplicate", json!({"job":1})),
    ] {
        assert!(run(&mut other, command, args).is_err(), "{command}");
    }
    run(&mut other, "queue.remove", json!({"job":1})).unwrap();
    assert_eq!(run(&mut other, "queue.list", json!({})).unwrap()["jobs"], json!([]));
}
