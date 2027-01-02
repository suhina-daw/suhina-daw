// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Reads and writes DAWproject (`.dawproject`) files.
//!
//! DAWproject is a vendor-neutral interchange format for DAW projects: a ZIP container holding
//! `project.xml`, optional `metadata.xml`, and the audio and plug-in state the XML names. The
//! format is version 1.0 and stable; the container is described in
//! `docs/spec/dawproject-format.md`, and how its elements map onto the model in
//! `docs/spec/dawproject-model-mapping.md`.
//!
//! The reader maps a file onto [`suhina_model::Project`] and reports everything it could not
//! map in [`Import::warnings`]. Embedded media is extracted into a cache folder of the system's
//! temporary directory, keyed by the file's path, size and modification time, so opening it
//! again reuses the extraction; each entry gets a folder of its own, and a link in the cache is
//! not written through. The writer produces one self-contained file: audio and plug-in state are
//! embedded, and a file that cannot be found is written as an external reference and reported in
//! the returned warnings.

mod read;
mod state;
mod write;

use std::fmt;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Component, Path, PathBuf};

use suhina_model::{Project, ValidationError};

pub use read::read_file;
pub use write::write_file;

/// The file extension, without the dot.
pub const EXTENSION: &str = "dawproject";

/// A larger container than this is refused before it is opened.
const MAX_CONTAINER: u64 = 8 * 1024 * 1024 * 1024;
/// At most this many entries in the container.
pub(crate) const MAX_ENTRIES: usize = 10_000;
/// The largest decompressed `project.xml` or `metadata.xml`; the format is text, and a song is
/// far smaller.
pub(crate) const MAX_XML: usize = 512 * 1024 * 1024;
/// At most this many bytes of embedded media are extracted, all files together.
const MAX_MEDIA: u64 = 8 * 1024 * 1024 * 1024;
/// The largest single media file the reader extracts.
pub(crate) const MAX_MEDIA_FILE: u64 = 2 * 1024 * 1024 * 1024;
/// The most plug-in state one file keeps, over every device: what the reader retains and what
/// the writer puts in a package.
pub(crate) const MAX_STATE_TOTAL: u64 = 2 * 1024 * 1024 * 1024;

/// A project read from a DAWproject file, with notes about everything that was not imported.
#[derive(Debug, Clone, PartialEq)]
pub struct Import {
    pub project: Project,
    pub warnings: Vec<String>,
    /// The media files extracted from the package, which the caller may trust to be read
    /// (`docs/spec/missing-files.md` › Project file boundaries).
    pub media: Vec<PathBuf>,
}

/// Why a DAWproject file could not be read or written.
#[derive(Debug)]
pub enum DawProjectError {
    Io(std::io::Error),
    TooLarge,
    /// The package would hold more entries than the reader accepts.
    TooManyEntries(usize),
    /// An entry would be larger than the reader accepts.
    EntryTooLarge(&'static str, usize, usize),
    NotAZip(String),
    MissingProject,
    NotUtf8,
    Xml(roxmltree::Error),
    UnsupportedVersion(String),
    Invalid(Vec<ValidationError>),
    /// An entry of the container could not be read or extracted.
    Package(String),
    /// The container could not be written.
    Zip(String),
}

impl fmt::Display for DawProjectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "could not read or write the DAWproject file: {e}"),
            Self::TooLarge => write!(f, "the DAWproject file is larger than {} GiB", MAX_CONTAINER >> 30),
            Self::TooManyEntries(count) => {
                write!(f, "the DAWproject package would hold {count} entries; at most {MAX_ENTRIES} are read")
            }
            Self::EntryTooLarge(name, size, max) => {
                write!(f, "{name} would be {size} bytes; the reader accepts {max}")
            }
            Self::NotAZip(why) => write!(f, "the file is not a readable zip container ({why})"),
            Self::MissingProject => write!(f, "the container holds no project.xml"),
            Self::NotUtf8 => write!(f, "project.xml is not valid UTF-8"),
            Self::Xml(e) => write!(f, "project.xml is not valid XML: {e}"),
            Self::UnsupportedVersion(version) => {
                write!(f, "DAWproject version {version} is not read; Suhina reads 1.0 and 0.1")
            }
            Self::Invalid(errors) => {
                write!(f, "the imported project is inconsistent:")?;
                for e in errors {
                    write!(f, " {e};")?;
                }
                Ok(())
            }
            Self::Package(why) => write!(f, "an entry of the DAWproject container could not be read: {why}"),
            Self::Zip(why) => write!(f, "could not write the DAWproject container: {why}"),
        }
    }
}

