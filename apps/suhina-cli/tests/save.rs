// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! `suhina-cli save` writes a Suhina project or a DAWproject copy.

#![allow(clippy::unwrap_used, clippy::panic)]

use std::process::Command;

fn folder(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("suhina-cli-save-{name}-{}", std::process::id()));
    let _fresh = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn save(out: &std::path::Path) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_suhina-cli"))
        .args(["save", "--demo", "-o"])
        .arg(out)
        .output()
        .unwrap_or_else(|e| panic!("could not run suhina-cli: {e}"))
}

#[test]
fn a_dawproject_copy_is_written() {
    let dir = folder("dawproject");
    let out = dir.join("Demo.dawproject");
    let output = save(&out);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let bytes = std::fs::read(&out).unwrap_or_else(|e| panic!("{}: {e}", out.display()));
    assert!(bytes.starts_with(b"PK"), "a zip container");
    let names = String::from_utf8_lossy(&bytes);
    assert!(names.contains("project.xml"), "the container names project.xml");
    let _clean = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_suhina_project_is_written_too() {
    let dir = folder("suhina");
    let out = dir.join("Demo.suhina");
    let output = save(&out);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert!(out.is_file(), "{} was not written", out.display());
    let _clean = std::fs::remove_dir_all(&dir);
}
