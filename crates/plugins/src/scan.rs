// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Finding installed plug-ins (ADR 0006, decision 9).
//!
//! [`standard_folders`] lists where each system keeps plug-ins; users can add folders of their
//! own. [`Catalog::scan`] looks through the folders for plug-in files and reads each new or
//! changed one in a `suhina-plugin-host --scan` process of its own, with a timeout, so a
//! plug-in that crashes or hangs while loading costs its own entry, nothing else. The catalog
//! keeps what it learned, keyed by path, modification time and size, so the next scan reads only
//! what changed. A failure may be passing (a plug-in that waits on another process of its vendor
//! while loading), so files that fail are read once more, one at a time, at the end of the same
//! scan, and later scans try them again ([`Catalog::scan`]). Two results are settled until the
//! file changes: a file that loads and holds no plug-ins ([`Scanned::NoPlugins`]), and one built
//! only for another processor ([`Scanned::Incompatible`], read from its header by
//! [`crate::arch`] without loading it).
//!
//! CLAP and VST3, and on macOS the Audio Units the system registry lists.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

/// Current work in a background scan.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScanStage {
    /// Walking folders and checking the cache.
    #[default]
    Finding,
    /// Reading files for the first time.
    Reading,
    /// Giving failed files a second chance.
    Retrying,
    /// Querying the system registry.
    AudioUnits,
    /// Writing the catalog.
    Saving,
}

/// One consistent reading of all workers' progress.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScanSnapshot {
    /// What the scanner is doing.
    pub stage: ScanStage,
    /// Files to read, excluding cache hits.
    pub total: usize,
    /// Files with their final result, including failures.
    pub completed: usize,
    /// Of `completed`, the files whose final result is a failure.
    pub failed: usize,
    /// Files the catalog already knew unchanged, not read again.
    pub unchanged: usize,
    /// Files still open in workers, most recently started last.
    pub active: Vec<PathBuf>,
    /// Whole seconds each file in `active` has been open, in the same order.
    pub active_secs: Vec<u64>,
    /// **Stop scan** was pressed: no file starts any more and the open ones are ended.
    pub stopping: bool,
}

/// The files in work and when each started, beside the snapshot the window reads.
#[derive(Default)]
struct ScanState {
    shown: ScanSnapshot,
    since: Vec<Instant>,
}

/// Shared by a scan's workers and polled by the window, which may also stop the scan.
#[derive(Default)]
pub struct ScanProgress {
    state: std::sync::Mutex<ScanState>,
    stop: std::sync::atomic::AtomicBool,
}

impl ScanProgress {
    fn state(&self) -> std::sync::MutexGuard<'_, ScanState> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Read without holding the lock while painting.
    pub fn snapshot(&self) -> ScanSnapshot {
        let state = self.state();
        let mut shown = state.shown.clone();
        shown.active_secs = state.since.iter().map(|at| at.elapsed().as_secs()).collect();
        shown.stopping = self.stopped();
        shown
    }

    /// Start a batch after discovery.
    pub fn begin(&self, total: usize) {
        *self.state() = ScanState {
            shown: ScanSnapshot { total, stage: ScanStage::Reading, ..Default::default() },
            since: Vec::new(),
        };
    }

    /// How many files the catalog already knew unchanged.
    pub(crate) fn unchanged(&self, files: usize) {
        self.state().shown.unchanged = files;
    }

    pub(crate) fn stage(&self, stage: ScanStage) {
        self.state().shown.stage = stage;
    }

    /// Track a file until this attempt ends.
    pub fn started(&self, file: &Path, retry: bool) {
        let mut state = self.state();
        state.shown.stage = if retry { ScanStage::Retrying } else { ScanStage::Reading };
        state.shown.active.push(file.to_owned());
        state.since.push(Instant::now());
    }

    /// A first failure stays pending until the serial retry finishes.
    pub fn finished(&self, file: &Path, final_result: bool) {
        let mut state = self.state();
        if let Some(index) = state.shown.active.iter().position(|p| p == file) {
            state.shown.active.remove(index);
            if index < state.since.len() {
                state.since.remove(index);
            }
        }
        if final_result {
            state.shown.completed += 1;
        }
    }

    /// A file's final result was a failure ([`Self::finished`] counts it as completed).
    pub fn failed(&self) {
        self.state().shown.failed += 1;
    }

    /// Asks the scan to stop: no file starts any more, the open ones are ended, and what was
    /// read so far is kept. The files not read stay as the catalog knew them.
    pub fn stop(&self) {
        self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
    }

    /// Whether [`Self::stop`] was asked.
    pub fn stopped(&self) -> bool {
        self.stop.load(std::sync::atomic::Ordering::Relaxed)
    }
}

/// The line the host prints its scan result on; anything else a plug-in prints is ignored.
pub const SCAN_MARKER: &str = "SUHINA-SCAN ";

/// The answer on `line` after [`SCAN_MARKER`], wherever on the line the marker is: a plug-in
/// that prints its own text without a line break (Universal Audio's VST2 plug-ins do) leaves it
/// before the marker on the same line.
pub fn scan_answer_in(line: &str) -> Option<&str> {
    line.find(SCAN_MARKER).and_then(|at| line.get(at + SCAN_MARKER.len()..))
}
/// Folder levels a scan goes down.
const MAX_DEPTH: usize = 8;
/// Plug-in files one scan looks at, at most.
const MAX_FILES: usize = 10_000;
/// Bytes of a scanner's output read, at most.
const MAX_OUTPUT: u64 = 4 * 1024 * 1024;
/// The saved catalog's format. A catalog saved in another one is dropped and everything is read
/// again, except one saved in 2 to 6, which is read (2: plug-ins list what they replace; 3: entries
/// keep when they were last read, and a file that holds no plug-ins is kept as such; 4: a VST3
/// plug-in says whether it supports ARA, so the VST3 files of an older catalog are read again;
/// 5: ambiguous ARA marks from 4 are cleared and those VST3 files are read again; 6: incompatible
/// VST3 entries are read again so Linux bundles cached under the old folder lookup are settled anew;
/// 7: a VST2 effect says whether it is mono or stereo, so the VST2 files of an older catalog are
/// read again).
const CATALOG_VERSION: u64 = 7;
/// How often a later scan tries again a file that hung: a hang costs its whole timeout each
/// time, so a plug-in that always hangs slows down one scan a day, not every scan.
pub const HANG_RETRY: Duration = Duration::from_secs(24 * 60 * 60);
/// How long the Audio Unit registry scan may take. Asking a Mac with many installed units for
/// each component's configuration is slower than reading one file, so it is not held to a
/// per-file timeout.
pub const AU_SCAN_TIMEOUT: Duration = Duration::from_secs(120);
/// Why a file gave [`Scanned::NoPlugins`], in words.
pub const NO_PLUGINS: &str = "the file holds no plug-ins";
/// The catalog's row for a registry scan that did not answer, so the manager can say so.
const AU_REGISTRY_PATH: &str = "au:registry";
/// How every hang reason starts ([`hung_message`]).
const HUNG: &str = "hung: ";
/// Longest failure reason kept; a loader's message can list every path it tried.
const MAX_REASON: usize = 240;

/// A plug-in's format: what kind of file holds it and how the host loads it. Every place that
/// names, shows or filters by a format goes through this one list, so a new format (Audio
/// Units, say) is one more variant here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum PluginFormat {
    Vst3,
    Vst2,
    Clap,
    Au,
}

