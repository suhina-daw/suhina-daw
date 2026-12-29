// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! A project snapshot has its own identity, independent of the job's editable output
//! settings. File identities are checked before loading anything into the render graph.
//! Only private, transient sample data needs a second copy on disk.

use std::collections::{BTreeMap, HashMap};
use std::io::{self, Read};
use std::sync::Arc;

use sha2::{Digest, Sha256};
use suhina_model::{AudioData, DeviceKind, LaneData, walk_devices};

use super::*;

const MAX_PROJECT: usize = 512 << 20;
const MAX_PCM: usize = 1 << 30;
const MAX_MEDIA_BYTES: u64 = 8 << 30;

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Capture {
    project: String,
    implicit_tones: bool,
    media: BTreeMap<String, Media>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Media {
    /// A stable file's canonical path and byte digest. Neither is used for private samples.
    path: Option<PathBuf>,
    digest: Option<String>,
    private: bool,
    /// A decoded signal per whole-file or stem key. Its digest is also its private cache
    /// key if the file had no durable location.
    signals: BTreeMap<String, String>,
}

#[derive(Default)]
struct Reference {
    absolute: Option<String>,
    keys: BTreeMap<String, Option<u16>>,
    device: Option<String>,
    faust: bool,
    identity: Option<suhina_model::InstrumentSourceIdentity>,
}

/// Resolve recorded origins on the session's thread. A replacement found later at the
/// same relative path must never be treated as the source the person chose.
impl Session {
    pub(crate) fn queue_origins(&self) -> HashMap<String, PathBuf> {
        let mut origins = HashMap::new();
        for source in crate::freeze_cache::sources(&self.project) {
            if origins.contains_key(source.name()) {
                continue;
            }
            let path = match source {
                crate::freeze_cache::Source::Audio { file, absolute } => self.loaded_path(file, absolute),
                crate::freeze_cache::Source::Device(name) => self.resolve_device_file(name).filter(|p| p.is_file()),
            };
            if let Some(path) = path {
                origins.insert(source.name().to_owned(), path);
            }
        }
        for (_, device) in self.project.channels.iter().flat_map(|c| walk_devices(&c.devices)) {
            if let DeviceKind::Faust { path } = &device.kind
                && Path::new(path).is_absolute()
                && suhina_media::on_local_disk(Path::new(path))
            {
                origins.insert(path.clone(), PathBuf::from(path));
            }
        }
        origins
    }
}

fn references(project: &Project) -> Result<BTreeMap<String, Reference>, CommandError> {
    let mut refs = BTreeMap::<String, Reference>::new();
    for content in &project.contents {
        for lane in &content.lanes {
            if let LaneData::Audio(r) = &lane.data
                && !r.file.is_empty()
            {
                let entry = refs.entry(r.file.clone()).or_default();
                if entry.absolute.is_none() {
                    entry.absolute = r.absolute_file.clone();
                }
                let key = r.pool_key().into_owned();
                entry.keys.insert(key, r.stream);
            }
        }
    }
    for (_, device) in project.channels.iter().flat_map(|c| walk_devices(&c.devices)) {
        if let Some(file) = device.sample_file() {
            let entry = refs.entry(file.into()).or_default();
            entry.keys.insert(file.into(), None);
            if entry.absolute.is_none() {
                entry.absolute = device.sample_absolute_file().map(str::to_owned);
            }
            if let Some(identity) = device.instrument_source_identity()? {
                if entry.identity.is_some_and(|other| other != identity) {
                    return Err("conflicting sample identities".into());
                }
                entry.identity = Some(identity);
            }
        }
        if let Some((file, kind)) = crate::device_files::named_file(device) {
            refs.entry(file.into()).or_default().device = Some(kind.into());
        }
        if let DeviceKind::Faust { path } = &device.kind {
            refs.entry(path.clone()).or_default().faust = true;
        }
    }
    Ok(refs)
}

impl Capture {
    pub(super) fn keys(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.project.as_str())
            .chain(self.media.values().filter(|m| m.private).flat_map(|m| m.signals.values().map(String::as_str)))
    }

    pub(super) fn new(
        store: &Store<'_>,
        data: &ExportData,
        missing: &mut Vec<String>,
        progress: &ExportProgress,
    ) -> Result<Self, CommandError> {
        check(progress)?;
        let mut media = BTreeMap::new();
        for (file, reference) in references(&data.project)? {
            check(progress)?;
            if reference.device.is_some() && file.starts_with("builtin:") && reference.keys.is_empty() {
                continue;
            }
            let path = locate(store, data, &file, &reference);
            // Neither temporary PCM nor a desktop's previously decoded pool is a read
            // capability for an agent. Require the exact source to be readable here.
            if store.restricted() {
                store
                    .readable(path.as_deref().ok_or("media without a granted origin cannot be queued by an agent")?)?;
            }
            let private = !store.restricted()
                && !reference.faust
                && reference.device.is_none()
                && (path.as_ref().is_some_and(|path| data.imported_media.contains(path))
                    || (path.is_none() && !data.origins.contains_key(&file)));
            let mut item = Media { private, ..Media::default() };
            if let Some(path) = path.filter(|_| !private) {
                if let Ok(real) = store.readable(&path) {
                    item.digest = Some(file_digest(&real, progress)?);
                    item.path = Some(real);
                } else {
                    missing.push(file.clone());
                }
            } else if !private {
                missing.push(file.clone());
            }
            for key in reference.keys.keys() {
                if let Some(audio) = data.audio.files.get(key) {
                    let hash = signal_digest(audio, progress)?;
                    if private {
                        cache(store, &hash, audio, progress)?;
                    }
                    item.signals.insert(key.clone(), hash);
                } else if !missing.contains(&file) {
                    missing.push(file.clone());
                }
            }
            media.insert(file, item);
        }
        check(progress)?;
        let text = suhina_project_file::to_json(&data.project);
        if text.is_empty() || text.len() > MAX_PROJECT {
            return Err("the project cannot be stored in a queue snapshot".into());
        }
        let project = digest(text.as_bytes());
        let target = store.asset(&project, "suhina")?;
        store.atomic(&target, text.as_bytes())?;
        Ok(Self { project, media, implicit_tones: data.implicit_tones })
    }

    pub(super) fn project(&self, store: &Store<'_>) -> Result<Project, CommandError> {
        let path = store.asset(&self.project, "suhina")?;
        let bytes = suhina_fs::read_plain(&path, MAX_PROJECT).map_err(|e| e.message(&path, MAX_PROJECT))?;
        if digest(&bytes) != self.project {
            return Err("the private project snapshot changed".into());
        }
        suhina_project_file::from_json(std::str::from_utf8(&bytes).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string().into())
    }

    pub(super) fn relink(
        &mut self,
        store: &Store<'_>,
        source: &str,
        path: &Path,
        progress: &ExportProgress,
    ) -> Result<(), CommandError> {
        let reference = references(&self.project(store)?)?.remove(source).ok_or("not a file of this render job")?;
        let media = self.media.get_mut(source).ok_or("not a file of this render job")?;
        let real = store.readable(path)?;
        let hash = file_digest(&real, progress)?;
        if media.digest.as_ref().is_some_and(|expected| *expected != hash) {
            return Err("the selected file does not match the captured file".into());
        }
        // An initially missing dependency has no byte identity yet. Validate the choice
        // before recording one, so an unreadable candidate cannot block later corrections.
        let replacement =
            Media { private: false, path: Some(real), digest: Some(hash), signals: media.signals.clone() };
        replacement.load(store, &reference, 48_000, progress)?;
        *media = replacement;
        Ok(())
    }

    pub(super) fn restore(
        &self,
        store: &Store<'_>,
        context: &ExportData,
        job: &Job,
        progress: &ExportProgress,
        missing: &mut Vec<String>,
    ) -> Result<ExportData, CommandError> {
        check(progress)?;
        let project = self.project(store)?;
        let files = export_preview(&project, &job.title, &job.path, &job.matrix)?;
        if files != job.files {
            return Err("the job's output names have changed. Edit it to confirm new names.".into());
        }
        store.outputs(&job.path, &files)?;
        let mut data = ExportData {
            project,
            title: job.title.clone(),
            implicit_tones: self.implicit_tones,
            warnings: job.warnings.clone(),
            plugins: context.plugins.clone(),
            audio: Default::default(),
            assets: Default::default(),
            origins: Default::default(),
            folder: None,
            trusted: Default::default(),
            frozen: Default::default(),
            imported_media: vec![],
        };
        let rate = job
            .matrix
            .get("formats")
            .and_then(|v| v.get(0))
            .and_then(|v| v.get("sampleRate"))
            .and_then(Value::as_u64)
            .and_then(|n| u32::try_from(n).ok())
            .unwrap_or(48_000);
        let mut problem = None;
        let mut bytes = 0u64;
        for (file, reference) in references(&data.project)? {
            check(progress)?;
            if let Some(kind) = &reference.device
                && let Some((id, name)) = suhina_device_registry::builtin_file_key_parts(&file)
            {
                if id != kind {
                    return Err("a shipped file belongs to another device".into());
                }
                data.assets.set(&file, suhina_device_registry::load_builtin_file(id, name, rate)?);
                if reference.keys.is_empty() {
                    continue;
                }
            }
            let item = self.media.get(&file).ok_or("the snapshot is missing a media reference")?;
            let loaded = match item.load(store, &reference, rate, progress) {
                Ok(media) => media,
                Err(e) => {
                    check(progress)?;
                    missing.push(file.clone());
                    problem.get_or_insert(format!("{file}: {e}"));
                    continue;
                }
            };
            for (key, signal) in loaded.signals {
                bytes = bytes.saturating_add((signal.samples.len() as u64).saturating_mul(4));
                if bytes > MAX_MEDIA_BYTES {
                    return Err("queue audio exceeds the decoded size limit".into());
                }
                data.audio.files.insert(key, Arc::new(signal));
            }
            if let Some(asset) = loaded.asset {
                data.assets.set(&file, asset);
            }
            if let Some(origin) = &item.path {
                data.origins.insert(file, origin.clone());
            }
        }
        if let Some(error) = problem {
            return Err(error.into());
        }
        for channel in &mut data.project.channels {
            suhina_model::visit_devices_mut(&mut channel.devices, &mut |device| {
                if let DeviceKind::Faust { path } = &mut device.kind
                    && let Some(resolved) = data.origins.get(path)
                {
                    *path = resolved.display().to_string();
                }
            });
        }
        if !store.restricted() && !self.media.values().any(|m| m.private) {
            data.frozen = crate::FrozenFiles::for_queue(&data.project, &data.origins, store.settings());
        }
        Ok(data)
    }
}

