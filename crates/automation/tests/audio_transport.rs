// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Exercise the real tool router, desktop job queue and JSON-RPC transport in memory.
#![allow(clippy::unwrap_used)]
use base64::{Engine as _, engine::general_purpose::STANDARD};
use rmcp::ServiceExt;
use serde_json::{Value, json};
use std::sync::{Arc, mpsc};
use suhina_automation::{AppEndpoints, SuhinaMcp};
use suhina_engine::model::*;
use suhina_session::{Projects, Session};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::oneshot;

fn song() -> Session {
    let mut project = Project {
        tracks: vec![Track { channel: Some(ChannelId(1)), ..Track::new(TrackId(1), "Synth") }],
        channels: vec![Channel::new(ChannelId(1), "Synth")],
        contents: vec![ClipContent {
            linked: false,
            id: ContentId(1),
            name: "A4".into(),
            length: 16.0,
            lanes: vec![ContentLane {
                target: None,
                data: LaneData::Notes(vec![Note::new(0.0, 16.0, 69, 0.8)].into()),
            }]
            .into(),
            extensions: Extensions::default(),
            scale: None,
        }],
        arrangement: Arrangement {
            lanes: vec![ArrangementLane {
                track: Some(TrackId(1)),
                clips: vec![Clip::new(ContentId(1), 0.0, 16.0)],
                ..Default::default()
            }],
            ..Default::default()
        },
        ..Default::default()
    };
    project.assign_ids().unwrap();
    Session::new(project)
}

/// What the app does between the client's requests.
#[derive(Clone, Copy)]
enum Step {
    Enable,
    Disable,
    Play,
}

enum Event {
    Work,
    /// A step, answered once the app has done it.
    Do(Step, oneshot::Sender<()>),
    Done,
}

/// Has the app take `step`, and waits until it has. A request sent before that could be answered
/// first: a wake left over from the last request runs whatever is queued when it comes up, ahead of a
/// step sent after it.
async fn take(events: &mpsc::Sender<Event>, step: Step) {
    let (done, taken) = oneshot::channel();
    events.send(Event::Do(step, done)).unwrap();
    taken.await.unwrap();
}