impl PluginFormat {
    /// Every format, in the order a list of them shows.
    pub const ALL: [PluginFormat; 4] = [Self::Vst2, Self::Vst3, Self::Clap, Self::Au];

    /// The name it is saved and given as: `vst3`, `vst2`, `clap` or `au`.
    pub fn name(self) -> &'static str {
        match self {
            Self::Vst3 => "vst3",
            Self::Vst2 => "vst2",
            Self::Clap => "clap",
            Self::Au => "au",
        }
    }

    /// The name it is shown as: `VST3`, `VST2`, `CLAP` or `AU`.
    pub fn label(self) -> &'static str {
        match self {
            Self::Vst3 => "VST3",
            Self::Vst2 => "VST2",
            Self::Clap => "CLAP",
            Self::Au => "AU",
        }
    }

    /// The format [`PluginFormat::name`] gives `text`.
    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|f| f.name() == text)
    }

    /// Whether this system hosts it: Audio Units are macOS only.
    pub fn supported(self) -> bool {
        self != Self::Au || cfg!(target_os = "macos")
    }
}

/// The plug-in formats a folder can be scanned for. Suhina hosts CLAP, VST3 and — behind the
/// host's `vst2` feature (ADR 0022) — VST2. Audio Unit component folders are listed too, but
/// they are not walked: macOS's registry is the source of Audio Units (ADR 0041), and an AU
/// folder is the switch that asks for them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FolderFormat {
    /// Every format found in files: CLAP, VST3 and VST2.
    #[default]
    Any,
    Vst3,
    Clap,
    Vst2,
    /// One of the standard Audio Unit component folders. No file walk: while one is on, a scan
    /// asks the system registry for Audio Units.
    Au,
}

impl FolderFormat {
    /// The formats a user can add a folder for, in the order the page offers them. An Audio Unit
    /// folder is not walked: it switches the registry scan for Audio Units.
    pub const ADDABLE: [FolderFormat; 5] = [Self::Any, Self::Vst3, Self::Clap, Self::Vst2, Self::Au];

    /// The name it is saved and given as: `any`, `vst3`, `clap`, `vst2` or `au`.
    pub fn name(self) -> &'static str {
        match self {
            Self::Any => "any",
            Self::Vst3 => "vst3",
            Self::Clap => "clap",
            Self::Vst2 => "vst2",
            Self::Au => "au",
        }
    }

    /// The format [`FolderFormat::name`] gives `text`, for a folder the user added.
    pub fn parse(text: &str) -> Option<Self> {
        Self::ADDABLE.into_iter().find(|f| f.name() == text)
    }

    /// Whether this system hosts it: an Audio Unit folder is macOS only.
    pub fn supported(self) -> bool {
        self != Self::Au || cfg!(target_os = "macos")
    }

    /// Whether a file named like `path` is a plug-in of this format. A VST2 plug-in is a
    /// `.vst` bundle on macOS, a `.dll` on Windows and a `.so` on Linux. A `.dll` or a `.so` can
    /// be any library, and loading one runs its code, so only a folder for VST2 takes those;
    /// a folder for every format takes the `.vst` bundles, which are nothing else. An Audio
    /// Unit folder takes no files at all.
    fn takes(self, path: &Path) -> bool {
        match self {
            Self::Any => has_extension(path, "clap") || is_vst3(path) || (cfg!(target_os = "macos") && is_vst2(path)),
            Self::Vst3 => is_vst3(path),
            Self::Clap => has_extension(path, "clap"),
            Self::Vst2 => is_vst2(path),
            Self::Au => false,
        }
    }
}

/// `why` as kept and shown: its first line, at most [`MAX_REASON`] characters.
pub fn short_reason(why: &str) -> String {
    let line = why.lines().next().unwrap_or_default().trim();
    match line.char_indices().nth(MAX_REASON) {
        Some((cut, _)) => format!("{}…", &line[..cut]),
        None => line.to_string(),
    }
}

/// One plug-in a file holds.
#[derive(Debug, Clone, PartialEq)]
pub struct PluginInfo {
    /// The file (or bundle) that holds it.
    pub path: PathBuf,
    /// The plug-in's own stable id, such as `com.example.synth`.
    pub id: String,
    pub name: String,
    pub vendor: String,
    pub version: String,
    /// What it is, in the format's words (`audio-effect`, `instrument`, `stereo`, …).
    pub features: Vec<String>,
    /// Class ids (32 hex digits) of older plug-ins this one says it replaces and opens the
    /// saved state of: a VST3 plug-in's compatibility list (`moduleinfo.json` or
    /// `IPluginCompatibility`), which may name VST2 plug-ins by their derived class id
    /// ([`crate::matching::vst2_class_id`]).
    pub replaces: Vec<String>,
    /// The plug-in can edit clips over ARA ([ADR 0033](../../../docs/decisions/0033-ara-hosting.md)):
    /// its VST3 module declares an [`ARA_FACTORY_CLASS`] paired with it ([`pair_ara`]).
    pub ara: bool,
}

impl PluginInfo {
    /// Its format's name: `vst3`, `vst2`, `clap` or `au` ([`PluginInfo::plugin_format`]).
    pub fn format(&self) -> &'static str {
        self.plugin_format().name()
    }

    /// Its format, from the file's extension, the `au:` path an Audio Unit's registry entry
    /// carries, or the name of a plug-in built into the host for tests.
    pub fn plugin_format(&self) -> PluginFormat {
        let path = self.path.display().to_string();
        if path.starts_with("test:") {
            return match path.as_str() {
                "test:vst3" | "test:vst3-mix" | "test:vst3-mono" | "test:vst3-gate" | "test:vst3-late"
                | "test:vst3-announce" => PluginFormat::Vst3,
                "test:vst2" => PluginFormat::Vst2,
                _ => PluginFormat::Clap,
            };
        }
        if is_audio_unit_path(&self.path) {
            PluginFormat::Au
        } else if is_vst3(&self.path) {
            PluginFormat::Vst3
        } else if is_vst2(&self.path) {
            PluginFormat::Vst2
        } else {
            PluginFormat::Clap
        }
    }

    /// How the host is asked to load it (`clap:<file>#<id>`, `vst3:<file>#<id>` or an Audio
    /// Unit's `au:<type>/<subtype>/<manufacturer>`). A plug-in built into the host for tests
    /// has its name as its file (`test:vst3`) and is loaded by it.
    pub fn spec(&self) -> String {
        let path = self.path.display().to_string();
        if path.starts_with("test:") || is_audio_unit_path(&self.path) {
            return path;
        }
        format!("{}:{}#{}", self.format(), path, self.id)
    }

    /// A dedicated build. CLAP features can describe several supported layouts at once.
    pub fn build_inputs(&self) -> Option<u8> {
        let says = |word: &str| self.features.iter().any(|f| f.eq_ignore_ascii_case(word));
        if says("surround") || says("ambisonic") {
            return None;
        }
        match (says("mono"), says("stereo")) {
            (true, false) => Some(1),
            (false, true) => Some(2),
            _ => None,
        }
    }

    pub fn is_instrument(&self) -> bool {
        self.features.iter().any(|f| f.to_ascii_lowercase().contains("instrument"))
    }

    fn product(&self) -> (PluginFormat, &str, &str, bool) {
        (self.plugin_format(), &self.vendor, &self.name, self.is_instrument())
    }

    pub(crate) fn is_stereo_build_of(&self, other: &Self) -> bool {
        self.build_inputs() == Some(2) && self.product() == other.product()
    }

    fn list_name(&self, has_other: impl Fn(u8) -> bool) -> String {
        match self.build_inputs() {
            Some(1) if has_other(2) => format!("{} (Mono)", self.name),
            Some(2) if has_other(1) => format!("{} (Stereo)", self.name),
            _ => self.name.clone(),
        }
    }
}

