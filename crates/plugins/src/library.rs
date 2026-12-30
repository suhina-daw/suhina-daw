// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The user's plug-in library: the folders they added (each for one format, or for every
//! format Suhina hosts) and the folders switched off, the catalog of what the last scan found,
//! the plug-ins switched off, and how each plug-in is hosted. All are kept as JSON in Suhina's
//! settings folder, so a scan survives a restart and the next one reads only what changed.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{OsStr, OsString};
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Map, Value, json};

use crate::preset_file::PresetType;
use crate::scan::{AU_SCAN_TIMEOUT, Catalog, FolderFormat, PluginInfo, Report, standard_folders};

/// How long loading one plug-in file may take before it counts as hung (shells get longer).
pub const SCAN_TIMEOUT: Duration = Duration::from_secs(30);
/// Folders a user may add.
const MAX_FOLDERS: usize = 256;
const FOLDERS_FILE: &str = "plugin-folders.json";
const CATALOG_FILE: &str = "plugin-catalog.json";
const HOSTING_FILE: &str = "plugin-hosting.json";
const ARA_DISABLED_FILE: &str = "plugin-ara-disabled.json";
const DISABLED_FILE: &str = "plugin-disabled.json";
/// Which plug-in opens a type of preset, where the person chose one.
const PRESETS_FILE: &str = "plugin-presets.json";
/// The plug-ins the user marked as owned, by [`product_key`].
const OWNED_FILE: &str = "plugin-owned.json";

/// What an owned mark names: the product, its vendor and name, not one file of it. A plug-in
/// installed in two formats is owned in both, and a mark outlives an update that moves the file.
pub fn product_key(vendor: &str, name: &str) -> String {
    format!("{vendor}\t{name}")
}
/// Plug-ins whose hosting may be set apart from the default.
const MAX_HOSTING: usize = 4096;
/// Longest hosting file read; a longer one is not Suhina's and is ignored.
const MAX_HOSTING_BYTES: u64 = 1 << 20;
/// Longest plug-in name (its spec) a hosting choice is kept for.
const MAX_SPEC: usize = 4096;

/// A folder scans look in, as the Settings page and `plugin.folders` list it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Folder {
    pub path: PathBuf,
    /// The format of the plug-ins taken from it.
    pub format: FolderFormat,
    /// Scans look in it. A folder switched off stays listed; its plug-ins leave the catalog with
    /// the next scan.
    pub enabled: bool,
    /// One of the system's standard folders: it can be switched off, not removed.
    pub standard: bool,
}

/// The format a standard folder holds, from its name (`…/VST3`, `…/CLAP`, `~/.clap`, the VST2
/// conventions `standard_folders` names, or the Audio Unit `Components` folders).
fn standard_format(path: &Path) -> FolderFormat {
    let name = path.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    match name.trim_start_matches('.') {
        "vst3" => FolderFormat::Vst3,
        "clap" => FolderFormat::Clap,
        "vst" | "vst2" | "vstplugins" | "shared" => FolderFormat::Vst2,
        "components" => FolderFormat::Au,
        _ => FolderFormat::Any,
    }
}

/// The format of the standard folder at `path`. A folder `CLAP_PATH` names is the user's choice
/// of place, so its name says nothing: it is taken for every format, and its `.clap` files found.
fn folder_format(path: &Path, clap_path: &[PathBuf]) -> FolderFormat {
    if clap_path.iter().any(|folder| folder == path) { FolderFormat::Any } else { standard_format(path) }
}

/// Whether a scan asks the registry for Audio Units: the standard folders are on, and an AU
/// folder is on (or none is listed, so there is no switch to turn off).
fn audio_units_on(standard: bool, listed_au: bool, enabled_au: bool) -> bool {
    standard && (enabled_au || !listed_au)
}

/// Which host process a plug-in's instances run in (ADR 0006, decision 2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Hosting {
    /// One process per plug-in file: every instance of every plug-in in the file shares it.
    #[default]
    Binary,
    /// A process of its own for every instance.
    Instance,
    /// One process per vendor: every instance of the vendor's plug-ins shares it.
    Vendor,
}

impl Hosting {
    /// The name it is saved and shown as: `binary`, `instance` or `vendor`.
    pub fn name(self) -> &'static str {
        match self {
            Self::Binary => "binary",
            Self::Instance => "instance",
            Self::Vendor => "vendor",
        }
    }

    /// The hosting [`Hosting::name`] gives `text`.
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "binary" => Some(Self::Binary),
            "instance" => Some(Self::Instance),
            "vendor" => Some(Self::Vendor),
            _ => None,
        }
    }
}