impl std::error::Error for DawProjectError {}

impl From<std::io::Error> for DawProjectError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}

/// The number of entries the archive's end record declares, before the central directory is
/// parsed, so a hostile index cannot make the parser allocate it. `None` when the file is not a
/// zip this can read; `ZipArchive::new` then gives the error.
fn declared_entries(file: &mut std::fs::File, size: u64) -> Option<u64> {
    // The end-of-central-directory record is 22 bytes plus a comment of at most 65,535.
    let tail_len = size.min(66_000) as usize;
    let mut tail = vec![0u8; tail_len];
    file.seek(SeekFrom::End(-(tail_len as i64))).ok()?;
    file.read_exact(&mut tail).ok()?;
    let eocd = (0..=tail.len().checked_sub(22)?).rev().find(|&at| tail.get(at..at + 4) == Some(b"PK\x05\x06"))?;
    let count = u16::from_le_bytes(tail.get(eocd + 10..eocd + 12)?.try_into().ok()?);
    if count != u16::MAX {
        return Some(u64::from(count));
    }
    // ZIP64: the 16-bit field is a sentinel, and the real count is in the ZIP64 end record the
    // locator just before the end record names.
    let locator = eocd.checked_sub(20)?;
    if tail.get(locator..locator + 4) != Some(b"PK\x06\x07") {
        return None;
    }
    let offset = u64::from_le_bytes(tail.get(locator + 8..locator + 16)?.try_into().ok()?);
    let mut record = [0u8; 56];
    file.seek(SeekFrom::Start(offset)).ok()?;
    file.read_exact(&mut record).ok()?;
    if record.get(..4) != Some(b"PK\x06\x06") {
        return None;
    }
    Some(u64::from_le_bytes(record.get(32..40)?.try_into().ok()?))
}

/// Opens the container, refusing one over the size cap or with too many entries.
fn open_container(path: &Path) -> Result<zip::ZipArchive<std::fs::File>, DawProjectError> {
    let mut file = std::fs::File::open(path)?;
    let size = file.metadata()?.len();
    if size > MAX_CONTAINER {
        return Err(DawProjectError::TooLarge);
    }
    if declared_entries(&mut file, size).is_some_and(|count| count > MAX_ENTRIES as u64) {
        return Err(DawProjectError::NotAZip(format!("more than {MAX_ENTRIES} entries")));
    }
    let archive = zip::ZipArchive::new(file).map_err(|e| DawProjectError::NotAZip(e.to_string()))?;
    if archive.len() > MAX_ENTRIES {
        return Err(DawProjectError::NotAZip(format!("more than {MAX_ENTRIES} entries")));
    }
    Ok(archive)
}

/// One entry of the container, read to its end but no further than `max` bytes.
fn entry_bytes(archive: &mut zip::ZipArchive<std::fs::File>, name: &str, max: u64) -> Result<Option<Vec<u8>>, String> {
    let mut entry = match archive.by_name(name) {
        Ok(entry) => entry,
        Err(zip::result::ZipError::FileNotFound) => return Ok(None),
        Err(e) => return Err(format!("{name}: {e}")),
    };
    if entry.size() > max {
        return Err(format!("{name}: larger than {} MiB", max >> 20));
    }
    let mut bytes = Vec::with_capacity(entry.size().min(1024 * 1024) as usize);
    (&mut entry).take(max + 1).read_to_end(&mut bytes).map_err(|e| format!("{name}: {e}"))?;
    if bytes.len() as u64 > max {
        return Err(format!("{name}: larger than {} MiB", max >> 20));
    }
    Ok(Some(bytes))
}

/// The folder under the system's temporary directory that holds extracted media.
pub(crate) fn cache_root() -> PathBuf {
    std::env::temp_dir().join("suhina-dawproject")
}

/// Whether `path` is inside the extraction cache, whose entry names carry a `N-` prefix.
pub(crate) fn is_cache_path(path: &Path) -> bool {
    path.starts_with(cache_root())
}

/// The folder embedded media of `path` is extracted into: a cache folder under the system's
/// temporary directory, named from the file's path, size and modification time.
fn media_folder(path: &Path) -> PathBuf {
    let meta = std::fs::metadata(path).ok();
    let mut key = path.to_string_lossy().into_owned();
    if let Some(meta) = meta {
        key.push_str(&format!(
            "\0{}\0{}",
            meta.len(),
            meta.modified()
                .map(|t| t.duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0))
                .unwrap_or(0)
        ));
    }
    // FNV-1a: a short, stable name; this is a cache key, not a security boundary.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in key.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    cache_root().join(format!("{hash:016x}"))
}