/// An Audio Unit as the registry scan describes it: the catalog's plug-in entry, the bundle
/// that installs it when the system gives one (for **Show in folder**), and why it cannot load
/// here when it is built for another processor.
#[derive(Debug, Clone, PartialEq)]
pub struct ScannedAu {
    pub plugin: PluginInfo,
    pub bundle: Option<PathBuf>,
    pub incompatible: Option<String>,
}

/// Whether `path` is an Audio Unit's synthetic catalog path: an AUv2 `au:<triple>` or an AUv3
/// `au3:<triple>`. Neither is a file to walk or load.
pub fn is_audio_unit_path(path: &Path) -> bool {
    let path = path.to_string_lossy();
    path.starts_with("au:") || path.starts_with("au3:")
}

fn has_extension(path: &Path, extension: &str) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case(extension))
}

fn is_vst3(path: &Path) -> bool {
    has_extension(path, "vst3")
}

/// A VST2 plug-in: a `.vst` bundle (macOS), a `.dll` (Windows) or a `.so` (Linux) — the
/// shape of this system only.
pub fn is_vst2(path: &Path) -> bool {
    let extension = if cfg!(target_os = "macos") {
        "vst"
    } else if cfg!(windows) {
        "dll"
    } else {
        "so"
    };
    has_extension(path, extension)
}

/// What reading one file gave.
#[derive(Debug, Clone, PartialEq)]
pub enum Scanned {
    Plugins(Vec<PluginInfo>),
    /// The scanner loaded the file and it holds no audio plug-ins (an empty file, or a library
    /// that is not one). Settled: not read again while the file is unchanged, and not listed
    /// among the failures.
    NoPlugins,
    /// The file's code is built only for another processor (its header says so), so it never
    /// loads here: the reason in words ([`crate::arch::reason`]). Settled like
    /// [`Scanned::NoPlugins`], but listed, so the user knows why the plug-in is not offered.
    Incompatible(String),
    /// Why the file gave no plug-ins: it crashed, hung, or could not be loaded. Tried again by
    /// later scans, since the reason may be passing.
    Failed(String),
}

/// One file in the catalog.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub path: PathBuf,
    /// The bundle that installs the Audio Unit, when the registry gives one.
    pub bundle: Option<PathBuf>,
    /// Modification time (seconds since 1970) and size when it was read.
    pub modified: u64,
    pub size: u64,
    pub scanned: Scanned,
    /// When it was last read (seconds since 1970; 0 when not known).
    pub tried: u64,
}

// Zero is a valid modification time, including for files stamped before the epoch.
const RESCAN: u64 = u64::MAX;

impl Entry {
    /// Whether a scan at `now` (seconds since 1970) reads this unchanged file again: a failure
    /// may be passing, so it is, except a hang tried less than [`HANG_RETRY`] ago.
    fn retry_due(&self, now: u64) -> bool {
        match &self.scanned {
            Scanned::Failed(why) => !is_hang(why) || now.saturating_sub(self.tried) >= HANG_RETRY.as_secs(),
            Scanned::Plugins(_) | Scanned::NoPlugins | Scanned::Incompatible(_) => false,
        }
    }
}

/// What a scan did.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Report {
    /// Files read for the first time or again because they changed.
    pub read: Vec<PathBuf>,
    /// Files whose plug-ins failed to load (read in this scan), after the second try.
    pub failed: Vec<(PathBuf, String)>,
    /// Files that failed in the first pass and were read once more, one at a time.
    pub retried: Vec<PathBuf>,
    /// Files read in this scan that hold no plug-ins ([`Scanned::NoPlugins`]).
    pub ignored: Vec<PathBuf>,
    /// Files read in this scan that are built for another processor, and why
    /// ([`Scanned::Incompatible`]).
    pub incompatible: Vec<(PathBuf, String)>,
    /// Files no longer there, dropped from the catalog.
    pub removed: Vec<PathBuf>,
    /// Files that had not changed since the last scan and were not tried again.
    pub unchanged: usize,
}

/// Every plug-in file found so far, with what reading it gave.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Catalog {
    // User preferences travel with a session snapshot but live outside the scan cache.
    pub(crate) ara_disabled: std::collections::BTreeSet<String>,
    entries: Vec<Entry>,
}

/// Where this system keeps CLAP, VST3 and VST2 plug-ins (those that exist), the Audio Unit
/// component folders macOS registers (ADR 0041), then the folders in `CLAP_PATH`.
pub fn standard_folders() -> Vec<PathBuf> {
    let env = |name: &str| std::env::var_os(name).map(PathBuf::from);
    let mut folders: Vec<PathBuf> = Vec::new();
    if cfg!(windows) {
        for format in ["CLAP", "VST3"] {
            folders.extend(env("COMMONPROGRAMFILES").map(|p| p.join(format)));
            folders.extend(env("LOCALAPPDATA").map(|p| p.join("Programs").join("Common").join(format)));
        }
        // The VST2 conventions, which no registry holds: the folders installers use.
        folders.extend(env("COMMONPROGRAMFILES").map(|p| p.join("VST2")));
        folders.extend(env("PROGRAMFILES").map(|p| p.join("VSTPlugins")));
        folders.extend(env("COMMONPROGRAMFILES").map(|p| p.join("VSTPlugins")));
        folders.extend(env("PROGRAMFILES").map(|p| p.join("Steinberg").join("VSTPlugins")));
        folders.extend(env("COMMONPROGRAMFILES").map(|p| p.join("Steinberg").join("Shared")));
        // The 32-bit programs' folders, where 32-bit plug-ins are installed, once the 32-bit
        // host is there to load them ([`crate::bridge`]).
        if crate::bridge::host_beside(&crate::library::host_next_to_this_program()).is_file() {
            for format in ["CLAP", "VST3", "VST2", "VSTPlugins"] {
                folders.extend(env("COMMONPROGRAMFILES(X86)").map(|p| p.join(format)));
            }
            folders.extend(env("PROGRAMFILES(X86)").map(|p| p.join("VSTPlugins")));
            folders.extend(env("PROGRAMFILES(X86)").map(|p| p.join("Steinberg").join("VSTPlugins")));
        }
    } else if cfg!(target_os = "macos") {
        for format in ["CLAP", "VST3"] {
            folders.extend(env("HOME").map(|p| p.join("Library/Audio/Plug-Ins").join(format)));
            folders.push(PathBuf::from("/Library/Audio/Plug-Ins").join(format));
        }
        // A VST2 plug-in is a `.vst` bundle, and its folder is named VST.
        folders.extend(env("HOME").map(|p| p.join("Library/Audio/Plug-Ins/VST")));
        folders.push(PathBuf::from("/Library/Audio/Plug-Ins/VST"));
        // Audio Unit components: the standard places an AUv2 is installed. The registry, not a
        // file walk, supplies the units; these folders switch that scan on and off.
        folders.extend(env("HOME").map(|p| p.join("Library/Audio/Plug-Ins/Components")));
        folders.push(PathBuf::from("/Library/Audio/Plug-Ins/Components"));
        // The components macOS ships; the registry lists them too.
        folders.push(PathBuf::from("/System/Library/Components"));
    } else {
        folders.extend(env("HOME").map(|p| p.join(".clap")));
        folders.extend(env("HOME").map(|p| p.join(".vst3")));
        // VST2's: the same libraries, in the vst folders.
        folders.extend(env("HOME").map(|p| p.join(".vst")));
        let system = LINUX_SYSTEM_FOLDERS.iter().map(PathBuf::from).collect::<Vec<_>>();
        // Inside the Flatpak the system's own folders are the runtime's; the computer's are under
        // /run/host, which the Flatpak opens read only (docs/decisions/0042-installers.md › 5).
        if std::path::Path::new("/.flatpak-info").is_file() {
            folders.extend(under_flatpak_host(&system));
        }
        folders.extend(system);
    }
    folders.extend(clap_path_folders());
    folders.retain(|f| f.is_dir());
    folders.dedup();
    folders
}

