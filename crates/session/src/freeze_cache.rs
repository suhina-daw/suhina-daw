// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Where a frozen track's render is kept (`docs/spec/track-freeze.md` › The cache): a 32-bit
//! float WAV file in the settings folder's `freeze` folder, named by a key taken from everything
//! the render depends on, so the same track in the same state finds the same file again and a
//! changed one does not. The render is derived data: never in the project, never beside its
//! samples (ADR 0026 › 5).

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use suhina_media::write::FloatWavWriter;
use suhina_model::{LaneData, Project, TrackId, walk_devices};

/// The cache's version: a change to what the render holds or how the key is taken raises it, and
/// files of another version are no longer found.
const VERSION: &str = "freeze-1";

/// The folder under the settings folder that holds the frozen files.
pub(crate) const FOLDER: &str = "freeze";

/// What an audio file is known by in the key: its size in bytes and its modification time in
/// seconds since 1970, or `None` when it cannot be read (then it counts as missing).
pub(crate) type Stamp = Option<(u64, u64)>;

/// A file the render reads, as the project names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Source<'a> {
    /// A clip's or a sampler's audio: its name and the absolute path kept beside it.
    Audio { file: &'a str, absolute: Option<&'a str> },
    /// What a file-backed device loads: an amp model or an impulse response.
    Device(&'a str),
}

impl Source<'_> {
    /// The name the project gives it.
    pub(crate) fn name(&self) -> &str {
        match self {
            Self::Audio { file, .. } | Self::Device(file) => file,
        }
    }
}

/// Every file `project` reads, in document order: its clips' audio, and what its devices load,
/// inside device groups too.
pub(crate) fn sources(project: &Project) -> Vec<Source<'_>> {
    let clips = project.contents.iter().flat_map(|c| c.lanes.iter()).filter_map(|lane| match &lane.data {
        LaneData::Audio(region) if !region.file.is_empty() => {
            Some(Source::Audio { file: &region.file, absolute: region.absolute_file.as_deref() })
        }
        _ => None,
    });
    let devices = project.channels.iter().flat_map(|c| walk_devices(&c.devices)).filter_map(|(_, device)| {
        device.sample_file().map_or_else(
            || crate::device_files::named_file(device).map(|(path, _)| Source::Device(path)),
            |file| Some(Source::Audio { file, absolute: device.sample_absolute_file() }),
        )
    });
    clips.chain(devices).collect()
}