async fn client(server: SuhinaMcp, events: mpsc::Sender<Event>) {
    let (client, stream) = tokio::io::duplex(4096);
    let server = tokio::spawn(async move {
        server.serve(tokio::io::split(stream)).await.unwrap().waiting().await.unwrap();
    });
    let (read, mut write) = tokio::io::split(client);
    let mut replies = BufReader::new(read).lines();
    let requests = [
        (
            "initialize",
            json!({"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"Audio test","version":"1"}}),
        ),
        ("tools/list", json!({})),
        ("tools/call", json!({"name":"audio_listen","arguments":{}})),
        ("tools/call", json!({"name":"command_run","arguments":{"id":"audio.analyze","params":{"seconds":0.5}}})),
        ("tools/call", json!({"name":"audio_listen","arguments":{"seconds":5.0}})),
        ("tools/call", json!({"name":"audio_listen","arguments":{"clip":"A4","seconds":0.5}})),
        ("tools/call", json!({"name":"audio_listen","arguments":{"sample":"../outside.wav"}})),
        ("tools/call", json!({"name":"audio_listen","arguments":{"track":"Synth","seconds":0.1}})),
        ("tools/call", json!({"name":"command_run","arguments":{"id":"audio.analyze","params":{"seconds":0.5}}})),
        ("tools/call", json!({"name":"audio_listen","arguments":{"clip":"A4","seconds":0.5}})),
        ("tools/call", json!({"name":"agent_knowledge","arguments":{"query":"HOUSE drums"}})),
        ("tools/call", json!({"name":"command_list","arguments":{"filter":"clip."}})),
        ("tools/call", json!({"name":"audio_listen","arguments":{"recent":true}})),
        ("tools/call", json!({"name":"audio_listen","arguments":{"recent":true,"seconds":0.1}})),
        ("tools/call", json!({"name":"audio_listen","arguments":{"recent":true,"track":"Synth"}})),
        ("tools/call", json!({"name":"audio_listen","arguments":{"recent":true,"start":0}})),
        ("tools/call", json!({"name":"audio_listen","arguments":{"before":1}})),
        ("tools/call", json!({"name":"audio_listen","arguments":{"recent":true,"before":30}})),
        ("tools/call", json!({"name":"audio_listen","arguments":{"recent":true,"seconds":5}})),
        ("tools/call", json!({"name":"audio_listen","arguments":{"recent":true}})),
    ];
    for (id, (method, params)) in requests.into_iter().enumerate() {
        if id == 13 {
            take(&events, Step::Play).await;
        } else if id == 19 {
            take(&events, Step::Disable).await;
            take(&events, Step::Enable).await;
        } else if id == 4 {
            take(&events, Step::Enable).await;
        } else if id == 9 {
            take(&events, Step::Disable).await;
        }
        let request = json!({"jsonrpc":"2.0","id":id,"method":method,"params":params});
        write.write_all(format!("{request}\n").as_bytes()).await.unwrap();
        let reply: Value = serde_json::from_str(&replies.next_line().await.unwrap().unwrap()).unwrap();
        assert_eq!(reply["id"], id);
        assert!(reply.get("error").is_none(), "{reply}");
        let result = &reply["result"];
        let content = &result["content"];
        if !matches!(id, 5 | 7 | 13) {
            assert!(!content.as_array().is_some_and(|blocks| blocks.iter().any(|b| b["type"] == "audio")));
        }
        match id {
            0 => write.write_all(b"{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n").await.unwrap(),
            1 => assert!(result["tools"].as_array().unwrap().iter().any(|t| t["name"] == "audio_listen")),
            3 | 8 => {
                let metrics: Value = serde_json::from_str(content[0]["text"].as_str().unwrap()).unwrap();
                assert!(metrics["channels"][0]["peak_dbfs"].is_number(), "{metrics}");
            }
            5 => {
                assert!(result.get("structuredContent").is_none());
                let info: Value = serde_json::from_str(content[0]["text"].as_str().unwrap()).unwrap();
                assert_eq!(info["source"]["clip"], "A4");
                assert_eq!(info["seconds"], 0.5);
                assert_eq!(content[1]["type"], "audio", "{}", content[0]);
                assert_eq!(content[1]["mimeType"], "audio/wav");
                let bytes = STANDARD.decode(content[1]["data"].as_str().unwrap()).unwrap();
                let mut wav = hound::WavReader::new(std::io::Cursor::new(bytes)).unwrap();
                assert_eq!(wav.duration(), 24000);
                assert_eq!(wav.spec().channels, 2);
                let samples: Vec<_> = wav.samples::<i16>().step_by(2).map(Result::unwrap).collect();
                let crossings = samples.windows(2).filter(|pair| pair[0] <= 0 && pair[1] > 0).count();
                assert!((219..=221).contains(&crossings), "{crossings}");
            }
            7 => {
                // A text-only client discards audio after a model switch. Its next
                // local measurement must still work without any automatic resend.
                let info: Value = serde_json::from_str(content[0]["text"].as_str().unwrap()).unwrap();
                assert_eq!(info["source"]["track"], "Synth");
                assert_eq!(content[1]["type"], "audio");
            }
            13 => {
                let info: Value = serde_json::from_str(content[0]["text"].as_str().unwrap()).unwrap();
                assert_eq!(info["source"]["recent"], true);
                assert_eq!(info["start_frame"], 4800);
                assert_eq!(info["end_frame"], 9600);
                let bytes = STANDARD.decode(content[1]["data"].as_str().unwrap()).unwrap();
                let mut wav = hound::WavReader::new(std::io::Cursor::new(bytes)).unwrap();
                assert_eq!(wav.duration(), 4800);
                assert!(wav.samples::<i16>().any(|s| s.unwrap() != 0));
            }
            10 => {
                let hits: Value = serde_json::from_str(content[0]["text"].as_str().unwrap()).unwrap();
                assert!(hits["patterns"].as_array().unwrap().iter().any(|p| p["id"] == "house.drums.basic"));
            }
            11 => {
                let list = content[0]["text"].as_str().unwrap();
                for id in ["clip.splitAtTransients", "clip.transients", "clip.warpMarkers"] {
                    assert!(list.contains(id), "{id}");
                }
            }
            _ => assert_eq!(result["isError"], true, "{}", content[0]),
        }
    }
    drop(write);
    drop(replies);
    server.await.unwrap();
}

#[test]
fn approved_client_needs_a_separate_grant_and_gets_a_playable_excerpt() {
    let folder = std::env::temp_dir().join(format!("suhina-audio-test-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let (events, receiver) = mpsc::channel();
    let wake = events.clone();
    let endpoints = AppEndpoints::start(
        &folder,
        Arc::new(move || {
            let _ = wake.send(Event::Work);
        }),
    )
    .unwrap();
    let mut projects = Projects::new();
    projects.set_implicit_tones(true);
    let id = projects.add(song(), None).unwrap();
    let mut engine =
        suhina_engine::Renderer::new(projects.get(id).unwrap().project(), 48000, suhina_session::devices()).unwrap();
    engine.set_implicit_tones(true);
    let server = SuhinaMcp::attached(endpoints.local_host());
    let task = endpoints.runtime().spawn(client(server, events.clone()));
    let done = endpoints.runtime().spawn(async move {
        let result = task.await;
        events.send(Event::Done).unwrap();
        result
    });
    loop {
        match receiver.recv().unwrap() {
            Event::Do(step, done) => {
                match step {
                    Step::Play => {
                        let player = suhina_session::Player::new(engine.controller(), None);
                        projects.get_mut(id).unwrap().attach_player(player);
                        projects.set_mcp_audio(true);
                        engine.process(&mut vec![0.0; 19200]);
                        engine.handle(suhina_engine::LaunchCommand::Stop);
                        engine.process(&mut [0.0; 512]);
                        projects.set_mcp_audio(true);
                    }
                    Step::Enable => projects.set_mcp_audio(true),
                    Step::Disable => projects.set_mcp_audio(false),
                }
                // Nobody waits any more when the client has failed; its panic is what is reported.
                let _ = done.send(());
            }
            Event::Work => {
                endpoints.run_jobs(&mut projects);
            }
            Event::Done => break,
        }
    }
    endpoints.runtime().block_on(done).unwrap().unwrap();
    drop(endpoints);
    let _ = std::fs::remove_dir(&folder);
}