/// Where CLAP, VST3 and VST2 plug-ins are installed for every user of a Linux computer.
const LINUX_SYSTEM_FOLDERS: [&str; 6] = [
    "/usr/lib/clap",
    "/usr/local/lib/clap",
    "/usr/lib/vst3",
    "/usr/local/lib/vst3",
    "/usr/lib/vst",
    "/usr/local/lib/vst",
];

/// The computer's own `folders` as a Flatpak sees them: under `/run/host`.
fn under_flatpak_host(folders: &[PathBuf]) -> Vec<PathBuf> {
    folders
        .iter()
        .filter_map(|f| f.strip_prefix("/").ok())
        .map(|relative| PathBuf::from("/run/host").join(relative))
        .collect()
}

/// The folders `CLAP_PATH` names.
pub fn clap_path_folders() -> Vec<PathBuf> {
    std::env::var_os("CLAP_PATH").map(|paths| std::env::split_paths(&paths).collect()).unwrap_or_default()
}

/// The plug-in files under `folders`: files or bundle folders named `*.clap` or `*.vst3` (a
/// bundle is not looked into), at most [`MAX_DEPTH`] levels down and [`MAX_FILES`] in all,
/// sorted. A folder that is a symbolic link or junction is looked into like any other (an
/// installer may link a plug-in's folder into the standard one; the depth limit bounds a
/// loop).
pub fn find_files(folders: &[PathBuf]) -> Vec<PathBuf> {
    let folders: Vec<(PathBuf, FolderFormat)> = folders.iter().map(|f| (f.clone(), FolderFormat::Any)).collect();
    find_files_of(&folders)
}

/// [`find_files`] with a format for each folder: only that format's files are taken from it.
/// An Audio Unit folder is not walked: the registry is its source.
pub fn find_files_of(folders: &[(PathBuf, FolderFormat)]) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut pending: Vec<(PathBuf, FolderFormat, usize)> = folders
        .iter()
        .filter(|(_, format)| *format != FolderFormat::Au)
        .map(|(f, format)| (f.clone(), *format, 0))
        .collect();
    while let Some((folder, format, depth)) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(&folder) else { continue };
        for entry in entries.flatten() {
            let path = entry.path();
            if format.takes(&path) {
                found.push(path);
                if found.len() >= MAX_FILES {
                    found.sort();
                    return found;
                }
            } else if depth < MAX_DEPTH && std::fs::metadata(&path).is_ok_and(|m| m.is_dir()) {
                pending.push((path, format, depth + 1));
            }
        }
    }
    found.sort();
    found.dedup();
    found
}

/// Modification time and size of `path` (for a bundle folder, of the folder itself).
fn stamp(path: &Path) -> Option<(u64, u64)> {
    let meta = std::fs::metadata(path).ok()?;
    let modified = meta.modified().ok()?.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    Some((modified, meta.len()))
}

/// Reads `file` in a `host --scan` process, waiting at most `timeout`. `file` may also be a
/// `test:` name the host understands, for tests.
pub fn scan_file(host: &Path, file: &str, timeout: Duration) -> Scanned {
    let host = crate::bridge::host_for_file(host, Path::new(file));
    let child = crate::host_command(&host)
        .args(["--scan", file])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn();
    let mut child = match child {
        Ok(child) => child,
        Err(e) => return Scanned::Failed(format!("could not start the scanner: {e}")),
    };
    let reader = child.stdout.take().map(|stdout| {
        std::thread::spawn(move || {
            let mut text = String::new();
            let _ = stdout.take(MAX_OUTPUT).read_to_string(&mut text);
            text
        })
    });
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(5)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    let output = reader.and_then(|r| r.join().ok()).unwrap_or_default();
    let Some(status) = status else {
        return Scanned::Failed(hung_message(timeout));
    };
    let result = output.lines().rev().find_map(scan_answer_in).and_then(|j| serde_json::from_str::<Value>(j).ok());
    match result {
        Some(value) => parse_scan(&value, file),
        None if status.success() => Scanned::Failed("the scanner gave no answer".into()),
        None => Scanned::Failed(format!("crashed while loading ({status})")),
    }
}

/// Reads the Audio Units macOS has registered with `suhina-plugin-host --scan-au`. Each one
/// gets an `au:<type>/<subtype>/<manufacturer>` entry of its own (an `au3:` one for AUv3), so
/// the manager can scan one again and a project keeps the component it names. Stops the child
/// when `progress` is stopped. `Err(())` means the scan was stopped (the catalog keeps what it
/// knew); `Ok(None)` an answer that is missing or cannot be read leaves the catalog as it was: a
/// later scan asks again.
#[cfg(target_os = "macos")]
fn scan_audio_units_cancellable(
    host: &Path,
    timeout: Duration,
    progress: Option<&ScanProgress>,
) -> Result<Option<Vec<Entry>>, ()> {
    if progress.is_some_and(ScanProgress::stopped) {
        return Err(());
    }
    let child = crate::host_command(host)
        .arg("--scan-au")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn();
    let mut child = match child {
        Ok(child) => child,
        Err(_) => return Ok(None),
    };
    let reader = child.stdout.take().map(|stdout| {
        std::thread::spawn(move || {
            let mut text = String::new();
            let _ = stdout.take(MAX_OUTPUT).read_to_string(&mut text);
            text
        })
    });
    let deadline = Instant::now() + timeout;
    let status = loop {
        if progress.is_some_and(ScanProgress::stopped) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(());
        }
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(5)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    let output = reader.and_then(|r| r.join().ok()).unwrap_or_default();
    if progress.is_some_and(ScanProgress::stopped) {
        return Err(());
    }
    if !status.is_some_and(|status| status.success()) {
        return Ok(None);
    }
    let Some(value) = output.lines().rev().find_map(scan_answer_in) else { return Ok(None) };
    let Some(value) = serde_json::from_str::<Value>(value).ok() else { return Ok(None) };
    Ok(Some(audio_unit_entries(&value)))
}

