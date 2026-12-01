// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Where a frozen track's render is kept (`docs/spec/track-freeze.md` › The cache): a 32-bit
//! float WAV file in the settings folder's `freeze` folder, named by a key taken from everything
//! the render depends on, so the same track in the same state finds the same file again and a
//! changed one does not. The render is derived data: never in the project, never beside its
//! samples (ADR 0026 › 5).

use std::path::{Path, PathBuf};

use suhina_model::{AudioRegion, LaneData, Project, TrackId};

/// The cache's version: a change to what the render holds or how the key is taken raises it, and
/// files of another version are no longer found.
const VERSION: &str = "freeze-1";

/// The folder under the settings folder that holds the frozen files.
pub(crate) const FOLDER: &str = "freeze";

/// What an audio file is known by in the key: its size in bytes and its modification time in
/// seconds since 1970, or `None` when it cannot be read (then it counts as missing).
pub(crate) type Stamp = Option<(u64, u64)>;

/// The cache key of `track`'s freeze at `sample_rate`: a SHA-256 hash, in hexadecimal, of the
/// project the freeze renders ([`suhina_engine::freeze_project`]), the sample rate and the stamp
/// of each audio file the render plays (`stamp`, by region).
pub(crate) fn key(
    project: &Project,
    track: TrackId,
    sample_rate: u32,
    stamp: &dyn Fn(&AudioRegion) -> Stamp,
) -> String {
    use sha2::{Digest, Sha256};
    let rendered = suhina_engine::freeze_project(project, track);
    let mut hasher = Sha256::new();
    hasher.update(VERSION.as_bytes());
    hasher.update(sample_rate.to_le_bytes());
    hasher.update(format!("{rendered:?}").as_bytes());
    for content in &rendered.contents {
        for lane in content.lanes.iter() {
            if let LaneData::Audio(region) = &lane.data {
                hasher.update(region.pool_key().as_bytes());
                match stamp(region) {
                    Some((size, modified)) => {
                        hasher.update(size.to_le_bytes());
                        hasher.update(modified.to_le_bytes());
                    }
                    None => hasher.update(b"missing"),
                }
            }
        }
    }
    hasher.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// The file a freeze with `key` is kept in, under the settings folder `settings`.
pub(crate) fn path(settings: &Path, key: &str) -> PathBuf {
    settings.join(FOLDER).join(format!("{key}.wav"))
}

/// Writes a freeze's render (interleaved stereo at `sample_rate`) as the file of `key`, through
/// the writer every export uses: staged beside it and moved in whole, so a reader never sees half
/// a file and a failed write leaves none.
pub(crate) fn write(settings: &Path, key: &str, sample_rate: u32, samples: &[f32]) -> Result<PathBuf, String> {
    use suhina_media::write::{AudioFileSpec, WriteMode, write_audio_file};
    let file = path(settings, key);
    let folder = file.parent().unwrap_or(settings);
    std::fs::create_dir_all(folder).map_err(|e| format!("could not make {}: {e}", folder.display()))?;
    write_audio_file(&file, samples, &AudioFileSpec::float_wav(sample_rate), WriteMode::Replace)
        .map_err(|e| format!("could not write {e}"))?;
    Ok(file)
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