/// `name` as a path inside `folder`, or `None` when it names a root, a parent or nothing.
fn inside(folder: &Path, name: &str) -> Option<PathBuf> {
    let name = name.replace('\\', "/");
    let mut path = folder.to_path_buf();
    let mut parts = 0;
    for part in Path::new(&name).components() {
        match part {
            Component::Normal(part) => {
                path.push(part);
                parts += 1;
            }
            Component::CurDir => {}
            _ => return None,
        }
    }
    (parts > 0).then_some(path)
}

/// A staging file beside `path`, created exclusively so it belongs to one write and cannot be
/// another writer's file. The name carries the process and a counter.
pub(crate) fn staging_file(path: &Path) -> Result<(PathBuf, std::fs::File), DawProjectError> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    for _ in 0..100 {
        let counter = NEXT.fetch_add(1, Ordering::Relaxed);
        let mut name = path.file_name().map(|n| n.to_os_string()).unwrap_or_default();
        name.push(format!(".{}.{counter}.saving", std::process::id()));
        let candidate = path.with_file_name(name);
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&candidate) {
            Ok(file) => return Ok((candidate, file)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(DawProjectError::Io(e)),
        }
    }
    Err(DawProjectError::Io(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "could not create a staging file beside the project",
    )))
}

/// A folder name for one entry. Two names that differ only by letter case would share one file
/// on a case-insensitive filesystem, so each entry is extracted under a key of its own.
fn entry_folder(name: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in name.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}

/// Whether `target` or a folder between it and `folder` is a symbolic link, which an extraction
/// must not write through (the zip unpacker refuses links for the same reason). `folder` itself
/// counts too.
fn through_link(folder: &Path, target: &Path) -> bool {
    let mut path = Some(target);
    while let Some(here) = path {
        if std::fs::symlink_metadata(here).is_ok_and(|m| m.file_type().is_symlink()) {
            return true;
        }
        if here == folder {
            break;
        }
        path = here.parent();
    }
    false
}

/// The container and the folder its embedded media go to.
struct Container {
    archive: zip::ZipArchive<std::fs::File>,
    folder: PathBuf,
    /// The folder the `.dawproject` file is in, for external references.
    base: PathBuf,
    /// The media extracted so far, by path inside the container, and the bytes they took.
    extracted: std::collections::HashMap<String, Option<PathBuf>>,
    /// The files extracted, in the order they were first asked for.
    extracted_files: Vec<PathBuf>,
    unpacked: u64,
    warnings: Vec<String>,
}

impl Container {
    fn new(path: &Path, archive: zip::ZipArchive<std::fs::File>) -> Self {
        Self {
            archive,
            folder: media_folder(path),
            base: path.parent().map(Path::to_path_buf).unwrap_or_default(),
            extracted: std::collections::HashMap::new(),
            extracted_files: Vec::new(),
            unpacked: 0,
            warnings: Vec::new(),
        }
    }

    fn entry(&mut self, name: &str, max: u64) -> Result<Option<Vec<u8>>, String> {
        entry_bytes(&mut self.archive, name, max)
    }

    /// Extracts the embedded file `name` into the cache folder and returns where it landed.
    /// Every failure is a warning, because the rest of the project still opens.
    fn media(&mut self, name: &str) -> Option<PathBuf> {
        let name = name.replace('\\', "/");
        if let Some(found) = self.extracted.get(&name) {
            return found.clone();
        }
        let found = self.extract(&name);
        self.extracted.insert(name, found.clone());
        found
    }

    /// The cache path an embedded entry is extracted to, or `None` when its name leaves the
    /// package.
    fn target(&self, name: &str) -> Option<PathBuf> {
        // Each entry gets a folder of its own, so two names that differ only by letter case do
        // not land on one file on a case-insensitive filesystem.
        let folder = self.folder.join(entry_folder(name));
        inside(&folder, name)
    }

    /// An absolute path that is never written: the identity of an embedded reference whose
    /// extraction failed, so it cannot resolve to a same-named file beside the package.
    fn unresolved(&self, name: &str) -> PathBuf {
        self.folder.join(entry_folder(name)).join(".unresolved")
    }