/// The registry scan's JSON as one catalog entry per Audio Unit.
#[cfg(target_os = "macos")]
fn audio_unit_entries(value: &Value) -> Vec<Entry> {
    let text = |v: &Value, key: &str| v.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
    value
        .get("plugins")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|p| {
            let id = text(p, "id");
            if id.is_empty() {
                return None;
            }
            let path = if id.starts_with("au3:") { id.clone() } else { format!("au:{id}") };
            let plugin = PluginInfo {
                path: PathBuf::from(path),
                id,
                name: text(p, "name"),
                vendor: text(p, "vendor"),
                version: text(p, "version"),
                features: strings(p, "features"),
                replaces: Vec::new(),
                ara: false,
            };
            let path = plugin.path.clone();
            let bundle = text(p, "bundle");
            let incompatible = text(p, "incompatible");
            let scanned = if incompatible.is_empty() {
                Scanned::Plugins(vec![plugin])
            } else {
                Scanned::Incompatible(short_reason(&incompatible))
            };
            Some(Entry {
                path,
                bundle: (!bundle.is_empty()).then(|| PathBuf::from(bundle)),
                modified: 0,
                size: 0,
                scanned,
                tried: 0,
            })
        })
        .collect()
}

/// Audio Units are a macOS format: elsewhere there is no registry to ask.
#[cfg(not(target_os = "macos"))]
fn scan_audio_units_cancellable(
    _host: &Path,
    _timeout: Duration,
    progress: Option<&ScanProgress>,
) -> Result<Option<Vec<Entry>>, ()> {
    if progress.is_some_and(ScanProgress::stopped) { Err(()) } else { Ok(Some(Vec::new())) }
}

/// Why [`scan_file`] gave up on a file: its process did not answer within `timeout` and was
/// ended. Only the scanner's own deadline gives this reason, so a test can tell a hang that was
/// caught from any other failure.
pub fn hung_message(timeout: Duration) -> String {
    format!("{HUNG}no answer within {} s", timeout.as_secs_f32())
}

/// Whether `why` is the reason a hang gives ([`hung_message`]).
pub fn is_hang(why: &str) -> bool {
    why.starts_with(HUNG)
}

/// Seconds since 1970, now.
fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// What the host prints for a scan that found `plugins` (their paths are not printed).
pub fn scan_json(plugins: &[PluginInfo]) -> String {
    let list: Vec<Value> = plugins.iter().map(plugin_json).collect();
    json!({ "plugins": list }).to_string()
}

/// What `suhina-plugin-host --scan-au` prints: each Audio Unit with its bundle, and the ones
/// built for another processor with the reason they cannot load here.
pub fn scan_json_au(found: &[ScannedAu]) -> String {
    let list: Vec<Value> = found
        .iter()
        .map(|au| {
            let mut value = plugin_json(&au.plugin);
            if let Some(bundle) = &au.bundle {
                value["bundle"] = json!(bundle.display().to_string());
            }
            if let Some(reason) = &au.incompatible {
                value["incompatible"] = json!(reason);
            }
            value
        })
        .collect();
    json!({ "plugins": list }).to_string()
}

/// What a scan worker prints for `file`: its plug-ins, or why it has none.
pub fn scan_answer(file: &str, result: Result<&[PluginInfo], &str>) -> String {
    let value = match result {
        Ok(plugins) => json!({ "file": file, "plugins": plugins.iter().map(plugin_json).collect::<Vec<_>>() }),
        Err(message) => json!({ "file": file, "error": message }),
    };
    value.to_string()
}

/// What the host prints for a scan that failed.
pub fn scan_error_json(message: &str) -> String {
    json!({ "error": message }).to_string()
}

fn plugin_json(p: &PluginInfo) -> Value {
    let mut value = json!({
        "id": p.id, "name": p.name, "vendor": p.vendor, "version": p.version, "features": p.features,
        "replaces": p.replaces,
    });
    if p.ara {
        value["ara"] = json!(true);
    }
    value
}

/// The category of a VST3 module's class that makes ARA document controllers (`ARAVST3.h`,
/// `kARAMainFactoryClass`).
pub const ARA_FACTORY_CLASS: &str = "ARA Main Factory Class";

/// Marks the audio classes of one VST3 module that support ARA, given the names of the
/// module's [`ARA_FACTORY_CLASS`] classes. `ARAVST3.h` pairs an ARA factory with the audio
/// processor of the same class name; a module with one of each pairs them whatever their names,
/// as nothing else could be meant.
pub fn pair_ara(plugins: &mut [PluginInfo], ara_classes: &[String]) {
    let names: Vec<_> = plugins.iter().map(|p| p.name.clone()).collect();
    for plugin in plugins {
        plugin.ara = may_edit_clips(&plugin.name, &names, ara_classes);
    }
}

/// A shell can answer IPlugInEntryPoint on every component. Require the same unambiguous
/// factory pairing at load time as at scan time, even if no factory name matches (#1673).
pub fn may_edit_clips(name: &str, audio_classes: &[String], ara_classes: &[String]) -> bool {
    if let ([audio], [_]) = (audio_classes, ara_classes) {
        return audio == name;
    }
    let unique = |classes: &[String]| classes.iter().filter(|s| s.as_str() == name).count() == 1;
    !name.trim().is_empty() && unique(audio_classes) && unique(ara_classes)
}

/// Fills in [`PluginInfo::replaces`] from a VST3 compatibility list: an array of
/// `{ "New": <class id>, "Old": [<class id>, …] }`, the form both `moduleinfo.json` and
/// `IPluginCompatibility` use. Ids that are not 32 hex digits are skipped.
pub fn apply_compatibility(plugins: &mut [PluginInfo], list: &Value) {
    let class_id = |v: &Value| {
        v.as_str().map(str::to_ascii_uppercase).filter(|id| id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit()))
    };
    for entry in list.as_array().into_iter().flatten() {
        let Some(new) = entry.get("New").and_then(class_id) else { continue };
        let old: Vec<String> =
            entry.get("Old").and_then(Value::as_array).into_iter().flatten().filter_map(class_id).collect();
        for plugin in plugins.iter_mut().filter(|p| p.id.eq_ignore_ascii_case(&new)) {
            for id in &old {
                if !plugin.replaces.contains(id) {
                    plugin.replaces.push(id.clone());
                }
            }
        }
    }
}

/// [`apply_compatibility`] from the list's text, as a plug-in writes it. It is read as JSON5,
/// which also takes the trailing commas some lists have; a trailing NUL is ignored and text
/// that cannot be read changes nothing.
pub fn apply_compatibility_text(plugins: &mut [PluginInfo], text: &str) {
    if let Ok(list) = json5::from_str::<Value>(text.trim_end_matches('\0')) {
        apply_compatibility(plugins, &list);
    }
}

/// The strings in the array `value[key]`.
fn strings(value: &Value, key: &str) -> Vec<String> {
    value
        .get(key)
        .and_then(Value::as_array)
        .map(|f| f.iter().filter_map(Value::as_str).map(str::to_string).collect())
        .unwrap_or_default()
}

pub(crate) fn parse_scan(value: &Value, file: &str) -> Scanned {
    if let Some(error) = value.get("error").and_then(Value::as_str) {
        return Scanned::Failed(short_reason(error));
    }
    let Some(list) = value.get("plugins").and_then(Value::as_array) else {
        return Scanned::Failed("the scanner's answer has no plug-ins".into());
    };
    let text = |v: &Value, key: &str| v.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
    let plugins = list
        .iter()
        .filter(|p| !text(p, "id").is_empty())
        .map(|p| PluginInfo {
            path: PathBuf::from(file),
            id: text(p, "id"),
            name: text(p, "name"),
            vendor: text(p, "vendor"),
            version: text(p, "version"),
            features: strings(p, "features"),
            replaces: strings(p, "replaces"),
            ara: p.get("ara").and_then(Value::as_bool).unwrap_or(false),
        })
        .collect::<Vec<_>>();
    if plugins.is_empty() { Scanned::NoPlugins } else { Scanned::Plugins(plugins) }
}

