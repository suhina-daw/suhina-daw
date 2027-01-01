// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Lists the stock presets: every preset file in `presets/` goes into `stock_presets.rs` in the
//! build's output, which `src/lib.rs` includes, so a new preset is a new file and nothing else
//! (docs/decisions/0014-stock-presets.md). The list is in the keys' order, so every system builds
//! the same one. A file that cannot be a stock preset fails the build with its name; what a file
//! holds is checked by the crate's tests.

use std::fmt::Write;
use std::path::PathBuf;

#[path = "src/stock_files.rs"]
mod stock_files;

/// From this crate's folder.
const PRESETS: &str = "../../presets";

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed=src/stock_files.rs");
    // Cargo looks through the whole folder, so an added, renamed or removed file runs this again.
    println!("cargo::rerun-if-changed={PRESETS}");
    let manifest = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap_or_default());
    let files = match stock_files::find(&manifest.join(PRESETS)) {
        Ok(files) => files,
        Err(faults) => {
            for fault in faults {
                // One line each: what follows a line break would be read as an instruction to Cargo.
                println!("cargo::error={}", fault.replace(['\n', '\r'], " "));
            }
            return;
        }
    };
    let mut list = String::from("[\n");
    for file in files {
        // The path is written from the crate's folder, not this machine's, and the compiler
        // rebuilds the crate when the file it names changes.
        let from_crate = format!("/../../{}", file.path);
        let _ = writeln!(
            list,
            "    ({:?}, {:?}, include_str!(concat!(env!(\"CARGO_MANIFEST_DIR\"), {from_crate:?}))),",
            file.key, file.path
        );
    }
    list.push_str("]\n");
    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap_or_default()).join("stock_presets.rs");
    if let Err(e) = std::fs::write(&out, list) {
        println!("cargo::error={}: {e}", out.display());
    }
}
