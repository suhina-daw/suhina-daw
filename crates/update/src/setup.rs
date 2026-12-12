// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Updating through Suhina's Windows installer (`docs/spec/updates.md` › Installing in place,
//! [ADR 0042](../../../docs/decisions/0042-installers.md) › 2). An install the installer made in
//! a folder this user may not write to (Program Files, for all users) cannot be replaced file by
//! file. There the updater downloads the nightly's setup instead, checks it, and starts it as
//! Suhina closes; Windows asks for an administrator, the setup replaces the programs and starts
//! Suhina again.

use std::ffi::OsString;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

/// The uninstaller Inno Setup leaves in the folder it installed into: what tells an installed
/// Suhina from one unpacked from an archive.
pub const UNINSTALLER: &str = "unins000.exe";

/// The folder in the user's temporary folder the setup is downloaded to: the program's own
/// folder cannot be written to, which is why the setup is needed.
const DOWNLOADS: &str = "suhina-setup-download";

/// The name the downloaded setup gets; Windows runs it by its extension.
const FILE: &str = "suhina-setup.exe";

/// What the setup is started with: its progress window and no questions, the mode and folder of
/// the install it replaces (given, not left to what the registry remembers), and the parameter
/// `packaging/windows/suhina.iss` starts Suhina again for.
pub const SWITCHES: [&str; 5] = ["/SILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/ALLUSERS", "/RELAUNCH=1"];

/// A downloaded, checked setup that runs when Suhina restarts.
struct Waiting {
    setup: PathBuf,
    dir: PathBuf,
    /// Kept open so no other program can write to, replace or delete the checked file before it
    /// runs with an administrator's rights.
    _held: File,
}

static WAITING: Mutex<Option<Waiting>> = Mutex::new(None);

/// Whether the programs in `dir` were put there by the installer.
pub fn installed(dir: &Path) -> bool {
    dir.join(UNINSTALLER).is_file()
}

/// Whether this user may create files in `dir`: tried, since Windows' permissions cannot be read
/// off a path.
pub fn writable(dir: &Path) -> bool {
    let probe = dir.join(format!(".suhina-write-test-{}", std::process::id()));
    let made = std::fs::OpenOptions::new().write(true).create_new(true).open(&probe).is_ok();
    if made {
        let _removed = std::fs::remove_file(&probe);
    }
    made
}

/// Whether an update of the programs in `dir` goes through the setup: on Windows, an installed
/// Suhina whose folder this user may not write to.
pub fn needed(dir: &Path) -> bool {
    cfg!(windows) && installed(dir) && !writable(dir)
}

/// Where the setup is downloaded to, in a folder of its own that is emptied first.
pub fn download_path() -> Result<PathBuf, String> {
    let folder = std::env::temp_dir().join(DOWNLOADS);
    let _removed = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).map_err(|e| format!("{} cannot be written to: {e}", folder.display()))?;
    Ok(folder.join(FILE))
}

/// Deletes a setup an earlier run downloaded; called once at start.
pub fn clean_up() {
    let _removed = std::fs::remove_dir_all(std::env::temp_dir().join(DOWNLOADS));
}

/// Opens `setup` so that, while the file stays open, other programs can read and run it but not
/// write to it, rename it or delete it. Called before the checksum is taken, so what was checked
/// is what runs.
pub fn hold(setup: &Path) -> Result<File, String> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_SHARE_READ alone: no FILE_SHARE_WRITE, no FILE_SHARE_DELETE.
        options.share_mode(1);
    }
    options.open(setup).map_err(|e| format!("could not open the downloaded setup: {e}"))
}

/// Remembers the checked setup for [`start`]: it updates the programs in `dir`.
pub fn wait_for_restart(setup: PathBuf, dir: PathBuf, held: File) {
    *WAITING.lock().unwrap_or_else(PoisonError::into_inner) = Some(Waiting { setup, dir, _held: held });
}

/// Whether a downloaded setup waits for the restart: the window says "restart to install it".
pub fn waiting() -> bool {
    WAITING.lock().unwrap_or_else(PoisonError::into_inner).is_some()
}

/// Starts the waiting setup, when there is one; `Ok(false)` when there is none and the caller
/// starts Suhina itself. The setup starts Suhina again when it is done.
pub fn start() -> Result<bool, String> {
    let Some(waiting) = WAITING.lock().unwrap_or_else(PoisonError::into_inner).take() else {
        return Ok(false);
    };
    run(&waiting.setup, &waiting.dir).map(|()| true)
}

/// `dir` as the setup's `/DIR=` takes it: without the `\\?\` a canonical Windows path begins with.
pub fn plain(dir: &Path) -> String {
    let text = dir.display().to_string();
    match text.strip_prefix(r"\\?\UNC\") {
        Some(share) => format!(r"\\{share}"),
        None => text.strip_prefix(r"\\?\").map(str::to_string).unwrap_or(text),
    }
}

/// The setup's whole command line after its name: [`SWITCHES`] and the folder, quoted as Inno
/// Setup asks (`/DIR="x:\folder name"`).
pub fn arguments(dir: &Path) -> OsString {
    let mut line = OsString::from(SWITCHES.join(" "));
    line.push(format!(" /DIR=\"{}\"", plain(dir)));
    line
}

#[cfg(windows)]
fn run(setup: &Path, dir: &Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    // A folder name cannot hold a quote on Windows, so the line needs no escaping; `raw_arg`
    // keeps the quotes where Inno Setup reads them.
    std::process::Command::new(setup)
        .raw_arg(arguments(dir))
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("could not start Suhina's setup: {e}"))
}

#[cfg(not(windows))]
fn run(_setup: &Path, _dir: &Path) -> Result<(), String> {
    Err("Suhina's setup is for Windows".to_string())
}

#[cfg(test)]
#[path = "setup_tests.rs"]
mod tests;
