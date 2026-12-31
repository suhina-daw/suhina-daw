// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! `suhina-cli preset check`: whether preset files can be shared (`docs/spec/preset-rules.md`), and
//! `suhina-cli preset <command>`: the person's presets and collections (`docs/spec/presets.md`).
//! The files to check may come from anyone, so nothing here follows a link or reads past the size limit,
//! and nothing a file or its name holds is printed as it is.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use serde_json::Value;
use suhina_device_registry::{MAX_SHARED_PRESET_BYTES, MAX_SHARED_PRESETS, check_shared_preset, printable};

const USAGE: &str = "usage: suhina-cli preset check [--no-file-limit] <file or folder>...
       suhina-cli preset [--library <folder>] <command> ['<parameters as JSON>']";
/// The ending of the files a folder is searched for.
const ENDING: &str = ".preset.suhina";
/// What is said of a link: it could lead out of what was sent.
const LINK: &str = "is a link, not a preset file";

/// `preset <command>`, such as `collection.list`: runs one of the commands that change or read the
/// person's presets on their library, as the window does, and prints its answer as JSON. `None`
/// when `args` ask for something else.
fn library_command(args: &[String]) -> Option<Result<Value, String>> {
    let (library, rest) = match args {
        [option, folder, rest @ ..] if option == "--library" => (Some(PathBuf::from(folder)), rest),
        rest => (None, rest),
    };
    let (id, params) = match rest {
        [id] => (id, "{}"),
        [id, params] => (id, params.as_str()),
        _ => return None,
    };
    if !(id.starts_with("preset.") || id.starts_with("collection.")) {
        return None;
    }
    // What a trial or an undo works on ends with the program.
    if !suhina_session::library_preset_commands().any(|known| known == id) || id.ends_with("do") {
        let ids: Vec<&str> = suhina_session::library_preset_commands().filter(|known| !known.ends_with("do")).collect();
        return Some(Err(format!("no command {}; there are {}", printable(id), ids.join(", "))));
    }
    let run = || {
        let params: Value = serde_json::from_str(params).map_err(|e| format!("the parameters are not JSON: {e}"))?;
        // Another library has none of the pins and tags the app keeps for the person's own.
        let data = if library.is_some() { None } else { suhina_plugins::library::data_folder() };
        let mut projects = crate::person_projects(data);
        if let Some(library) = library {
            let folder = std::path::absolute(&library).map_err(|e| format!("{}: {e}", library.display()))?;
            if !folder.is_dir() {
                return Err(format!("{}: no such folder", library.display()));
            }
            projects.set_library_base(folder);
        }
        projects.execute(id, &params).map_err(|e| e.message().to_owned())
    };
    Some(run())
}

/// `preset check`: 0 when every file passes, 1 when one has a fault, 2 when used wrong.
pub(crate) fn preset(args: &[String]) -> ExitCode {
    match library_command(args) {
        Some(Ok(answer)) => {
            println!("{answer:#}");
            return ExitCode::SUCCESS;
        }
        Some(Err(message)) => {
            eprintln!("error: {message}");
            return ExitCode::FAILURE;
        }
        None => {}
    }
    match check(args) {
        Ok((files, faults)) if faults.is_empty() => {
            eprintln!("{files} preset {} can be shared", if files == 1 { "file" } else { "files" });
            ExitCode::SUCCESS
        }
        Ok((_, faults)) => {
            for fault in faults {
                println!("{fault}");
            }
            ExitCode::FAILURE
        }
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::from(2)
        }
    }
}

/// How many files were checked and a line for each fault, or how the command was used wrong.
fn check(args: &[String]) -> Result<(usize, Vec<String>), String> {
    let Some(("check", rest)) = args.split_first().map(|(name, rest)| (name.as_str(), rest)) else {
        return Err(USAGE.into());
    };
    let mut limit = Some(MAX_SHARED_PRESETS);
    let mut found = Found::default();
    let mut given = Vec::new();
    for arg in rest {
        match arg.as_str() {
            "--no-file-limit" => limit = None,
            option if option.starts_with('-') => return Err(format!("unknown option {}\n{USAGE}", printable(option))),
            path => given.push(Path::new(path)),
        }
    }
    if given.is_empty() {
        return Err(USAGE.into());
    }
    for path in given {
        let shown = printable(&path.to_string_lossy());
        let before = found.files.len() + found.faults.len();
        // The parts put together again have no slash at the end, which would lead behind the link.
        if path.components().collect::<PathBuf>().is_symlink() {
            found.faults.push(line(path, "file", LINK));
        } else if path.is_dir() {
            found.search(path, limit);
            if found.files.len() + found.faults.len() == before {
                return Err(format!("{shown}: no {ENDING} file in this folder"));
            }
        } else if path.is_file() {
            found.files.push(path.to_path_buf());
        } else {
            return Err(format!("{shown}: no such file or folder"));
        }
    }
    let Found { files, mut faults } = found;
    if let Some(limit) = limit
        && let Some(over) = files.get(limit)
    {
        faults.push(line(over, "file", &format!("is one too many: at most {limit} presets are shared at once")));
        return Ok((files.len(), faults));
    }
    for path in &files {
        match read(path) {
            Ok(data) => {
                faults.extend(check_shared_preset(&data).iter().map(|fault| line(path, fault.field, &fault.reason)))
            }
            Err(e) => faults.push(line(path, "file", &e.to_string())),
        }
    }
    Ok((files.len(), faults))
}

/// The preset files of the folders given, and what stands in the way of checking one.
#[derive(Default)]
struct Found {
    files: Vec<PathBuf>,
    faults: Vec<String>,
}

impl Found {
    /// Adds the preset files in `folder` and the folders in it, in the order of their names. Files
    /// that are not presets, such as a README, are passed over. Stops past `limit`.
    fn search(&mut self, folder: &Path, limit: Option<usize>) {
        let mut folders = vec![folder.to_path_buf()];
        while let Some(folder) = folders.pop() {
            let entries = std::fs::read_dir(&folder).and_then(|entries| entries.collect::<Result<Vec<_>, _>>());
            let mut entries = match entries {
                Ok(entries) => entries,
                Err(e) => {
                    self.faults.push(line(&folder, "file", &e.to_string()));
                    continue;
                }
            };
            entries.sort_by_key(std::fs::DirEntry::file_name);
            let mut inside = Vec::new();
            for entry in entries {
                let path = entry.path();
                // The entry's own kind: a link is neither a file nor a folder here.
                match entry.file_type() {
                    Ok(kind) if kind.is_symlink() => self.faults.push(line(&path, "file", LINK)),
                    Ok(kind) if kind.is_dir() => inside.push(path),
                    _ if !entry.file_name().to_string_lossy().ends_with(ENDING) => {}
                    Ok(kind) if kind.is_file() => self.files.push(path),
                    Ok(_) => self.faults.push(line(&path, "file", "is not a file")),
                    Err(e) => self.faults.push(line(&path, "file", &e.to_string())),
                }
                if limit.is_some_and(|limit| self.files.len() > limit) {
                    return;
                }
            }
            folders.extend(inside.into_iter().rev());
        }
    }
}

/// One fault, on one line.
fn line(path: &Path, field: &str, reason: &str) -> String {
    format!("{}: {field}: {}", printable(&path.to_string_lossy()), printable(reason))
}

/// The file's bytes, at most one more than a shared preset may have.
fn read(path: &Path) -> std::io::Result<Vec<u8>> {
    let mut data = Vec::new();
    std::fs::File::open(path)?.take(MAX_SHARED_PRESET_BYTES as u64 + 1).read_to_end(&mut data)?;
    Ok(data)
}