fn locate(store: &Store<'_>, data: &ExportData, file: &str, r: &Reference) -> Option<PathBuf> {
    if let Some(origin) = data.origins.get(file) {
        return Some(origin.clone());
    }
    if store.restricted() || r.faust {
        // A plausible path is not a recorded origin. It might name a different file.
        return None;
    }
    let root = data.folder.as_deref().unwrap_or_else(|| Path::new("."));
    suhina_media::locate(file, r.absolute.as_deref().or(Some(file)), root, &data.trusted)
}

#[derive(Default)]
struct Loaded {
    signals: Vec<(String, AudioData)>,
    asset: Option<suhina_device_registry::DeviceAsset>,
}

impl Media {
    fn load(
        &self,
        store: &Store<'_>,
        r: &Reference,
        rate: u32,
        progress: &ExportProgress,
    ) -> Result<Loaded, CommandError> {
        let mut loaded = Loaded::default();
        let Some(path) = &self.path else {
            if !self.private || store.restricted() || r.faust || r.device.is_some() {
                return Err("the recorded source is missing".into());
            }
            for key in r.keys.keys() {
                let hash = self.signals.get(key).ok_or("the sample is missing")?;
                loaded.signals.push((key.clone(), cached(store, hash, progress)?));
            }
            return Ok(loaded);
        };
        let real = store.readable(path)?;
        if &real != path || self.digest.as_ref() != Some(&file_digest(&real, progress)?) {
            return Err("the captured file has changed".into());
        }
        if let Some(kind) = &r.device {
            loaded.asset = Some(suhina_device_registry::load_file(kind, &real, rate)?);
        }
        let mut streams: Vec<_> = if r.keys.values().any(Option::is_some) {
            suhina_media::stems::decode_streams(&real)?.into_iter().map(Some).collect()
        } else {
            vec![]
        };
        for (key, stream) in &r.keys {
            check(progress)?;
            let audio = match stream {
                Some(n) => streams.get_mut(usize::from(*n)).and_then(Option::take).ok_or("missing audio stream")?,
                None => match r.identity {
                    Some(identity) => suhina_media::verified_source::decode_verified_source(&real, identity)?,
                    None => suhina_media::decode_file(&real)?,
                },
            };
            if let Some(expected) = self.signals.get(key)
                && signal_digest(&audio, progress)? != *expected
            {
                return Err("the decoded audio differs from the capture".into());
            }
            loaded.signals.push((key.clone(), audio));
        }
        Ok(loaded)
    }
}