impl Catalog {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// Adds the plug-ins `path` holds as if a scan had read them (plug-ins described some other
    /// way, and tests with the host's own test plug-ins). Replaces what was known about `path`.
    pub fn insert(&mut self, path: PathBuf, plugins: Vec<PluginInfo>) {
        self.entries.retain(|e| e.path != path);
        self.entries.push(Entry {
            path,
            bundle: None,
            modified: 0,
            size: 0,
            scanned: Scanned::Plugins(plugins),
            tried: 0,
        });
    }

    /// Marks the plug-in `spec` ([`PluginInfo::spec`]) as one that edits clips over ARA, as its
    /// host found when it loaded (a scan from before Suhina read ARA, or one that missed it).
    /// Returns whether anything changed.
    pub fn mark_ara(&mut self, spec: &str) -> bool {
        if !self.ara_enabled(spec) {
            return false;
        }
        let mut changed = false;
        for entry in &mut self.entries {
            if let Scanned::Plugins(plugins) = &mut entry.scanned {
                for plugin in plugins.iter_mut().filter(|p| !p.ara && p.spec() == spec) {
                    plugin.ara = true;
                    changed = true;
                }
            }
        }
        changed
    }

    /// Every plug-in the catalog holds. Audio Units are macOS only: a catalog copied from a
    /// Mac offers none of them elsewhere.
    pub fn plugins(&self) -> impl Iterator<Item = &PluginInfo> {
        self.entries
            .iter()
            .filter_map(|e| match &e.scanned {
                Scanned::Plugins(p) => Some(p.iter()),
                Scanned::NoPlugins | Scanned::Incompatible(_) | Scanned::Failed(_) => None,
            })
            .flatten()
            .filter(|plugin| plugin.plugin_format() != PluginFormat::Au || cfg!(target_os = "macos"))
    }

    /// The bundle that installs `plugin`, when the registry named one: for **Show in folder**.
    pub fn bundle_for(&self, plugin: &PluginInfo) -> Option<&Path> {
        self.entries.iter().find(|entry| entry.path == plugin.path).and_then(|entry| entry.bundle.as_deref())
    }

    /// The files whose plug-ins failed to load, with the reason.
    pub fn failed(&self) -> impl Iterator<Item = (&Path, &str)> {
        self.entries.iter().filter_map(|e| match &e.scanned {
            Scanned::Failed(why) => Some((e.path.as_path(), why.as_str())),
            Scanned::Plugins(_) | Scanned::NoPlugins | Scanned::Incompatible(_) => None,
        })
    }

    /// The files built only for another processor, with the reason and the bundle that installs
    /// one (an Audio Unit has a synthetic path, so its install file comes from `bundle`).
    pub fn incompatible(&self) -> impl Iterator<Item = (&Path, &str, Option<&Path>)> {
        self.entries.iter().filter_map(|e| match &e.scanned {
            Scanned::Incompatible(why) => Some((e.path.as_path(), why.as_str(), e.bundle.as_deref())),
            Scanned::Plugins(_) | Scanned::NoPlugins | Scanned::Failed(_) => None,
        })
    }

    /// The files that hold no plug-ins ([`Scanned::NoPlugins`]).
    pub fn ignored(&self) -> impl Iterator<Item = &Path> {
        self.entries.iter().filter(|e| e.scanned == Scanned::NoPlugins).map(|e| e.path.as_path())
    }

    /// The catalog without the plug-ins `off` picks (the ones the user switched off), as
    /// sessions see it: they are not offered, and a project that uses one finds it missing.
    pub fn without(&self, off: impl Fn(&PluginInfo) -> bool) -> Catalog {
        let mut catalog = self.clone();
        for entry in &mut catalog.entries {
            if let Scanned::Plugins(plugins) = &mut entry.scanned {
                plugins.retain(|p| !off(p));
                for plugin in plugins {
                    if plugin.ara && catalog.ara_disabled.contains(&plugin.spec()) {
                        plugin.ara = false;
                    }
                }
            }
        }
        catalog
    }

    /// Whether the user allows this specific class to use ARA.
    pub fn ara_enabled(&self, spec: &str) -> bool {
        !self.ara_disabled.contains(spec)
    }

    /// The plug-in with this id, or else the first whose name matches (ignoring case).
    pub fn find(&self, id_or_name: &str) -> Option<&PluginInfo> {
        self.plugins()
            .find(|p| p.id == id_or_name)
            .or_else(|| self.plugins().find(|p| p.name.eq_ignore_ascii_case(id_or_name)))
    }

    /// Resolve a new insertion. A spec identifies a particular file. Only a bare product
    /// name asks for the default build, and the first matching product still wins.
    pub fn for_insert(&self, query: &str) -> Option<&PluginInfo> {
        if query.contains(':')
            && let Some(plugin) = self.plugins().find(|p| p.spec() == query)
        {
            return Some(plugin);
        }
        let Some(first) = self.find(query) else {
            // A command may use the name copied from the list. Never reinterpret a
            // reported name or an id that happens to end with the same suffix.
            return self.listed_plugins().find(|(_, name)| name.eq_ignore_ascii_case(query)).map(|(p, _)| p);
        };
        if first.id == query || first.build_inputs() != Some(1) {
            return Some(first);
        }
        self.plugins().find(|p| p.is_stereo_build_of(first)).or(Some(first))
    }

    /// The display name for a single entry, such as a browser pin.
    pub fn shown_name(&self, plugin: &PluginInfo) -> String {
        plugin.list_name(|other| {
            let product = plugin.product();
            self.plugins().any(|p| p.build_inputs() == Some(other) && p.product() == product)
        })
    }

    /// Pair builds once for the whole list. The reported name and the spec stay unchanged.
    pub fn listed_plugins(&self) -> impl Iterator<Item = (&PluginInfo, String)> {
        let builds: std::collections::HashSet<_> =
            self.plugins().filter_map(|p| p.build_inputs().map(|n| (p.product(), n))).collect();
        self.plugins().map(move |p| (p, p.list_name(|other| builds.contains(&(p.product(), other)))))
    }

    /// Looks through `folders`, reads new and changed files, and drops files that are gone.
    /// VST3 bundles with a `moduleinfo.json` are read from it; the rest are loaded by
    /// [`scan_pool::default_workers`](crate::scan_pool::default_workers) worker processes, each
    /// file within `timeout` (shells within [`SHELL_TIMEOUT`](crate::scan_pool::SHELL_TIMEOUT)),
    /// and the files that failed are read once more, one at a time
    /// ([`scan_files_retrying`](crate::scan_pool::scan_files_retrying)).
    ///
    /// Unchanged files that failed in an earlier scan are read again too, since the reason may
    /// have passed; one that hung, at most once per [`HANG_RETRY`]. An unchanged file that holds
    /// no plug-ins is not, nor one built for another processor; a file built for another
    /// processor is not loaded at all. When the 32-bit host ([`crate::bridge`]) comes or goes,
    /// the 32-bit files it reads (or read) are read again.
    pub fn scan(&mut self, host: &Path, folders: &[PathBuf], timeout: Duration) -> Report {
        let folders: Vec<(PathBuf, FolderFormat)> = folders.iter().map(|f| (f.clone(), FolderFormat::Any)).collect();
        self.scan_folders(host, &folders, timeout)
    }

