// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! `suhina-cli mcp` reads what the person keeps in the app's data folder.

#![allow(clippy::unwrap_used, clippy::panic)]

use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};

use serde_json::{Value, json};

/// Runs the standalone server on the data folder `data`, runs one command through it and
/// returns the whole answer. Each answer is waited for on the server's output, so nothing here
/// depends on how fast it starts.
fn command_run(data: &std::path::Path, id: &str) -> Value {
    let mut server = Command::new(env!("CARGO_BIN_EXE_suhina-cli"))
        .arg("mcp")
        .env("SUHINA_DATA", data)
        // A root the developer's environment names would win over the data folder's.
        .env_remove("SUHINA_EXTENSIONS")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap_or_else(|e| panic!("could not run suhina-cli: {e}"));
    let mut input = server.stdin.take().unwrap();
    let mut output = BufReader::new(server.stdout.take().unwrap()).lines();
    let mut send = |message: Value| writeln!(input, "{message}").unwrap();
    let mut answer = |id: u64| {
        loop {
            let line = output.next().unwrap_or_else(|| panic!("the server ended before answering {id}")).unwrap();
            let value: Value = serde_json::from_str(&line).unwrap();
            if value["id"] == json!(id) {
                break value;
            }
        }
    };
    send(json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
        "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "Test agent", "version": "1" } } }));
    answer(1);
    send(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
    send(json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {
        "name": "command_run", "arguments": { "id": id, "params": {} } } }));
    let answered = answer(2);
    // The server ends when its input closes.
    drop(input);
    server.wait().unwrap();
    answered
}

/// The standalone server lists the extensions the app keeps, in the data folder's `extensions/`
/// (#1813). The folder holds no manifest, so it is listed with the reason it cannot be used.
#[test]
fn the_extensions_store_is_the_data_folders() {
    let data = std::env::temp_dir().join(format!("suhina-cli-mcp-extensions-{}", std::process::id()));
    let _fresh = std::fs::remove_dir_all(&data);
    std::fs::create_dir_all(data.join("extensions").join("test-pad")).unwrap();

    let answer = command_run(&data, "extensions.list");
    let _clean = std::fs::remove_dir_all(&data);

    let text = answer["result"]["content"][0]["text"].as_str().unwrap_or_else(|| panic!("{answer}"));
    let listed: Value = serde_json::from_str(text).unwrap();
    let ids: Vec<&str> = listed["extensions"].as_array().unwrap().iter().filter_map(|e| e["id"].as_str()).collect();
    assert_eq!(ids, ["test-pad"], "{listed}");
}