fn check(progress: &ExportProgress) -> Result<(), CommandError> {
    if progress.cancelled() { Err(EXPORT_CANCELLED.into()) } else { Ok(()) }
}

pub(super) fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

fn file_digest(path: &Path, progress: &ExportProgress) -> Result<String, CommandError> {
    let mut file = fs::File::open(path).map_err(|e| e.to_string())?;
    let mut buffer = [0; 64 * 1024];
    let mut hasher = Sha256::new();
    let mut bytes = 0u64;
    loop {
        check(progress)?;
        let n = file.read(&mut buffer).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        bytes = bytes.saturating_add(n as u64);
        if bytes > MAX_MEDIA_BYTES {
            return Err("source is too large to verify".into());
        }
        hasher.update(&buffer[..n]);
    }
    Ok(hasher.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

// Private PCM is the rate, channel count and interleaved little-endian float words.
// Hash exactly what is written, including the header. Stream in bounded chunks.
fn pcm(audio: &AudioData, progress: &ExportProgress, mut write: impl FnMut(&[u8]) -> io::Result<()>) -> io::Result<()> {
    if !(1..=32).contains(&audio.channels)
        || !(1000..=384_000).contains(&audio.sample_rate)
        || audio.samples.len() > MAX_PCM / 4
        || !audio.samples.len().is_multiple_of(usize::from(audio.channels))
    {
        return Err(io::Error::other("invalid sample data"));
    }
    write(&audio.sample_rate.to_le_bytes())?;
    write(&audio.channels.to_le_bytes())?;
    let mut buffer = Vec::with_capacity(64 * 1024);
    for chunk in audio.samples.chunks(16 * 1024) {
        if progress.cancelled() {
            return Err(io::Error::other(EXPORT_CANCELLED));
        }
        buffer.clear();
        for sample in chunk {
            buffer.extend_from_slice(&sample.to_le_bytes());
        }
        write(&buffer)?;
    }
    Ok(())
}

fn signal_digest(audio: &AudioData, progress: &ExportProgress) -> Result<String, CommandError> {
    let mut hasher = Sha256::new();
    pcm(audio, progress, |chunk| {
        hasher.update(chunk);
        Ok(())
    })
    .map_err(|e| e.to_string())?;
    Ok(hasher.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

fn cache(store: &Store<'_>, key: &str, audio: &AudioData, progress: &ExportProgress) -> Result<(), CommandError> {
    let path = store.asset(key, "pcm")?;
    if path.is_file() && file_digest(&path, progress)? == key {
        return Ok(());
    }
    store::plain(&suhina_fs::beside(&path))?;
    suhina_fs::write_atomic_with(&path, |file| pcm(audio, progress, |bytes| file.write_all(bytes)))
        .map_err(|e| e.to_string().into())
}

fn cached(store: &Store<'_>, key: &str, progress: &ExportProgress) -> Result<AudioData, CommandError> {
    let path = store.asset(key, "pcm")?;
    let mut file = fs::File::open(path).map_err(|e| e.to_string())?;
    let mut rate = [0; 4];
    let mut channels = [0; 2];
    file.read_exact(&mut rate).and_then(|_| file.read_exact(&mut channels)).map_err(|e| e.to_string())?;
    let mut audio =
        AudioData { sample_rate: u32::from_le_bytes(rate), channels: u16::from_le_bytes(channels), samples: vec![] };
    let size = file.metadata().map_err(|e| e.to_string())?.len().saturating_sub(6);
    if size > MAX_PCM as u64 || !size.is_multiple_of(4) {
        return Err("invalid cached audio size".into());
    }
    let mut remaining = size as usize;
    audio.samples.try_reserve_exact(remaining / 4).map_err(|_| "not enough memory for queued audio")?;
    let mut buffer = [0; 64 * 1024];
    while remaining > 0 {
        check(progress)?;
        let len = buffer.len().min(remaining);
        file.read_exact(&mut buffer[..len]).map_err(|e| e.to_string())?;
        audio.samples.extend(buffer[..len].as_chunks::<4>().0.iter().copied().map(f32::from_le_bytes));
        remaining -= len;
    }
    if signal_digest(&audio, progress)? != key {
        return Err("the private sample cache changed".into());
    }
    Ok(audio)
}

/// Check a live render's already loaded audio and device assets without touching the
/// filesystem. A private sample or relink keeps its original lookup key in the graph.
pub fn media_problems(data: &ExportData) -> Result<(), CommandError> {
    for (_, device) in data.project.channels.iter().flat_map(|c| walk_devices(&c.devices)) {
        if !device.enabled {
            continue;
        }
        match &device.kind {
            DeviceKind::Builtin(_) | DeviceKind::Group(_) | DeviceKind::Sd => {}
            DeviceKind::Foreign { .. } => return Err(format!("{} is unavailable", device.name).into()),
            _ if data.plugins.is_none() => return Err(format!("{} needs a plug-in host", device.name).into()),
            _ => {}
        }
    }
    for (name, reference) in references(&data.project)? {
        if reference.keys.keys().any(|key| !data.audio.files.contains_key(key))
            || (reference.device.is_some() && data.assets.get(&name).is_none())
        {
            return Err(format!("{name} is missing. Locate it in Missing files before exporting.").into());
        }
    }
    Ok(())
}

/// Every external file used by a matrix export, for checking a client's current grants.
/// A previously decoded sample without a known origin cannot be authorized by its name.
pub fn media_origins(data: &ExportData) -> Result<Vec<&Path>, CommandError> {
    let mut paths = Vec::new();
    for (name, reference) in references(&data.project)? {
        if reference.device.is_some() && reference.keys.is_empty() && name.starts_with("builtin:") {
            continue;
        }
        let origin = data
            .origins
            .get(&name)
            .filter(|p| p.is_absolute())
            .ok_or("media without a granted origin cannot be exported by an agent")?;
        paths.push(origin.as_path());
    }
    Ok(paths)
}