/// The process group ([`crate::Launch::group`]) an instance of `plugin` starts in under
/// `hosting`: its file's (`file:<path>`, shared by every plug-in in the file or shell), its
/// vendor's (`vendor:<name>`, or the file's when the vendor is unknown), or none (a process of
/// its own).
pub fn group_for(hosting: Hosting, plugin: &PluginInfo) -> Option<String> {
    let file = || format!("file:{}", plugin.path.display());
    match hosting {
        Hosting::Binary => Some(file()),
        Hosting::Vendor if plugin.vendor.trim().is_empty() => Some(file()),
        Hosting::Vendor => Some(format!("vendor:{}", plugin.vendor.trim())),
        // An ARA plug-in's instances and the document they edit live in one process
        // (ADR 0033 decision 2), so a choice saved before the plug-in was known to support ARA
        // gives way to the default.
        Hosting::Instance if plugin.ara => Some(file()),
        Hosting::Instance => None,
    }
}

/// Suhina's settings folder: `%APPDATA%\Suhina` on Windows,
/// `~/Library/Application Support/Suhina` on macOS, `$XDG_CONFIG_HOME/suhina` (or
/// `~/.config/suhina`) elsewhere. `None` when the system says nothing about where.
/// While only the folder from before the rename exists (copying it under the new name failed,
/// say because security software stopped the write), that one, so the settings stay readable.
pub fn settings_folder() -> Option<PathBuf> {
    prefer_new(new_settings_folder(), old_settings_folder())
}

/// The settings folder under the program's current name, whether or not it exists yet.
pub fn new_settings_folder() -> Option<PathBuf> {
    settings_folder_named("Suhina")
}

/// The settings folder from before the program was renamed Suhina, under its old name.
pub fn old_settings_folder() -> Option<PathBuf> {
    settings_folder_named("Loopwerk") // rename_suhina: keep
}

fn settings_folder_named(name: &str) -> Option<PathBuf> {
    let env = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    if cfg!(windows) {
        env("APPDATA").map(|p| p.join(name))
    } else if cfg!(target_os = "macos") {
        env("HOME").map(|p| p.join("Library/Application Support").join(name))
    } else {
        let config = env("XDG_CONFIG_HOME").or_else(|| env("HOME").map(|p| p.join(".config")));
        config.map(|p| p.join(name.to_lowercase()))
    }
}

/// The file in the default data folder that names the folder in use, when the person chose one
/// (Settings › Projects and backups › Settings folder). The settings live in that folder, so the
/// choice cannot be one of them.
pub const DATA_POINTER: &str = "data-location.txt";

/// Suhina's data folder, where the desktop app keeps its settings and the browser's
/// `browser.json` and where the CLI reads the same: `SUHINA_DATA`, else the folder
/// [`DATA_POINTER`] in the default one names, else the default ([`default_data_folder`]). The
/// app's `--data-dir` and a move made while it runs come before this, in the app alone.
pub fn data_folder() -> Option<PathBuf> {
    let chosen = std::env::var_os("SUHINA_DATA").filter(|v| !v.is_empty()).map(PathBuf::from);
    resolve_data_folder(chosen, default_data_folder())
}

/// The data folder in use: `chosen` for this run (`SUHINA_DATA`, the app's `--data-dir`), else the
/// folder `default`'s [`DATA_POINTER`] names, else `default`.
pub fn resolve_data_folder(chosen: Option<PathBuf>, default: Option<PathBuf>) -> Option<PathBuf> {
    chosen.or_else(|| default.map(|d| pointed_data_folder(&d).unwrap_or(d)))
}

/// Suhina's folder of the user's app data, where the chosen data folder is named, at the paths
/// the window library (eframe) uses for an app's storage: `%APPDATA%\Suhina\data` on Windows,
/// `~/Library/Application Support/Suhina` on macOS, `$XDG_DATA_HOME/suhina` (or
/// `~/.local/share/suhina`) elsewhere. On Windows it reads the `APPDATA` variable, as
/// [`settings_folder`] does, where eframe asks the system for the roaming app data folder: the
/// two differ only when `APPDATA` is changed or unset. While only the folder from before the
/// rename exists, that one, as the app picks its storage. `None` when the system says nothing
/// about where.
pub fn default_data_folder() -> Option<PathBuf> {
    prefer_new(data_folder_named("Suhina"), data_folder_named("Loopwerk")) // rename_suhina: keep
}

fn data_folder_named(name: &str) -> Option<PathBuf> {
    let env = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    if cfg!(windows) {
        env("APPDATA").map(|p| p.join(name).join("data"))
    } else if cfg!(target_os = "macos") {
        std::env::home_dir().map(|p| p.join("Library/Application Support").join(name))
    } else {
        let data = env("XDG_DATA_HOME")
            .filter(|p| p.is_absolute())
            .or_else(|| std::env::home_dir().map(|p| p.join(".local").join("share")));
        data.map(|p| p.join(name.to_lowercase()))
    }
}

