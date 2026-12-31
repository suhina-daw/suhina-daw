// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! `suhina-cli preset check`: its exit codes, its lines, and every stock preset passing it. Each
//! kind of faulty file has its test beside the check (`crates/device-registry`).

#![allow(clippy::unwrap_used, clippy::panic)]

use std::path::{Path, PathBuf};
use std::process::Command;

/// The exit code and standard output of `preset check` on `args`.
fn check(args: &[&Path]) -> (Option<i32>, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_suhina-cli"))
        .args(["preset", "check"])
        .args(args)
        .output()
        .unwrap_or_else(|e| panic!("could not run suhina-cli: {e}"));
    (output.status.code(), String::from_utf8(output.stdout).unwrap())
}

fn stock() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../presets")
}

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("suhina-cli-preset-{name}-{}", std::process::id()));
    let _fresh = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("eq/deeper")).unwrap();
    dir
}

/// CI runs the command over `presets/` here, on every system.
#[test]
fn every_stock_preset_passes() {
    assert_eq!(check(&[Path::new("--no-file-limit"), &stock()]), (Some(0), String::new()));
}

#[test]
fn a_faulty_file_is_told_on_a_line_and_fails() {
    let dir = folder("faulty");
    let good = std::fs::read_to_string(stock().join("eq/Telephone.eq.preset.suhina")).unwrap();
    let (fine, bad) =
        (dir.join("eq/Fine.eq.preset.suhina"), dir.join("eq").join("deeper").join("Bad.eq.preset.suhina"));
    std::fs::write(&fine, &good).unwrap();
    std::fs::write(dir.join("README.md"), "not a preset").unwrap();
    assert_eq!(check(&[&dir]), (Some(0), String::new()), "a README is passed over");

    std::fs::write(&bad, good.replacen("\"effect\"", "\"instrument\"", 1)).unwrap();
    let said = format!("{}: role: is not \"effect\", which EQ is\n", bad.display());
    assert_eq!(check(&[&dir]), (Some(1), said.clone()));
    assert_eq!(check(&[&fine, &bad]), (Some(1), said));
    assert_eq!(check(&[&fine]), (Some(0), String::new()));

    std::fs::write(&bad, "x".repeat(1_000_000)).unwrap();
    assert_eq!(check(&[&bad]), (Some(1), format!("{}: file: is over 60000 bytes\n", bad.display())));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn more_files_than_one_submission_holds_are_refused() {
    let dir = folder("many");
    let good = std::fs::read_to_string(stock().join("eq/Telephone.eq.preset.suhina")).unwrap();
    for n in 0..20 {
        std::fs::write(dir.join(format!("eq/{n:02}.eq.preset.suhina")), &good).unwrap();
    }
    assert_eq!(check(&[&dir]), (Some(0), String::new()));
    std::fs::write(dir.join("eq/20.eq.preset.suhina"), &good).unwrap();
    let (code, said) = check(&[&dir]);
    assert_eq!(code, Some(1));
    assert!(said.contains("20.eq.preset.suhina: file: is one too many: at most 20"), "{said}");
    assert_eq!(check(&[Path::new("--no-file-limit"), &dir]), (Some(0), String::new()));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn used_wrong_it_exits_with_2_and_says_nothing_of_a_file() {
    let dir = folder("empty");
    for args in [vec![], vec![Path::new("--all")], vec![dir.as_path()], vec![Path::new("no-such-file")]] {
        assert_eq!(check(&args), (Some(2), String::new()), "{args:?}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A link could lead out of what was sent, and a file's name can hold what its text cannot.
#[cfg(unix)]
#[test]
fn a_link_is_refused_and_a_files_name_is_safe_to_print() {
    let dir = folder("names");
    std::os::unix::fs::symlink(stock().join("eq/Telephone.eq.preset.suhina"), dir.join("Link.eq.preset.suhina"))
        .unwrap();
    std::fs::write(dir.join("a\n::error::\u{1b}[2J.eq.preset.suhina"), "{}").unwrap();
    let (code, said) = check(&[&dir]);
    assert_eq!(code, Some(1));
    assert_eq!(said.lines().count(), 2, "{said:?}");
    assert!(said.contains("Link.eq.preset.suhina: file: is a link"), "{said:?}");
    assert!(said.contains("a\\u{a}::error::\\u{1b}[2J.eq.preset.suhina: format: "), "{said:?}");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The person's own collections from the command line, on a library of the test's own.
#[test]
fn a_collection_is_made_exported_and_opened_in_another_library() {
    let dir = folder("collection");
    let (first, second) = (dir.join("first"), dir.join("second"));
    let own = first.join("Presets/eq/User/Telephone.eq.preset.suhina");
    std::fs::create_dir_all(own.parent().unwrap()).unwrap();
    std::fs::create_dir_all(&second).unwrap();
    let text = std::fs::read_to_string(stock().join("eq/Telephone.eq.preset.suhina")).unwrap();
    std::fs::write(&own, text).unwrap();
    let run = |library: &Path, id: &str, params: serde_json::Value| {
        let output = Command::new(env!("CARGO_BIN_EXE_suhina-cli"))
            .args(["preset", "--library"])
            .arg(library)
            .args([id, &params.to_string()])
            .output()
            .unwrap();
        let answer: Option<serde_json::Value> = serde_json::from_slice(&output.stdout).ok();
        (output.status.code(), answer.unwrap_or_default(), String::from_utf8(output.stderr).unwrap())
    };
    let (code, made, said) = run(&first, "collection.create", serde_json::json!({ "name": "Night", "presets": [own] }));
    assert_eq!(code, Some(0), "{said}");
    let (_, listed, _) = run(&first, "collection.list", serde_json::json!({}));
    assert_eq!(listed["collections"][0]["name"], "Night");
    let zip = dir.join("Night.collection.zip");
    let (code, _, said) =
        run(&first, "collection.export", serde_json::json!({ "collection": made["collection"], "path": zip }));
    assert_eq!(code, Some(0), "{said}");
    let (code, got, said) = run(&second, "preset.import", serde_json::json!({ "path": zip }));
    assert_eq!(code, Some(0), "{said}");
    assert_eq!(std::fs::read(got["presets"][0].as_str().unwrap()).unwrap(), std::fs::read(&own).unwrap());
    assert_eq!(run(&second, "collection.list", serde_json::json!({})).1["collections"][0]["name"], "Night");

    for (id, params) in [
        ("collection.create", serde_json::json!({ "name": "a/b" })),
        ("collection.nothing", serde_json::json!({})),
        ("preset.undo", serde_json::json!({})),
        ("preset.try", serde_json::json!({ "track": 1 })),
    ] {
        let (code, _, said) = run(&first, id, params);
        assert!(code == Some(1) && said.starts_with("error: "), "{id}: {said}");
    }
    assert_eq!(run(&dir.join("missing"), "collection.list", serde_json::json!({})).0, Some(1));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A link given itself or beside a preset is told, and nothing behind it is looked at.
#[cfg(unix)]
#[test]
fn a_link_is_refused_wherever_it_is() {
    let dir = folder("links");
    let bad = dir.join("elsewhere");
    std::fs::create_dir_all(&bad).unwrap();
    std::fs::write(bad.join("Bad.eq.preset.suhina"), "{}").unwrap();
    let good = dir.join("eq/Good.eq.preset.suhina");
    std::fs::copy(stock().join("eq/Telephone.eq.preset.suhina"), &good).unwrap();
    let (to_file, to_folder) = (dir.join("File.eq.preset.suhina"), dir.join("eq/More"));
    std::os::unix::fs::symlink(&good, &to_file).unwrap();
    std::os::unix::fs::symlink(&bad, &to_folder).unwrap();
    let said = |link: &Path| format!("{}: file: is a link, not a preset file\n", link.display());
    assert_eq!(check(&[&to_file]), (Some(1), said(&to_file)));
    assert_eq!(check(&[&to_folder]), (Some(1), said(&to_folder)));
    // With the slash a shell completes a folder's name with, the system would look behind the link.
    let slash = |path: &Path| PathBuf::from(format!("{}/", path.display()));
    assert_eq!(check(&[&slash(&to_folder)]), (Some(1), said(&slash(&to_folder))));
    assert_eq!(check(&[&dir.join("eq")]), (Some(1), said(&to_folder)));
    assert_eq!(check(&[&good]), (Some(0), String::new()));

    std::fs::copy(&good, bad.join("Bad.eq.preset.suhina")).unwrap();
    assert_eq!(check(&[&slash(&to_folder)]), (Some(1), said(&slash(&to_folder))), "also when what it leads to is fine");
    assert_eq!(check(&[&slash(&bad)]), (Some(0), String::new()), "a folder of its own");
    std::fs::remove_dir_all(&dir).unwrap();
}
