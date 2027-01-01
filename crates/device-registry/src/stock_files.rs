// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Finds the stock presets' files in `presets/` (ADR 0014) for `build.rs`, so adding a preset is
//! adding its file. The crate's tests compile this file too.

use std::path::Path;

/// The ending of every preset file.
const ENDING: &str = ".preset.suhina";

/// A stock preset's file, as the build finds it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct StockFile {
    /// `<device id>/<name>`, the name as [`key_name`] writes it: what pins, recent items and
    /// `device.add {stock}` keep.
    pub key: String,
    /// The file from the repository's root, with forward slashes on every system.
    pub path: String,
}

/// The preset files of the folder `presets`, in the order of their keys, or what is wrong with
/// each file that cannot be one.
pub fn find(presets: &Path) -> Result<Vec<StockFile>, Vec<String>> {
    let mut found = Vec::new();
    let mut faults = Vec::new();
    for (name, is_folder) in entries(presets, "presets", &mut faults) {
        if !is_folder {
            // The folder's README lies here; a preset does not.
            if name.ends_with(ENDING) {
                faults.push(format!("presets/{name}: a preset lies in its device's folder, presets/<device id>/"));
            }
            continue;
        }
        let device = name;
        for (file, is_folder) in entries(&presets.join(&device), &format!("presets/{device}"), &mut faults) {
            if is_folder {
                faults.push(format!("presets/{device}/{file}: a device's folder holds only preset files, no folders"));
            } else {
                found.push((device.clone(), file));
            }
        }
    }
    match keyed(&found) {
        Ok(files) if faults.is_empty() => Ok(files),
        Ok(_) => Err(faults),
        Err(more) => {
            faults.extend(more);
            Err(faults)
        }
    }
}

/// The keys of `files`, each a device's folder and a file in it, in the keys' order whatever
/// order the files came in. A file not named as a preset of its folder's device, one whose name
/// gives no key and two that give the same are refused.
pub fn keyed(files: &[(String, String)]) -> Result<Vec<StockFile>, Vec<String>> {
    let mut keyed = Vec::with_capacity(files.len());
    let mut faults = Vec::new();
    for (device, file) in files {
        let path = format!("presets/{device}/{file}");
        let Some(name) = preset_name(device, file) else {
            faults.push(format!("{path}: a preset in this folder is named <preset name>.{device}{ENDING}"));
            continue;
        };
        let key = key_name(name);
        if key.is_empty() {
            faults.push(format!("{path}: the preset's name needs a letter from a to z or a digit"));
            continue;
        }
        keyed.push(StockFile { key: format!("{device}/{key}"), path });
    }
    keyed.sort();
    for pair in keyed.windows(2) {
        if let [one, other] = pair
            && one.key == other.key
        {
            faults.push(format!("{} and {}: both give the key {}; rename one", one.path, other.path, one.key));
        }
    }
    if faults.is_empty() { Ok(keyed) } else { Err(faults) }
}

/// The preset's name in the name of its file, `<preset name>.<device id>.preset.suhina`.
pub fn preset_name<'a>(device: &str, file: &'a str) -> Option<&'a str> {
    file.strip_suffix(ENDING)?.strip_suffix(device)?.strip_suffix('.').filter(|name| !name.is_empty())
}

/// A preset's name in its key: lower case, with one hyphen for each run of characters other than
/// the letters a to z and the digits, and none at the ends.
fn key_name(name: &str) -> String {
    let lower = name.to_lowercase();
    let words: Vec<&str> = lower.split(|c: char| !c.is_ascii_alphanumeric()).filter(|word| !word.is_empty()).collect();
    words.join("-")
}

/// The names in `folder` and whether each is a folder. Hidden files, which a file manager leaves
/// behind (`.DS_Store`), are passed over; what cannot be read is a fault of `shown`.
fn entries(folder: &Path, shown: &str, faults: &mut Vec<String>) -> Vec<(String, bool)> {
    let listed = match std::fs::read_dir(folder) {
        Ok(listed) => listed,
        Err(e) => {
            faults.push(format!("{shown}: {e}"));
            return Vec::new();
        }
    };
    let mut names = Vec::new();
    for entry in listed {
        let entry = match entry {
            Ok(entry) => entry,
            Err(e) => {
                faults.push(format!("{shown}: {e}"));
                continue;
            }
        };
        match entry.file_name().into_string() {
            Ok(name) if name.starts_with('.') => {}
            Ok(name) => names.push((name, entry.path().is_dir())),
            Err(name) => faults.push(format!("{shown}/{}: the name is not Unicode text", name.display())),
        }
    }
    names
}
