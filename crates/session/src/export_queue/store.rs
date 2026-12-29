// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! One atomic index per caller scope. The index lock protects short transactions, the
//! runner lock spans rendering. Both are released by the OS on abnormal termination.

use std::collections::{BTreeSet, HashSet};
use std::fs::{File, TryLockError};
use std::io;
use std::path::Component;

use super::*;

const VERSION: u32 = 1;
const MAX_INDEX: usize = 16 << 20;
const MAX_JOBS: usize = 1024;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Index {
    version: u32,
    next: u64,
    pub(super) jobs: Vec<Job>,
}

impl Index {
    pub(super) fn allocate(&mut self) -> Result<u64, CommandError> {
        if self.jobs.len() >= MAX_JOBS {
            return Err("remove a job before adding another".into());
        }
        let number = self.next;
        self.next = number.checked_add(1).ok_or("no job numbers left")?;
        Ok(number)
    }

    pub(super) fn position(&self, job: u64) -> Result<usize, CommandError> {
        self.jobs.iter().position(|j| j.job == job).ok_or_else(|| format!("no render job {job}").into())
    }

    pub(super) fn find(&self, job: u64) -> Result<&Job, CommandError> {
        self.jobs.get(self.position(job)?).ok_or_else(|| "unknown job".into())
    }

    pub(super) fn summary(&self, job: Option<u64>) -> Value {
        let jobs: Vec<_> = self
            .jobs
            .iter()
            .map(|j| {
                json!({
                    "job":j.job,"title":j.title,"path":j.path,"matrix":j.matrix,"files":j.files,
                    "overwrite":j.overwrite,"status":j.status,"error":j.error,"missing":j.missing,"warnings":j.warnings,
                })
            })
            .collect();
        json!({"job":job,"jobs":jobs})
    }

    pub(super) fn conflict<'a>(&self, job: u64, files: &'a [PathBuf]) -> Option<&'a PathBuf> {
        let key = |p: &PathBuf| PathBuf::from(p.to_string_lossy().to_lowercase());
        let mut reserved: BTreeSet<_> = self
            .jobs
            .iter()
            .filter(|j| j.job != job && j.status != Status::Finished)
            .flat_map(|j| j.files.iter().map(key))
            .collect();
        // Another file can also occupy a directory component of this output, or vice versa.
        files.iter().find(|file| {
            let path = key(file);
            if path.ancestors().any(|ancestor| reserved.contains(ancestor))
                || reserved.range(path.clone()..).next().is_some_and(|other| other.starts_with(&path))
            {
                return true;
            }
            reserved.insert(path);
            false
        })
    }

    fn validate(&self) -> Result<(), CommandError> {
        if self.version != VERSION {
            return Err(format!("unsupported render queue version {}", self.version).into());
        }
        let mut ids = HashSet::new();
        if self.next == 0
            || self.jobs.len() > MAX_JOBS
            || self.jobs.iter().any(|j| {
                j.job == 0
                    || j.job >= self.next
                    || !ids.insert(j.job)
                    || !j.matrix.is_object()
                    || !j.path.is_absolute()
                    || j.files.is_empty()
                    || j.files.len() > 4096
                    || (j.status == Status::Finished) != j.capture.is_none()
            })
        {
            return Err("invalid render queue index".into());
        }
        Ok(())
    }
}

pub(super) struct Store<'a> {
    root: PathBuf,
    reads: Option<&'a [PathBuf]>,
    writes: Option<&'a [PathBuf]>,
}

fn error(e: io::Error) -> CommandError {
    format!("render queue: {e}").into()
}

pub(super) fn plain(path: &Path) -> Result<(), CommandError> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(error(e)),
        Ok(_) => Err(format!("{} is not a plain file", path.display()).into()),
    }
}

fn directory(path: &Path) -> Result<(), CommandError> {
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.recursive(true).create(path).map_err(error)?;
    if !fs::symlink_metadata(path).map_err(error)?.is_dir() {
        return Err(format!("{} is not a plain folder", path.display()).into());
    }
    Ok(())
}

