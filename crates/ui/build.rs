// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Puts the build string the About dialog shows into the environment: the date of the
//! checked-out commit in UTC and its hash to seven characters, `20261016+a15ad35`, as
//! `SUHINA_BUILD`, the form a nightly's version ends in (docs/releasing.md › Nightly). Where
//! there is no git (a source export) it is `unknown`, and a release build may set the
//! environment itself, which this takes over what nothing else says.
//!
//! Watch HEAD and the refs it can point to, including the shared refs of a linked worktree.

use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=SUHINA_BUILD");
    // Cargo treats a missing watched file as changed on every build. Fresh CI checkouts
    // often have no packed-refs. Packing loose refs also changes the refs directory.
    for name in ["HEAD", "refs", "packed-refs"] {
        if let Some(path) = git_line(&["rev-parse", "--git-path", name]).map(PathBuf::from)
            && path.exists()
        {
            println!("cargo:rerun-if-changed={}", path.display());
        }
    }
    // A release build may set the environment itself; that value wins over what git says, and
    // the crate is told which of the two happened (`SUHINA_BUILD_FROM_ENVIRONMENT`), so tests
    // skip the generated form's checks when the value is not the one git gave.
    let from_environment = std::env::var("SUHINA_BUILD").ok().filter(|s| !s.trim().is_empty());
    if from_environment.is_some() {
        println!("cargo:rustc-env=SUHINA_BUILD_FROM_ENVIRONMENT=1");
    }
    let build = match from_environment {
        Some(set) => set,
        None => match (
            // The full hash, cut to seven characters: `--short=7` is a minimum, so a shared
            // prefix would give a longer abbreviation and the format would not hold.
            build_value(&["rev-parse", "HEAD"]).and_then(|hash| hash.get(..7).map(str::to_owned)),
            build_value(&["-c", "log.showSignature=false", "log", "-1", "--date=format-local:%Y%m%d", "--format=%cd"]),
        ) {
            (Some(hash), Some(date)) => format!("{date}+{hash}"),
            _ => String::from("unknown"),
        },
    };
    println!("cargo:rustc-env=SUHINA_BUILD={build}");
}

/// Only the values in the build label are short. A worktree's Git paths can be much longer.
fn build_value(args: &[&str]) -> Option<String> {
    git_line(args).filter(|line| line.len() <= 128)
}

/// One line for a Cargo directive, with dates in UTC.
fn git_line(args: &[&str]) -> Option<String> {
    let out = Command::new("git").args(args).env("TZ", "UTC").output().ok()?;
    if !out.status.success() {
        return None;
    }
    let output = String::from_utf8(out.stdout).ok()?;
    let line = output.trim_end_matches(['\r', '\n']);
    if line.is_empty() || line.contains(['\r', '\n']) { None } else { Some(line.to_owned()) }
}