    fn extract(&mut self, name: &str) -> Option<PathBuf> {
        let Some(target) = self.target(name) else {
            self.warnings.push(format!("embedded file {name:?} leaves the package; left out"));
            return None;
        };
        // The cache is in the temporary directory, where a link could have been planted; never
        // write through one. The walk stops at the folder Suhina creates itself: above it, the
        // system's temporary directory can legitimately be a link (macOS `/tmp`).
        let root = self.folder.parent().unwrap_or(&self.folder);
        if through_link(root, &target) {
            self.warnings.push(format!("embedded file {name:?} would be written through a link; left out"));
            return None;
        }
        let mut entry = match self.archive.by_name(name) {
            Ok(entry) => entry,
            Err(_) => {
                self.warnings.push(format!("embedded file {name:?} is missing from the package"));
                return None;
            }
        };
        if entry.is_dir() || entry.is_symlink() {
            self.warnings.push(format!("embedded file {name:?} is not a regular file; left out"));
            return None;
        }
        let size = entry.size();
        if size > MAX_MEDIA_FILE {
            self.warnings.push(format!("embedded file {name:?} is larger than {} GiB; left out", MAX_MEDIA_FILE >> 30));
            return None;
        }
        let left = MAX_MEDIA.saturating_sub(self.unpacked);
        if size > left {
            self.warnings
                .push("the package's embedded media is larger than the 8 GiB the importer extracts; left out".into());
            return None;
        }
        if let Some(parent) = target.parent()
            && let Err(e) = std::fs::create_dir_all(parent)
        {
            self.warnings.push(format!("could not make {}: {e}", parent.display()));
            return None;
        }
        // The copy is staged beside the target and renamed into place only when complete, so a
        // failed import never truncates a file an earlier import already returned.
        let (staged, mut file) = match staging_file(&target) {
            Ok(staged) => staged,
            Err(e) => {
                self.warnings.push(format!("could not write {}: {e}", target.display()));
                return None;
            }
        };
        // The stated size is not trusted: the copy is capped by the budget that is left.
        let copied = std::io::copy(&mut (&mut entry).take(left.saturating_add(1)), &mut file).ok();
        drop(file);
        match copied {
            Some(copied) if copied <= left => match std::fs::rename(&staged, &target) {
                Ok(()) => {
                    self.unpacked += copied;
                    self.extracted_files.push(target.clone());
                    Some(target)
                }
                Err(e) => {
                    let _ = std::fs::remove_file(&staged);
                    self.warnings.push(format!("could not keep {}: {e}", target.display()));
                    None
                }
            },
            _ => {
                let _ = std::fs::remove_file(&staged);
                self.warnings.push(format!("embedded file {name:?} could not be read; left out"));
                None
            }
        }
    }