impl<'a> Store<'a> {
    pub(super) fn desktop(root: PathBuf) -> Self {
        Self { root, reads: None, writes: None }
    }

    pub(super) fn confined(base: PathBuf, reads: &'a [PathBuf], writes: &'a [PathBuf]) -> Result<Self, CommandError> {
        if writes.is_empty() {
            return Err("no write root for the render queue".into());
        }
        directory(&base)?;
        let key = serde_json::to_vec(&(reads, writes)).map_err(|e| e.to_string())?;
        let root = base.join(format!("agent-{}", capture::digest(&key)));
        Ok(Self { root, reads: Some(reads), writes: Some(writes) })
    }

    pub(super) fn settings(&self) -> Option<&Path> {
        self.root.parent()
    }

    pub(super) fn restricted(&self) -> bool {
        self.reads.is_some()
    }

    /// A disk dependency must still be the same real file below the caller's current roots.
    pub(super) fn readable(&self, path: &Path) -> Result<PathBuf, CommandError> {
        let real = path.canonicalize().map_err(|e| format!("{}: {e}", path.display()))?;
        if self.reads.is_some_and(|roots| !roots.iter().any(|r| real.starts_with(r))) {
            return Err("the media file is outside the read roots".into());
        }
        if !real.is_file() {
            return Err(format!("{} is not a file", path.display()).into());
        }
        Ok(real)
    }

    pub(super) fn destination(&self, text: &str) -> Result<PathBuf, CommandError> {
        if text.trim().is_empty() {
            return Err("choose an output folder".into());
        }
        let path = std::path::absolute(text).map_err(error)?;
        let real = match fs::symlink_metadata(&path) {
            Ok(m) if m.is_dir() => path.canonicalize().map_err(error)?,
            Ok(_) => return Err("the output folder must be a plain directory".into()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                let parent = path.parent().ok_or("the output folder needs a parent")?.canonicalize().map_err(error)?;
                parent.join(path.file_name().ok_or("invalid output folder name")?)
            }
            Err(e) => return Err(error(e)),
        };
        if self.writes.is_some_and(|roots| !roots.iter().any(|r| real.starts_with(r))) {
            return Err("the destination is outside the write roots".into());
        }
        Ok(real)
    }

    /// Check every component of every expanded path, including a subfolder created since
    /// enqueueing. The matrix writer repeats the link and replacement checks at publication.
    pub(super) fn outputs(&self, path: &Path, files: &[PathBuf]) -> Result<(), CommandError> {
        if self.destination(path.to_str().ok_or("invalid output folder")?)? != path {
            return Err("the output folder has moved".into());
        }
        let private = self.root.canonicalize().map_err(error)?;
        for file in files {
            let relative = file.strip_prefix(path).map_err(|_| "output outside destination")?;
            if relative.as_os_str().is_empty() || file.starts_with(&private) {
                return Err("invalid render destination".into());
            }
            let mut probe = path.to_path_buf();
            for component in relative.components() {
                let Component::Normal(name) = component else { return Err("invalid render path".into()) };
                probe.push(name);
                match fs::symlink_metadata(&probe) {
                    Err(e) if e.kind() == io::ErrorKind::NotFound => break,
                    Err(e) => return Err(error(e)),
                    Ok(m) if (probe == *file && m.is_file()) || (probe != *file && m.is_dir()) => {}
                    Ok(_) => return Err(format!("{} is a link or has the wrong file type", probe.display()).into()),
                }
            }
        }
        Ok(())
    }

    fn file(&self, name: &str) -> Result<PathBuf, CommandError> {
        let path = self.root.join(name);
        plain(&path)?;
        Ok(path)
    }

    pub(super) fn asset(&self, key: &str, ext: &str) -> Result<PathBuf, CommandError> {
        if !valid_key(key) {
            return Err("invalid queue asset key".into());
        }
        self.file(&format!("{key}.{ext}"))
    }

    pub(super) fn atomic(&self, path: &Path, bytes: &[u8]) -> Result<(), CommandError> {
        plain(&suhina_fs::beside(path))?;
        suhina_fs::write_atomic(path, bytes).map_err(error)
    }