/// The folder `default`'s [`DATA_POINTER`] names, when it names one that is there.
pub fn pointed_data_folder(default: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(default.join(DATA_POINTER)).ok()?;
    let folder = PathBuf::from(text.trim());
    (!text.trim().is_empty() && folder.is_absolute() && folder.is_dir()).then_some(folder)
}

/// `new`, or `old` while only `old` exists.
pub fn prefer_new(new: Option<PathBuf>, old: Option<PathBuf>) -> Option<PathBuf> {
    match (&new, &old) {
        (Some(n), Some(o)) if !n.exists() && o.is_dir() => old,
        _ => new,
    }
}

/// Copies the folder `old` to `new` when `old` exists and `new` does not, so the settings kept
/// under the program's old name carry over while builds from before the rename keep theirs.
/// The copy is made beside `new` and renamed into place, so a failed one is tried again on the
/// next start. A warning when the copy fails; nothing to do is not one.
pub fn adopt_old_folder(old: Option<PathBuf>, new: Option<PathBuf>) -> Option<String> {
    let (old, new) = (old?, new?);
    if !old.is_dir() || new.exists() {
        return None;
    }
    let partial = new.with_extension("partial");
    let _ = std::fs::remove_dir_all(&partial);
    let copied = new
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| copy_folder(&old, &partial))
        .and_then(|()| std::fs::rename(&partial, &new));
    copied.err().map(|e| {
        let _ = std::fs::remove_dir_all(&partial);
        format!("could not copy the old settings {} to {}: {e}", old.display(), new.display())
    })
}