    /// The absolute path an external reference names, decided from the name alone: nothing is
    /// looked at here, so a network share or a device path a package names is never touched
    /// (`docs/spec/missing-files.md` › Project file boundaries). The session locates the file
    /// later, with its own trust.
    fn external(&self, name: &str) -> String {
        let path = Path::new(name);
        let path = if path.is_absolute() { path.to_path_buf() } else { self.base.join(path) };
        path.to_string_lossy().into_owned()
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn an_external_reference_is_named_without_looking_at_the_disk() {
        let dir = std::env::temp_dir().join(format!("suhina-dawproject-external-{}", std::process::id()));
        let _fresh = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let package = dir.join("Song.dawproject");
        zip_of(&package, &[("project.xml", b"<Project/>")]);
        let container = Container::new(&package, zip::ZipArchive::new(std::fs::File::open(&package).unwrap()).unwrap());
        // None of these files exists: the path comes back all the same.
        assert_eq!(container.external("a.wav"), dir.join("a.wav").to_string_lossy());
        assert_eq!(container.external("../a.wav"), dir.join("../a.wav").to_string_lossy());
        let absolute = dir.join("elsewhere").join("a.wav");
        assert_eq!(container.external(&absolute.to_string_lossy()), absolute.to_string_lossy());
        let _clean = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_cache_target_below_a_link_is_refused() {
        use std::os::unix::fs::symlink;
        let dir = std::env::temp_dir().join(format!("suhina-dawproject-links-{}", std::process::id()));
        let _fresh = std::fs::remove_dir_all(&dir);
        let elsewhere = dir.join("elsewhere");
        std::fs::create_dir_all(&elsewhere).unwrap();
        // The folder Suhina creates in the temporary directory, and one entry's cache folder.
        let root = dir.join("suhina-dawproject");
        let cache = root.join("0f0f0f0f0f0f0f0f");
        let target = cache.join("audio.wav");
        std::fs::create_dir_all(&cache).unwrap();
        // A target whose folders are real is written.
        assert!(!through_link(&root, &target));
        // A link at the entry's folder is not.
        std::fs::remove_dir_all(&cache).unwrap();
        symlink(&elsewhere, &cache).unwrap();
        assert!(through_link(&root, &target));
        // Neither is one when the cache folder itself is a link, as it could be planted before
        // the first import.
        std::fs::remove_file(&cache).unwrap();
        std::fs::remove_dir_all(&root).unwrap();
        symlink(&elsewhere, &root).unwrap();
        assert!(through_link(&root, &target));
        // Nor one when the file has been replaced by a link.
        let plain = dir.join("plain");
        std::fs::create_dir_all(&plain).unwrap();
        symlink(&elsewhere, plain.join("audio.wav")).unwrap();
        assert!(through_link(&dir, &plain.join("audio.wav")));
        let _clean = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_name_that_leaves_the_cache_folder_has_no_target() {
        let root = Path::new("/tmp/suhina-dawproject");
        assert!(inside(root, "../escape.wav").is_none());
        assert!(inside(root, "/etc/passwd").is_none());
        assert!(inside(root, "audio/../../escape.wav").is_none());
        assert_eq!(inside(root, "audio/kick.wav"), Some(root.join("audio/kick.wav")));
    }

    #[test]
    fn entries_with_case_different_names_get_different_folders() {
        assert_eq!(entry_folder("audio/Kick.wav"), entry_folder("audio/Kick.wav"));
        assert_ne!(entry_folder("audio/Kick.wav"), entry_folder("audio/kick.wav"));
    }

    fn zip_of(path: &Path, entries: &[(&str, &[u8])]) {
        use std::io::Write;
        let file = std::fs::File::create(path).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        for (name, bytes) in entries {
            zip.start_file(*name, options).unwrap();
            zip.write_all(bytes).unwrap();
        }
        zip.finish().unwrap();
    }

    #[test]
    fn an_index_over_the_entry_cap_is_refused_before_it_is_opened() {
        let dir = std::env::temp_dir().join(format!("suhina-dawproject-index-{}", std::process::id()));
        let _fresh = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("many.dawproject");
        zip_of(&file, &[("project.xml", b"<Project version=\"1.0\"/>")]);
        let mut bytes = std::fs::read(&file).unwrap();
        let eocd = bytes.windows(4).rposition(|window| window == b"PK\x05\x06").unwrap();
        bytes[eocd + 10..eocd + 12].copy_from_slice(&((MAX_ENTRIES as u16) + 1).to_le_bytes());
        std::fs::write(&file, bytes).unwrap();
        assert!(matches!(open_container(&file), Err(DawProjectError::NotAZip(_))));
        let _clean = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_failed_extraction_leaves_an_earlier_cache_file_intact() {
        let dir = std::env::temp_dir().join(format!("suhina-dawproject-staged-{}", std::process::id()));
        let _fresh = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("song.dawproject");
        let xml = br#"<Project version="1.0"><Application name="A" version="1"/><Structure><Track contentType="audio" id="t1" name="T"><Channel id="c1"><Devices/><Volume unit="linear" value="1"/></Channel></Track></Structure><Arrangement><Lanes><Clips><Clip time="0" duration="4"><Warps contentTimeUnit="seconds"><Audio duration="1" channels="1" sampleRate="48000"><File path="audio/kick.wav"/></Audio><Warp time="0" contentTime="0"/><Warp time="4" contentTime="1"/></Warps></Clip></Clips></Lanes></Arrangement></Project>"#;
        zip_of(&file, &[("project.xml", xml), ("audio/kick.wav", b"RIFF-ORIGINAL")]);
        // Corrupt the stored media so the copy fails after the cache file would have been created.
        let mut bytes = std::fs::read(&file).unwrap();
        let at = bytes.windows(b"RIFF-ORIGINAL".len()).position(|window| window == b"RIFF-ORIGINAL").unwrap();
        bytes[at + 4] ^= 0xff;
        std::fs::write(&file, bytes).unwrap();
        let target = media_folder(&file).join(entry_folder("audio/kick.wav")).join("audio/kick.wav");
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        std::fs::write(&target, b"from an earlier import").unwrap();
        let import = read_file(&file).unwrap_or_else(|e| panic!("{e}"));
        assert!(import.warnings.iter().any(|warning| warning.contains("could not be read")), "{:?}", import.warnings);
        assert_eq!(std::fs::read(&target).unwrap(), b"from an earlier import");
        let _clean = std::fs::remove_dir_all(&dir);
    }
}