    pub(super) fn preset_file(&self, write: bool) -> Result<(PathBuf, Option<File>), CommandError> {
        directory(&self.root)?;
        let lock = if write {
            let lock = self.open_lock("presets.lock")?;
            lock.try_lock().map_err(|_| "export presets are in use")?;
            Some(lock)
        } else {
            None
        };
        Ok((self.file("presets.json")?, lock))
    }

    fn open_lock(&self, name: &str) -> Result<File, CommandError> {
        File::options().create(true).truncate(false).read(true).write(true).open(self.file(name)?).map_err(error)
    }

    pub(super) fn runner(&self) -> Result<Option<File>, CommandError> {
        let lock = self.open_lock("worker.lock")?;
        match lock.try_lock() {
            Ok(()) => Ok(Some(lock)),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(e) => Err(format!("cannot lock render queue: {e}").into()),
        }
    }

    fn load(&self) -> Result<Index, CommandError> {
        let path = self.file("queue.json")?;
        let index: Index = match suhina_fs::read_plain(&path, MAX_INDEX) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| format!("invalid render queue: {e}"))?,
            Err(suhina_fs::ReadError::Io(e)) if e.kind() == io::ErrorKind::NotFound => {
                Index { version: VERSION, next: 1, jobs: vec![] }
            }
            Err(e) => return Err(e.message(&path, MAX_INDEX).into()),
        };
        index.validate()?;
        Ok(index)
    }

    pub(super) fn read(&self) -> Result<(File, Index), CommandError> {
        directory(&self.root)?;
        let lock = self.open_lock("index.lock")?;
        lock.lock().map_err(error)?;
        let mut index = self.load()?;
        if index.jobs.iter().any(|j| j.status == Status::Running) && self.runner()?.is_some() {
            for j in index.jobs.iter_mut().filter(|j| j.status == Status::Running) {
                j.status = Status::Paused;
                j.overwrite = false;
                j.error = "Interrupted. Check the destination before resuming.".into();
            }
            self.save(&index)?;
        }
        Ok((lock, index))
    }

    pub(super) fn list(&self) -> Result<Value, CommandError> {
        // Opening the dialog must not wait on a worker capturing large media. The
        // index is atomically replaced, so this always sees a complete generation.
        directory(&self.root)?;
        let index = self.load()?;
        if index.jobs.iter().any(|j| j.status == Status::Running) && self.runner()?.is_some() {
            return self.read().map(|(_lock, index)| index.summary(None));
        }
        Ok(index.summary(None))
    }

    pub(super) fn save(&self, index: &Index) -> Result<(), CommandError> {
        index.validate()?;
        let bytes = serde_json::to_vec(index).map_err(|e| e.to_string())?;
        if bytes.len() > MAX_INDEX {
            return Err("the render queue is full".into());
        }
        self.atomic(&self.file("queue.json")?, &bytes)?;
        self.collect(index);
        Ok(())
    }

    /// Only our two content-addressed asset types are eligible for removal. A failed
    /// write leaves the previous index and all its assets intact.
    pub(super) fn collect(&self, index: &Index) {
        let keep: HashSet<&str> =
            index.jobs.iter().filter_map(|j| j.capture.as_ref()).flat_map(Capture::keys).collect();
        if let Ok(files) = fs::read_dir(&self.root) {
            for file in files.take(suhina_fs::MAX_LISTED).flatten() {
                let name = file.file_name();
                let Some((key, "suhina" | "pcm")) = name.to_str().and_then(|n| n.rsplit_once('.')) else { continue };
                if valid_key(key) && !keep.contains(key) && file.file_type().is_ok_and(|ty| ty.is_file()) {
                    let _ = fs::remove_file(file.path());
                }
            }
        }
    }

    pub(super) fn cancel_path(&self, job: u64) -> PathBuf {
        self.root.join(format!("cancel-{job}"))
    }

    pub(super) fn request_cancel(&self, job: u64) -> Result<(), CommandError> {
        let path = self.cancel_path(job);
        plain(&path)?;
        self.atomic(&path, b"cancel")
    }
}

fn valid_key(key: &str) -> bool {
    key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit())
}