    /// [`Catalog::scan`] with a format for each folder ([`find_files_of`]).
    pub fn scan_folders(&mut self, host: &Path, folders: &[(PathBuf, FolderFormat)], timeout: Duration) -> Report {
        self.scan_folders_with_progress(host, folders, timeout, false, &ScanProgress::default())
    }

    /// With `all`, every file is read again (failed ones too), and a file a stopped scan did
    /// not reach keeps what the catalog knew of it.
    pub(crate) fn scan_folders_with_progress(
        &mut self,
        host: &Path,
        folders: &[(PathBuf, FolderFormat)],
        timeout: Duration,
        all: bool,
        progress: &ScanProgress,
    ) -> Report {
        let now = now();
        let files = find_files_of(folders);
        let mut report = Report::default();
        // Stopped while the folders were walked: the catalog stays as it was, with the number of
        // files found recorded as not read.
        if progress.stopped() {
            progress.begin(files.len());
            return report;
        }
        self.entries.retain(|e| {
            // Audio Units come from the system registry, not from a folder the file walk
            // sees; their `au:` or `au3:` entry stays until the next registry scan replaces it.
            let keep = files.contains(&e.path) || is_audio_unit_path(&e.path);
            if !keep {
                report.removed.push(e.path.clone());
            }
            keep
        });
        let mut to_read: Vec<(PathBuf, u64, u64)> = Vec::new();
        let bridge_missing = crate::bridge::missing(host);
        for file in files {
            let Some((modified, size)) = stamp(&file) else { continue };
            let same = self
                .entries
                .iter()
                .find(|e| e.path == file && e.modified != RESCAN && e.modified == modified && e.size == size);
            // The 32-bit host came or went ([`crate::bridge`]): a file settled as built for
            // another processor is read again once it is there to load it, and one read
            // through it is read again once it is gone (and settled as built for another
            // processor), so no 32-bit plug-in is left for the 64-bit host to fail on.
            let bridge_changed = |e: &Entry| match e.scanned {
                Scanned::Incompatible(_) => crate::bridge::bridge_for_file(host, &e.path).is_some(),
                Scanned::Plugins(_) => bridge_missing && crate::arch::incompatible(&e.path).is_some(),
                _ => false,
            };
            if !all && same.is_some_and(|e| !e.retry_due(now) && !bridge_changed(e)) {
                report.unchanged += 1;
                continue;
            }
            to_read.push((file, modified, size));
        }
        progress.begin(to_read.len());
        progress.unchanged(report.unchanged);
        let fresh = read_files(host, to_read, timeout, now, &mut report, progress);
        self.take_in(fresh, &mut report);
        report
    }

    /// Reads the Audio Units macOS has registered (`suhina-plugin-host --scan-au`) and replaces
    /// the catalog's `au:` and `au3:` entries with them. The folders are not involved: the registry is the
    /// source. When the host does not answer the previous entries stay, and a failed
    /// `au:registry` row says so until the next scan.
    pub fn scan_audio_units(&mut self, host: &Path, timeout: Duration) -> Report {
        let progress = ScanProgress::default();
        self.scan_audio_units_with_progress(host, timeout, &progress)
    }

    /// [`Self::scan_audio_units`], ending the registry query when `progress` is stopped; a stopped
    /// scan leaves the Audio Unit entries as they were and adds no failure row.
    pub fn scan_audio_units_with_progress(
        &mut self,
        host: &Path,
        timeout: Duration,
        progress: &ScanProgress,
    ) -> Report {
        let mut report = Report::default();
        match scan_audio_units_cancellable(host, timeout, Some(progress)) {
            Ok(Some(entries)) => {
                self.forget_audio_units();
                self.take_in(entries, &mut report);
            }
            Ok(None) => {
                let path = PathBuf::from(AU_REGISTRY_PATH);
                let reason = format!("the Audio Unit registry scan did not answer within {} s", timeout.as_secs());
                self.entries.retain(|entry| entry.path != path);
                report.failed.push((path.clone(), reason.clone()));
                self.entries.push(Entry {
                    path,
                    bundle: None,
                    modified: 0,
                    size: 0,
                    scanned: Scanned::Failed(reason),
                    tried: 0,
                });
            }
            Err(()) => {}
        }
        report
    }

    /// Drops every file row but keeps the Audio Units a registry scan found, for a full rescan
    /// that must not lose them when the registry does not answer.
    pub fn forget_files_keeping_audio_units(&mut self) {
        self.entries.retain(|entry| is_audio_unit_path(&entry.path));
    }

    /// Drops the Audio Units a registry scan added, for a scan whose AU folders are all
    /// switched off.
    pub fn forget_audio_units(&mut self) {
        self.entries.retain(|entry| !is_audio_unit_path(&entry.path));
    }

    /// Reads `file` again now, whatever the catalog knew of it (the manager's **Scan again** on
    /// one file). `Err` when it is not a plug-in file the catalog lists or it is gone.
    pub fn scan_file_again(&mut self, host: &Path, file: &Path, timeout: Duration) -> Result<Report, String> {
        self.scan_file_again_with_progress(host, file, timeout, &ScanProgress::default())
    }

    /// [`Self::scan_file_again`], counted in `progress` and ended when it is stopped (the file
    /// then keeps what the catalog knew).
    pub fn scan_file_again_with_progress(
        &mut self,
        host: &Path,
        file: &Path,
        timeout: Duration,
        progress: &ScanProgress,
    ) -> Result<Report, String> {
        // An Audio Unit is named by its synthetic `au:` path or by the bundle `plugin.list`
        // shows; both ask the registry again, which gives its architectures and bundle.
        let audio_unit = is_audio_unit_path(file)
            || self
                .entries
                .iter()
                .any(|entry| is_audio_unit_path(&entry.path) && entry.bundle.as_deref() == Some(file));
        if audio_unit {
            if progress.stopped() {
                return Ok(Report::default());
            }
            return Ok(self.scan_audio_units_with_progress(host, timeout.max(AU_SCAN_TIMEOUT), progress));
        }
        if !self.entries.iter().any(|e| e.path == file) {
            return Err(format!("{} is not in the plug-in catalog", file.display()));
        }
        let (modified, size) = stamp(file).ok_or_else(|| format!("{} is gone", file.display()))?;
        let mut report = Report::default();
        let fresh = read_files(host, vec![(file.to_path_buf(), modified, size)], timeout, now(), &mut report, progress);
        self.take_in(fresh, &mut report);
        Ok(report)
    }

    /// Puts what was read into the catalog and the report.
    fn take_in(&mut self, fresh: Vec<Entry>, report: &mut Report) {
        for entry in fresh {
            match &entry.scanned {
                Scanned::Failed(why) => report.failed.push((entry.path.clone(), why.clone())),
                Scanned::Incompatible(why) => report.incompatible.push((entry.path.clone(), why.clone())),
                Scanned::NoPlugins => report.ignored.push(entry.path.clone()),
                Scanned::Plugins(_) => {}
            }
            report.read.push(entry.path.clone());
            match self.entries.iter_mut().find(|e| e.path == entry.path) {
                Some(slot) => *slot = entry,
                None => self.entries.push(entry),
            }
        }
        self.entries.sort_by(|a, b| a.path.cmp(&b.path));
        report.read.sort();
    }