/// The cache key of `track`'s freeze at `sample_rate`: a SHA-256 hash, in hexadecimal, of the
/// project the freeze renders ([`suhina_engine::freeze_project`]) as it is saved, the sample
/// rate, whether a track with no instrument plays tones (`tones`) and the stamp (`stamp`) of each
/// file the render reads.
pub(crate) fn key(
    project: &Project,
    track: TrackId,
    sample_rate: u32,
    tones: bool,
    stamp: &dyn Fn(Source<'_>) -> Stamp,
) -> String {
    use sha2::{Digest, Sha256};
    let rendered = suhina_engine::freeze_project(project, track);
    let mut hasher = Sha256::new();
    hasher.update(VERSION.as_bytes());
    hasher.update(sample_rate.to_le_bytes());
    hasher.update([u8::from(tones)]);
    // As it is saved: the same after it is opened again (its notes' ids in memory are not), and
    // with everything that is heard, the plug-ins' states too.
    hasher.update(suhina_project_file::to_json(&rendered).as_bytes());
    for source in sources(&rendered) {
        hasher.update(source.name().as_bytes());
        match stamp(source) {
            Some((size, modified)) => {
                hasher.update(size.to_le_bytes());
                hasher.update(modified.to_le_bytes());
            }
            None => hasher.update(b"missing"),
        }
    }
    hasher.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// The file a freeze with `key` is kept in, under the settings folder `settings`.
pub(crate) fn path(settings: &Path, key: &str) -> PathBuf {
    settings.join(FOLDER).join(format!("{key}.wav"))
}

/// Starts the file of `key` at `sample_rate`, to be written as the render goes: staged beside it
/// and moved in whole by [`FloatWavWriter::finish`], so a reader never sees half a file and a
/// failed or cancelled freeze leaves none.
pub(crate) fn create(settings: &Path, key: &str, sample_rate: u32) -> Result<FloatWavWriter, String> {
    let file = path(settings, key);
    let folder = file.parent().unwrap_or(settings);
    std::fs::create_dir_all(folder).map_err(|e| format!("could not make {}: {e}", folder.display()))?;
    FloatWavWriter::create(&file, sample_rate).map_err(|e| format!("could not write {e}"))
}

/// The sound in the file of `key`, which must be at `sample_rate`; `None` once `cancelled` says so.
pub(crate) fn load(
    settings: &Path,
    key: &str,
    sample_rate: u32,
    cancelled: &dyn Fn() -> bool,
) -> Result<Option<suhina_engine::FrozenAudio>, String> {
    let mut audio = suhina_engine::FrozenAudio::new(sample_rate);
    let mut whole = true;
    let rate = suhina_media::write::read_float_wav(&path(settings, key), &mut |samples| {
        whole = !cancelled();
        audio.push(samples);
        whole
    })
    .map_err(|e| e.to_string())?;
    if rate != sample_rate {
        return Err(format!("the file is at {rate} Hz, not {sample_rate}"));
    }
    used(&path(settings, key));
    Ok(whole.then_some(audio))
}

/// Notes that the file at `path` was used now, for [`clean`]. One that cannot be written keeps its
/// time and may go sooner.
fn used(path: &Path) {
    let file = std::fs::File::options().write(true).open(path);
    let _ = file.and_then(|file| file.set_modified(SystemTime::now()));
}

/// How old an unfinished file is that no render writes any more: one of a Suhina that was ended.
const ABANDONED: Duration = Duration::from_secs(24 * 60 * 60);

/// Removes the files that were not used for the longest until the cache takes at most `limit`
/// bytes, never one whose key is in `in_use`, and the unfinished files nothing writes any more
/// (`now` is the time they are old at). Anything else in the folder is left alone. Returns how
/// many files it removed.
pub(crate) fn clean(settings: &Path, limit: u64, in_use: &HashSet<String>, now: SystemTime) -> usize {
    let Ok(entries) = std::fs::read_dir(settings.join(FOLDER)) else { return 0 };
    let (mut total, mut removed, mut unused) = (0u64, 0, Vec::new());
    for entry in entries.flatten() {
        // Of the entry itself: a link is no file of the cache.
        let Some(meta) = entry.metadata().ok().filter(std::fs::Metadata::is_file) else { continue };
        let (name, modified) = (entry.file_name(), meta.modified().unwrap_or(SystemTime::UNIX_EPOCH));
        let Some(name) = name.to_str() else { continue };
        let is_key = |key: &str| key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit());
        if let Some(key) = name.strip_suffix(".wav").filter(|key| is_key(key)) {
            total = total.saturating_add(meta.len());
            if !in_use.contains(key) {
                unused.push((modified, entry.path(), meta.len()));
            }
        } else if name.starts_with('.')
            && name.contains(".wav.suhina-part-")
            && now.duration_since(modified).is_ok_and(|age| age > ABANDONED)
        {
            removed += usize::from(std::fs::remove_file(entry.path()).is_ok());
        }
    }
    unused.sort();
    for (_, path, size) in unused {
        if total <= limit {
            break;
        }
        // One that cannot be removed still takes its room.
        if std::fs::remove_file(path).is_ok() {
            total = total.saturating_sub(size);
            removed += 1;
        }
    }
    removed
}

/// The stamp of the file at `path` ([`Stamp`]).
pub(crate) fn stamp_of(path: &Path) -> Stamp {
    let meta = std::fs::metadata(path).ok()?;
    let modified = meta.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
    Some((meta.len(), modified))
}

#[cfg(test)]
#[path = "freeze_cache_tests.rs"]
mod tests;