/// Copies the files and folders in `from` to `to`; links are left out.
fn copy_folder(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let target = to.join(entry.file_name());
        if kind.is_dir() {
            copy_folder(&entry.path(), &target)?;
        } else if kind.is_file() {
            std::fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

/// The `suhina-plugin-host` executable next to the running one, past a link to it (on macOS the
/// package's `suhina-cli` links to the one inside `Suhina.app`).
pub fn host_next_to_this_program() -> PathBuf {
    let name = format!("suhina-plugin-host{}", std::env::consts::EXE_SUFFIX);
    std::env::current_exe()
        .ok()
        .map(|exe| exe.canonicalize().unwrap_or(exe))
        .and_then(|exe| exe.parent().map(|dir| dir.join(&name)))
        .unwrap_or_else(|| PathBuf::from(name))
}

/// `path` without Windows' `\\?\` prefix where it is an ordinary drive path, as people write it.
pub fn plain(path: PathBuf) -> PathBuf {
    let rest = {
        let text = path.to_string_lossy();
        text.strip_prefix(r"\\?\").filter(|rest| rest.as_bytes().get(1) == Some(&b':')).map(PathBuf::from)
    };
    rest.unwrap_or(path)
}

/// A leading `~` alone or before a separator becomes `home`, so a folder typed with one is the
/// folder it names. `~name` (another user's home) stays as typed; without a home folder, too.
fn expand_home(folder: &Path, home: Option<&OsStr>) -> PathBuf {
    let Some(home) = home else { return folder.to_path_buf() };
    match folder.strip_prefix("~") {
        Ok(rest) if rest.as_os_str().is_empty() => PathBuf::from(home),
        // `~name` is another user's home: not ours to expand.
        Ok(rest) if !rest.is_absolute() => Path::new(home).join(rest),
        _ => folder.to_path_buf(),
    }
}

/// The home folder a typed `~` becomes: `HOME`, and on Windows also `USERPROFILE`, which Windows
/// sets where `HOME` is often absent (only shells set `HOME` there).
fn user_home() -> Option<OsString> {
    home_folder(std::env::var_os("HOME"), std::env::var_os("USERPROFILE"))
}

/// `home`, or where it is missing on Windows, `profile`; on other systems only `HOME` counts, as
/// before. An empty value counts as missing: it would turn `~/x` into the relative `x`.
fn home_folder(home: Option<OsString>, profile: Option<OsString>) -> Option<OsString> {
    let home = home.filter(|value| !value.is_empty());
    if cfg!(windows) { home.or(profile.filter(|value| !value.is_empty())) } else { home }
}

/// Counts for the scan status in Settings, including plug-ins switched off.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ScanSummary {
    pub found: usize,
    pub disabled: usize,
    pub failed: usize,
    pub incompatible: usize,
}

/// The folders the user added and the catalog, loaded from the settings folder on first use.
#[derive(Debug, Clone)]
pub struct Library {
    folder: Option<PathBuf>,
    host: PathBuf,
    loaded: bool,
    /// The folders the user added, with the format of each.
    custom: Vec<(PathBuf, FolderFormat)>,
    /// Folders (standard or added) scans do not look in.
    off: Vec<PathBuf>,
    catalog: Catalog,
    /// Plug-ins (by spec) the user switched off: not offered, not loaded.
    disabled: BTreeSet<String>,
    /// Plug-ins (by [`product_key`]) the user marked as owned: theirs among a vendor's bundle that
    /// installs every plug-in it has. A mark only; what is offered and loaded does not change.
    owned: BTreeSet<String>,
    /// Whether scans look in the system's standard folders as well as the added ones.
    standard: bool,
    /// Plug-ins (by spec) hosted other than the default way.
    hosting: BTreeMap<String, Hosting>,
    /// The plug-in (by spec) chosen for a type of preset ([`PresetType::key`]).
    presets: BTreeMap<String, String>,
}

impl Default for Library {
    /// The library in Suhina's settings folder, scanned with the host next to this program.
    fn default() -> Self {
        Self::new(settings_folder(), host_next_to_this_program())
    }
}

impl Library {
    /// A library kept in `folder` (nothing is saved when it is `None`), scanned with `host`.
    pub fn new(folder: Option<PathBuf>, host: PathBuf) -> Self {
        Self {
            folder,
            host,
            loaded: false,
            custom: Vec::new(),
            off: Vec::new(),
            catalog: Catalog::new(),
            disabled: BTreeSet::new(),
            owned: BTreeSet::new(),
            standard: true,
            hosting: BTreeMap::new(),
            presets: BTreeMap::new(),
        }
    }

    /// Scans only the folders the user added, not the system's standard ones (tests, portable
    /// setups).
    pub fn without_standard_folders(mut self) -> Self {
        self.standard = false;
        self
    }

    pub fn host(&self) -> &Path {
        &self.host
    }

    fn load(&mut self) {
        if self.loaded {
            return;
        }
        self.loaded = true;
        let Some(folder) = &self.folder else { return };
        if let Ok(text) = std::fs::read_to_string(folder.join(FOLDERS_FILE)) {
            (self.custom, self.off) = parse_folders(&text);
        }
        if let Ok(text) = std::fs::read_to_string(folder.join(CATALOG_FILE)) {
            self.catalog = Catalog::from_json(&text);
        }
        if let Some(text) = read_bounded(&folder.join(HOSTING_FILE), MAX_HOSTING_BYTES) {
            self.hosting = parse_hosting(&text);
        }
        if let Some(text) = read_bounded(&folder.join(PRESETS_FILE), MAX_HOSTING_BYTES) {
            self.presets = parse_presets(&text);
        }
        if let Some(text) = read_bounded(&folder.join(DISABLED_FILE), MAX_HOSTING_BYTES) {
            self.disabled = parse_disabled(&text);
        }
        if let Some(text) = read_bounded(&folder.join(ARA_DISABLED_FILE), MAX_HOSTING_BYTES) {
            self.catalog.ara_disabled = parse_disabled(&text);
        }
        if let Some(text) = read_bounded(&folder.join(OWNED_FILE), MAX_HOSTING_BYTES) {
            self.owned = parse_disabled(&text);
            // Marks written before they named the product were a file's spec: each one the
            // catalog knows becomes its product's mark, saved once, so no mark is lost.
            if self.owned_marks_by_product() {
                let list: Vec<&String> = self.owned.iter().collect();
                let _kept = self.save(OWNED_FILE, &json!(list).to_string());
            }
        }
    }

    /// Turns every owned mark that is a plug-in's spec into its [`product_key`]; true when one
    /// changed. A spec the catalog no longer has stays as it is, taken away by name later.
    fn owned_marks_by_product(&mut self) -> bool {
        let specs: Vec<String> = self.owned.iter().filter(|m| !m.contains('\t')).cloned().collect();
        let mut changed = false;
        for spec in specs {
            if let Some(plugin) = self.catalog.plugins().find(|p| p.spec() == spec) {
                let key = product_key(&plugin.vendor, &plugin.name);
                self.owned.remove(&spec);
                self.owned.insert(key);
                changed = true;
            }
        }
        changed
    }

    fn save(&self, name: &str, text: &str) -> Result<(), String> {
        let folder = self.folder.as_ref().ok_or("this system has no settings folder to save in")?;
        std::fs::create_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
        let path = folder.join(name);
        std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// The folders the user added, in the order added.
    pub fn custom_folders(&mut self) -> Vec<PathBuf> {
        self.load();
        self.custom.iter().map(|(path, _)| path.clone()).collect()
    }

    /// Every folder scans may look in: the system's standard ones, then the user's, each with
    /// its format and whether it is switched on.
    pub fn folder_list(&mut self) -> Vec<Folder> {
        self.load();
        let mut list: Vec<Folder> = Vec::new();
        let standard = if self.standard { standard_folders() } else { Vec::new() };
        let clap_path = crate::scan::clap_path_folders();
        for path in standard {
            let format = folder_format(&path, &clap_path);
            list.push(Folder { enabled: !self.off.contains(&path), path, format, standard: true });
        }
        for (path, format) in &self.custom {
            if !list.iter().any(|f| f.path == *path) {
                let enabled = !self.off.contains(path);
                list.push(Folder { path: path.clone(), format: *format, enabled, standard: false });
            }
        }
        list
    }

    /// The folders a scan looks in now (switched on), with their formats.
    pub fn folders(&mut self) -> Vec<(PathBuf, FolderFormat)> {
        self.folder_list().into_iter().filter(|f| f.enabled).map(|f| (f.path, f.format)).collect()
    }

    /// Adds a folder to look in for every format Suhina hosts; returns false if it was there
    /// already.
    pub fn add_folder(&mut self, folder: &Path) -> Result<bool, String> {
        self.add_folder_as(folder, FolderFormat::Any)
    }

    /// Adds a folder to look in for `format`'s plug-ins; returns false if it was there already
    /// with that format (with another one, the format changes). A folder typed with a leading
    /// `~` works as typed: the home folder takes its place.
    pub fn add_folder_as(&mut self, folder: &Path, format: FolderFormat) -> Result<bool, String> {
        self.load();
        let folder = expand_home(folder, user_home().as_deref());
        if !folder.is_dir() {
            return Err(format!("{} is not a folder", folder.display()));
        }
        let folder = folder.canonicalize().map(plain).unwrap_or_else(|_| folder.to_path_buf());
        if let Some(slot) = self.custom.iter_mut().find(|(path, _)| *path == folder) {
            if slot.1 == format {
                return Ok(false);
            }
            slot.1 = format;
            self.save_folders()?;
            return Ok(true);
        }
        if self.custom.len() >= MAX_FOLDERS {
            return Err(format!("at most {MAX_FOLDERS} folders can be added"));
        }
        self.custom.push((folder, format));
        self.save_folders()?;
        Ok(true)
    }

    /// Stops looking in a folder the user added; returns false if it was not one of them.
    pub fn remove_folder(&mut self, folder: &Path) -> Result<bool, String> {
        self.load();
        // The path as listed first: an entry may really begin with `~`.
        let expanded = expand_home(folder, user_home().as_deref());
        let folder = if self.custom.iter().any(|(f, _)| f == folder) { folder } else { expanded.as_path() };
        let canonical = folder.canonicalize().ok().map(plain);
        let matches = |f: &PathBuf| f == folder || Some(f) == canonical.as_ref();
        let before = self.custom.len();
        self.custom.retain(|(f, _)| !matches(f));
        if self.custom.len() == before {
            return Ok(false);
        }
        self.off.retain(|f| !matches(f));
        self.save_folders()?;
        Ok(true)
    }

    /// Switches a folder (a standard one or an added one) on or off for scans; returns false
    /// when it already was so.
    pub fn set_folder_enabled(&mut self, folder: &Path, enabled: bool) -> Result<bool, String> {
        let listed = self.folder_list();
        let expanded = expand_home(folder, user_home().as_deref());
        let folder = if listed.iter().any(|f| f.path == folder) { folder } else { expanded.as_path() };
        let canonical = folder.canonicalize().ok().map(plain);
        let path = listed
            .iter()
            .find(|f| f.path == folder || Some(&f.path) == canonical.as_ref())
            .map(|f| f.path.clone())
            .ok_or_else(|| format!("{} is not one of the plug-in folders", folder.display()))?;
        let was = !self.off.contains(&path);
        if was == enabled {
            return Ok(false);
        }
        if enabled {
            self.off.retain(|f| *f != path);
        } else {
            self.off.push(path);
        }
        self.save_folders()?;
        Ok(true)
    }

    fn save_folders(&self) -> Result<(), String> {
        let added: Vec<Value> = self
            .custom
            .iter()
            .map(|(path, format)| json!({ "path": path.display().to_string(), "format": format.name() }))
            .collect();
        let off: Vec<String> = self.off.iter().map(|f| f.display().to_string()).collect();
        self.save(FOLDERS_FILE, &json!({ "added": added, "off": off }).to_string())
    }

    /// Whether the plug-in `plugin_spec` ([`PluginInfo::spec`]) is switched on (the default).
    pub fn is_enabled(&mut self, plugin_spec: &str) -> bool {
        self.load();
        !self.disabled.contains(plugin_spec)
    }

    /// Switches the plug-in `plugin_spec` on or off, and saves it. One switched off is not
    /// offered in the browser or found by name, and a project that uses it finds it missing.
    pub fn set_enabled(&mut self, plugin_spec: &str, enabled: bool) -> Result<(), String> {
        self.set_enabled_many(&[plugin_spec.to_string()], enabled)
    }

    /// Switches every plug-in of `plugin_specs` on or off and saves the list once: hundreds at a
    /// time are one write. Nothing changes when one of them is not a plug-in name or the list
    /// would grow past its limit.
    pub fn set_enabled_many(&mut self, plugin_specs: &[String], enabled: bool) -> Result<(), String> {
        self.load();
        let mut disabled = self.disabled.clone();
        mark(&mut disabled, plugin_specs, !enabled, "switched off")?;
        self.disabled = disabled;
        let list: Vec<&String> = self.disabled.iter().collect();
        self.save(DISABLED_FILE, &json!(list).to_string())
    }

    /// Whether the product `key` ([`product_key`]) is marked as owned.
    pub fn is_owned(&mut self, key: &str) -> bool {
        self.load();
        self.owned.contains(key)
    }

    /// The marks as kept, each a [`product_key`]: also those of plug-ins no longer installed, so
    /// such a mark can be taken away.
    pub fn owned_keys(&mut self) -> Vec<String> {
        self.load();
        self.owned.iter().cloned().collect()
    }

    /// Marks every product of `keys` ([`product_key`]) as owned or takes the marks away, and saves
    /// them once. Nothing changes when one of them is not a name or the list would grow past its
    /// limit.
    pub fn set_owned_many(&mut self, keys: &[String], owned: bool) -> Result<(), String> {
        self.load();
        let mut marks = self.owned.clone();
        mark(&mut marks, keys, owned, "marked as owned")?;
        self.owned = marks;
        let list: Vec<&String> = self.owned.iter().collect();
        self.save(OWNED_FILE, &json!(list).to_string())
    }

    /// The catalog without the plug-ins switched off: what sessions offer and load.
    pub fn enabled_catalog(&mut self) -> Catalog {
        self.load();
        let disabled = &self.disabled;
        self.catalog.without(|p| disabled.contains(&p.spec()))
    }

    /// Reads one file of the catalog again now, and saves the catalog.
    pub fn scan_file_again(&mut self, file: &Path) -> Result<Report, String> {
        self.scan_file_again_with_progress(file, &Default::default())
    }

    /// Like [Self::scan_file_again], counted in `progress`, which can also stop it.
    pub fn scan_file_again_with_progress(
        &mut self,
        file: &Path,
        progress: &crate::scan::ScanProgress,
    ) -> Result<Report, String> {
        self.load();
        if !self.host.exists() {
            return Err(format!("the plug-in host {} is missing; it ships next to Suhina", self.host.display()));
        }
        let report = self.catalog.scan_file_again_with_progress(&self.host, file, SCAN_TIMEOUT, progress)?;
        self.save(CATALOG_FILE, &self.catalog.to_json())?;
        Ok(report)
    }

    /// Scans every folder and saves the catalog. With `all`, every file is read again (failed
    /// ones too), not only the new and changed ones.
    pub fn scan(&mut self, all: bool) -> Result<Report, String> {
        self.scan_with_progress(all, &Default::default())
    }

    /// Like [Self::scan], with live progress for the manager.
    pub fn scan_with_progress(&mut self, all: bool, progress: &crate::scan::ScanProgress) -> Result<Report, String> {
        self.load();
        if !self.host.exists() {
            return Err(format!("the plug-in host {} is missing; it ships next to Suhina", self.host.display()));
        }
        // With `all` every file is read again, while the catalog keeps what it knew until each
        // answers: the Audio Units until the registry does (a failed registry scan must not make
        // a project's units disappear), and the files a stopped scan never reached.
        let folders = self.folders();
        let listed = self.folder_list();
        let mut report = self.catalog.scan_folders_with_progress(&self.host, &folders, SCAN_TIMEOUT, all, progress);
        // Audio Units come from the system registry, not from a folder: the standard Component
        // folders switch that scan on. A library without standard folders does not ask; with
        // standard folders but none listed there is no switch to turn off, so it still asks;
        // with every listed folder switched off, the units leave the catalog.
        let listed_au = listed.iter().any(|f| f.format == FolderFormat::Au);
        let au_on = folders.iter().any(|(_, format)| *format == FolderFormat::Au);
        if progress.stopped() {
            // Stopped: the registry is not asked, and the units stay as the catalog knew them.
        } else if audio_units_on(self.standard, listed_au, au_on) {
            progress.stage(crate::scan::ScanStage::AudioUnits);
            let au = self.catalog.scan_audio_units_with_progress(&self.host, AU_SCAN_TIMEOUT, progress);
            // The registry's own rows count in the report too: its units are what a Mac scan
            // found, and a registry that did not answer is a failure, not a silent empty list.
            report.read.extend(au.read);
            report.incompatible.extend(au.incompatible);
            report.failed.extend(au.failed);
        } else {
            self.catalog.forget_audio_units();
        }
        progress.stage(crate::scan::ScanStage::Saving);
        self.save(CATALOG_FILE, &self.catalog.to_json())?;
        Ok(report)
    }

    /// Allow or suppress clip editing without changing ordinary insert availability.
    pub fn set_ara_enabled(&mut self, spec: &str, enabled: bool) -> Result<(), String> {
        self.load();
        let mut marks = self.catalog.ara_disabled.clone();
        mark(&mut marks, &[spec.to_owned()], !enabled, "disabled for ARA")?;
        self.save(ARA_DISABLED_FILE, &json!(marks).to_string())?;
        self.catalog.ara_disabled = marks;
        Ok(())
    }

    /// Remembers that the plug-in `spec` edits clips over ARA ([`Catalog::mark_ara`]) and saves
    /// the catalog. Returns whether the catalog changed.
    pub fn mark_ara(&mut self, spec: &str) -> Result<bool, String> {
        self.load();
        if !self.catalog.mark_ara(spec) {
            return Ok(false);
        }
        self.save(CATALOG_FILE, &self.catalog.to_json())?;
        Ok(true)
    }

    /// Count only visible catalog entries, without building the manager's rows or
    /// checking preset compatibility. A saved switch for a missing plug-in does not count.
    pub fn scan_summary(&mut self) -> ScanSummary {
        self.load();
        let mut summary = ScanSummary {
            failed: self.catalog.failed().count(),
            incompatible: self.catalog.incompatible().count(),
            ..ScanSummary::default()
        };
        for plugin in self.catalog.plugins() {
            summary.found += 1;
            if !self.disabled.is_empty() && self.disabled.contains(&plugin.spec()) {
                summary.disabled += 1;
            }
        }
        summary
    }

    /// What the last scan found.
    pub fn catalog(&mut self) -> &Catalog {
        self.load();
        &self.catalog
    }

    /// How the plug-in `plugin_spec` ([`PluginInfo::spec`]) is hosted; [`Hosting::Binary`]
    /// unless the user chose otherwise.
    pub fn hosting(&mut self, plugin_spec: &str) -> Hosting {
        self.load();
        self.hosting.get(plugin_spec).copied().unwrap_or_default()
    }

    /// Chooses how the plug-in `plugin_spec` is hosted from its next start, and saves it.
    pub fn set_hosting(&mut self, plugin_spec: &str, hosting: Hosting) -> Result<(), String> {
        self.load();
        if plugin_spec.is_empty() || plugin_spec.len() > MAX_SPEC {
            return Err("not a plug-in name".into());
        }
        if hosting == Hosting::default() {
            self.hosting.remove(plugin_spec);
        } else {
            if !self.hosting.contains_key(plugin_spec) && self.hosting.len() >= MAX_HOSTING {
                return Err(format!("at most {MAX_HOSTING} plug-ins can be hosted other than the default way"));
            }
            self.hosting.insert(plugin_spec.to_string(), hosting);
        }
        let list: Map<String, Value> =
            self.hosting.iter().map(|(spec, hosting)| (spec.clone(), Value::from(hosting.name()))).collect();
        self.save(HOSTING_FILE, &Value::Object(list).to_string())
    }

    /// The plug-in chosen for each type of preset, by [`PresetType::key`]; a type without a choice
    /// opens in the first of [`Catalog::preset_openers`].
    pub fn preset_plugins(&mut self) -> &BTreeMap<String, String> {
        self.load();
        &self.presets
    }

    /// Chooses the plug-in (by spec) that opens presets of `kind`, or with `None` leaves it to the
    /// default again, and saves it.
    pub fn set_preset_plugin(&mut self, kind: PresetType, spec: Option<&str>) -> Result<(), String> {
        self.load();
        let mut presets = self.presets.clone();
        match spec {
            None => {
                presets.remove(&kind.key());
            }
            Some(spec) if spec.is_empty() || spec.len() > MAX_SPEC => return Err("not a plug-in name".into()),
            Some(spec) => {
                if !presets.contains_key(&kind.key()) && presets.len() >= MAX_HOSTING {
                    return Err(format!("at most {MAX_HOSTING} types of preset can have a plug-in chosen"));
                }
                presets.insert(kind.key(), spec.to_string());
            }
        }
        self.save(PRESETS_FILE, &json!(presets).to_string())?;
        self.presets = presets;
        Ok(())
    }
}

/// The text of the file at `path`, when it is there and at most `limit` bytes long.
fn read_bounded(path: &Path, limit: u64) -> Option<String> {
    let file = std::fs::File::open(path).ok()?;
    let mut text = String::new();
    file.take(limit + 1).read_to_string(&mut text).ok()?;
    (text.len() as u64 <= limit).then_some(text)
}

/// The added folders and the folders switched off in a `plugin-folders.json` text: an object
/// `{ "added": [{ "path", "format" }], "off": [path] }`, or the earlier form, a list of paths
/// (each for every format). Entries that are not that are skipped.
fn parse_folders(text: &str) -> (Vec<(PathBuf, FolderFormat)>, Vec<PathBuf>) {
    let paths = |list: Option<&Value>| -> Vec<PathBuf> {
        list.and_then(Value::as_array)
            .map(|l| l.iter().filter_map(Value::as_str).map(PathBuf::from).take(MAX_FOLDERS).collect())
            .unwrap_or_default()
    };
    match serde_json::from_str::<Value>(text) {
        Ok(list @ Value::Array(_)) => {
            (paths(Some(&list)).into_iter().map(|p| (p, FolderFormat::Any)).collect(), Vec::new())
        }
        Ok(Value::Object(folders)) => {
            let added = folders
                .get("added")
                .and_then(Value::as_array)
                .map(|list| {
                    list.iter()
                        .filter_map(|f| {
                            let path = PathBuf::from(f.get("path")?.as_str()?);
                            let format = f.get("format").and_then(Value::as_str).and_then(FolderFormat::parse);
                            Some((path, format.unwrap_or_default()))
                        })
                        .take(MAX_FOLDERS)
                        .collect()
                })
                .unwrap_or_default();
            (added, paths(folders.get("off")))
        }
        _ => (Vec::new(), Vec::new()),
    }
}

/// Puts every one of `names` in `set` (`on`) or takes it out, refusing an empty or too long name
/// and a set that would grow past [`MAX_HOSTING`]; `what` says what the set holds.
fn mark(set: &mut BTreeSet<String>, names: &[String], on: bool, what: &str) -> Result<(), String> {
    for name in names {
        if name.is_empty() || name.len() > MAX_SPEC {
            return Err("not a plug-in name".into());
        }
        if on {
            if !set.contains(name) && set.len() >= MAX_HOSTING {
                return Err(format!("at most {MAX_HOSTING} plug-ins can be {what}"));
            }
            set.insert(name.clone());
        } else {
            set.remove(name);
        }
    }
    Ok(())
}

/// The plug-ins switched off in a `plugin-disabled.json` text, or marked in `plugin-owned.json`:
/// a list of specs.
fn parse_disabled(text: &str) -> BTreeSet<String> {
    let Ok(Value::Array(list)) = serde_json::from_str::<Value>(text) else { return BTreeSet::new() };
    list.iter()
        .filter_map(Value::as_str)
        .filter(|spec| !spec.is_empty() && spec.len() <= MAX_SPEC)
        .take(MAX_HOSTING)
        .map(str::to_string)
        .collect()
}

/// The hosting choices in a `plugin-hosting.json` text: an object from plug-in spec to hosting
/// name. Entries that are not that are skipped, and so are the default ones.
fn parse_hosting(text: &str) -> BTreeMap<String, Hosting> {
    let Ok(Value::Object(entries)) = serde_json::from_str::<Value>(text) else {
        return BTreeMap::new();
    };
    entries
        .iter()
        .filter(|(spec, _)| !spec.is_empty() && spec.len() <= MAX_SPEC)
        .filter_map(|(spec, hosting)| Some((spec.clone(), Hosting::parse(hosting.as_str()?)?)))
        .filter(|(_, hosting)| *hosting != Hosting::default())
        .take(MAX_HOSTING)
        .collect()
}

/// The choices in a `plugin-presets.json` text: an object from type of preset to plug-in spec.
/// Entries that are not that are skipped.
fn parse_presets(text: &str) -> BTreeMap<String, String> {
    let Ok(Value::Object(entries)) = serde_json::from_str::<Value>(text) else { return BTreeMap::new() };
    entries
        .iter()
        .filter_map(|(kind, spec)| Some((PresetType::parse(kind)?.key(), spec.as_str()?.to_string())))
        .filter(|(_, spec)| !spec.is_empty() && spec.len() <= MAX_SPEC)
        .take(MAX_HOSTING)
        .collect()
}

#[cfg(test)]
#[path = "library_tests.rs"]
mod tests;