    /// The catalog as JSON, for saving.
    pub fn to_json(&self) -> String {
        let entries: Vec<Value> = self
            .entries
            .iter()
            .map(|e| {
                let mut value = json!({
                    "path": e.path.display().to_string(), "modified": e.modified, "size": e.size, "tried": e.tried,
                });
                if let Some(bundle) = &e.bundle {
                    value["bundle"] = json!(bundle.display().to_string());
                }
                match &e.scanned {
                    Scanned::Plugins(plugins) => {
                        value["plugins"] = plugins.iter().map(plugin_json).collect();
                    }
                    Scanned::NoPlugins => value["plugins"] = json!([]),
                    Scanned::Incompatible(why) => value["incompatible"] = json!(why),
                    Scanned::Failed(why) => value["failed"] = json!(why),
                }
                value
            })
            .collect();
        json!({ "version": CATALOG_VERSION, "entries": entries }).to_string()
    }

    /// A catalog saved by [`Catalog::to_json`]; anything unreadable gives an empty catalog, so
    /// the next scan reads everything again. One saved in version 2 is read: when its entries
    /// were last read is not known, and its "holds no plug-ins" failures are
    /// [`Scanned::NoPlugins`]. In one saved before version 4 the VST3 files that hold plug-ins
    /// count as changed, so the next scan reads them again and learns which support ARA. In one
    /// saved before version 6 the incompatible VST3 files count as changed, so the next scan
    /// reads them again and settles them with the current Linux bundle folder. In one saved before
    /// version 7 the VST2 files that hold plug-ins count as changed, so the next scan reads them
    /// again and learns which effects are mono.
    pub fn from_json(text: &str) -> Self {
        let Ok(value) = serde_json::from_str::<Value>(text) else { return Self::default() };
        let version = value.get("version").and_then(Value::as_u64);
        if !matches!(version, Some(2..=CATALOG_VERSION)) {
            return Self::default();
        }
        let before_ara = version < Some(4);
        let before_linux_bundle = version < Some(6);
        let before_channels = version < Some(7);
        let entries = value
            .get("entries")
            .and_then(Value::as_array)
            .map(|list| {
                list.iter()
                    .filter_map(|e| {
                        let path = PathBuf::from(e.get("path")?.as_str()?);
                        let bundle = e.get("bundle").and_then(Value::as_str).map(PathBuf::from);
                        let mut modified = e.get("modified")?.as_u64()?;
                        let size = e.get("size")?.as_u64()?;
                        let tried = e.get("tried").and_then(Value::as_u64).unwrap_or(0);
                        let incompatible = e.get("incompatible").and_then(Value::as_str);
                        let mut scanned = match e.get("failed").and_then(Value::as_str) {
                            _ if incompatible.is_some() => Scanned::Incompatible(short_reason(incompatible?)),
                            Some(NO_PLUGINS) if version == Some(2) => Scanned::NoPlugins,
                            Some(why) => Scanned::Failed(short_reason(why)),
                            None => match parse_scan(e, &path.display().to_string()) {
                                Scanned::Failed(_) => return None,
                                scanned => scanned,
                            },
                        };
                        if is_vst3(&path)
                            && let Scanned::Plugins(plugins) = &mut scanned
                        {
                            // v4 learned false ARA flags from shell components. Never offer
                            // those before a fresh scan can pair the classes again.
                            if before_ara || (version == Some(4) && plugins.len() > 1 && plugins.iter().any(|p| p.ara))
                            {
                                for plugin in plugins {
                                    plugin.ara = false;
                                }
                                modified = RESCAN;
                            }
                        }
                        if before_linux_bundle && is_vst3(&path) && matches!(scanned, Scanned::Incompatible(_)) {
                            modified = RESCAN;
                        }
                        if before_channels && is_vst2(&path) && matches!(scanned, Scanned::Plugins(_)) {
                            modified = RESCAN;
                        }
                        Some(Entry { path, bundle, modified, size, scanned, tried })
                    })
                    .collect()
            })
            .unwrap_or_default();
        Self { entries, ..Self::default() }
    }
}

/// Reads `files` (path, modification time, size): a file built for another processor is settled
/// from its header, a VST3 bundle with a `moduleinfo.json` is read from it, and the rest are
/// loaded by worker processes, the failures once more one at a time. A 32-bit plug-in is loaded
/// by the 32-bit host beside `host` when it is there ([`crate::bridge`]), and settled as built
/// for another processor when it is not.
fn read_files(
    host: &Path,
    files: Vec<(PathBuf, u64, u64)>,
    timeout: Duration,
    now: u64,
    report: &mut Report,
    progress: &ScanProgress,
) -> Vec<Entry> {
    use crate::scan_pool::module_info;
    let mut fresh: Vec<Entry> = Vec::new();
    let mut native: Vec<(PathBuf, u64, u64)> = Vec::new();
    let mut bridged: Vec<(PathBuf, u64, u64)> = Vec::new();
    let mut bridge_host: Option<PathBuf> = None;
    for (file, modified, size) in files {
        // A stopped scan leaves the rest unread: the next scan reads them.
        if progress.stopped() {
            return fresh;
        }
        let scanned = match crate::arch::incompatible(&file) {
            Some(archs) => match crate::bridge::bridge_for_file(host, &file) {
                Some(bridge) => {
                    bridge_host = Some(bridge);
                    bridged.push((file, modified, size));
                    continue;
                }
                None => Scanned::Incompatible(crate::arch::reason(&archs)),
            },
            None => match module_info(&file) {
                Some(plugins) => Scanned::Plugins(plugins),
                None => {
                    native.push((file, modified, size));
                    continue;
                }
            },
        };
        progress.finished(&file, true);
        fresh.push(Entry { path: file, bundle: None, modified, size, scanned, tried: now });
    }
    load_files(host, native, timeout, now, report, &mut fresh, progress);
    if let Some(bridge) = bridge_host {
        load_files(&bridge, bridged, timeout, now, report, &mut fresh, progress);
    }
    fresh
}

/// Loads `to_load` in `host`'s worker processes ([`read_files`]), into `fresh`.
fn load_files(
    host: &Path,
    to_load: Vec<(PathBuf, u64, u64)>,
    timeout: Duration,
    now: u64,
    report: &mut Report,
    fresh: &mut Vec<Entry>,
    progress: &ScanProgress,
) {
    use crate::scan_pool::{default_workers, scan_files_with_progress, timeout_for};
    if to_load.is_empty() {
        return;
    }
    let names: Vec<String> = to_load.iter().map(|(f, _, _)| f.display().to_string()).collect();
    let (loaded, retried) =
        scan_files_with_progress(host, &names, default_workers(), &|f| timeout_for(f, timeout), progress);
    report.retried.extend(retried.iter().filter_map(|&i| to_load.get(i)).map(|(f, _, _)| f.clone()));
    // A file a stopped scan did not finish gives nothing: the catalog keeps what it knew.
    for ((file, modified, size), scanned) in to_load.into_iter().zip(loaded) {
        let Some(mut scanned) = scanned else { continue };
        if let Scanned::Plugins(plugins) = &mut scanned {
            plugins.iter_mut().for_each(|p| p.path = file.clone());
        }
        fresh.push(Entry { path: file, bundle: None, modified, size, scanned, tried: now });
    }
}

#[cfg(test)]
#[path = "scan_tests.rs"]
mod tests;
