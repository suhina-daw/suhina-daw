// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! One full precision store per graph traversal. Cells occupy disjoint sample intervals.
//! Large jobs use a single temporary file, even when there are thousands of ranges.
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

pub(super) const MEMORY_SAMPLES: usize = 16 * 1024 * 1024;

pub(super) enum Scratch {
    Memory(Vec<f32>),
    Disk(Mutex<File>, Temporary),
}

pub(super) struct Temporary(PathBuf);

impl Drop for Temporary {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

impl Scratch {
    pub fn new(folder: &Path, samples: usize) -> io::Result<Self> {
        if samples <= MEMORY_SAMPLES {
            return Ok(Self::Memory(vec![0.0; samples]));
        }
        static NEXT: AtomicU64 = AtomicU64::new(0);
        for _ in 0..64 {
            let path =
                folder.join(format!(".suhina-audio-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
            match File::create_new(&path) {
                Ok(file) => return Ok(Self::Disk(Mutex::new(file), Temporary(path))),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
        }
        Err(io::Error::other("could not create an export scratch file"))
    }

    pub fn read(&self, offset: usize, out: &mut [f32]) -> io::Result<()> {
        match self {
            Self::Memory(data) => out.copy_from_slice(
                data.get(offset..offset + out.len()).ok_or_else(|| io::Error::other("invalid sample range"))?,
            ),
            Self::Disk(file, _keep) => {
                let mut file = file.lock().map_err(|_| io::Error::other("export scratch unavailable"))?;
                file.seek(SeekFrom::Start(offset as u64 * 4))?;
                let mut bytes = [0u8; 16384];
                for block in out.chunks_mut(4096) {
                    let chunk =
                        bytes.get_mut(..block.len() * 4).ok_or_else(|| io::Error::other("invalid read size"))?;
                    file.read_exact(chunk)?;
                    for (dst, src) in block.iter_mut().zip(chunk.as_chunks::<4>().0) {
                        *dst = f32::from_le_bytes(*src);
                    }
                }
            }
        }
        Ok(())
    }

    pub fn write(&mut self, offset: usize, samples: &[f32]) -> io::Result<()> {
        match self {
            Self::Memory(data) => data
                .get_mut(offset..offset + samples.len())
                .ok_or_else(|| io::Error::other("invalid sample range"))?
                .copy_from_slice(samples),
            Self::Disk(file, _) => {
                let file = file.get_mut().map_err(|_| io::Error::other("export scratch unavailable"))?;
                file.seek(SeekFrom::Start(offset as u64 * 4))?;
                let mut bytes = [0u8; 4096];
                for block in samples.chunks(1024) {
                    for (src, dst) in block.iter().zip(bytes.as_chunks_mut::<4>().0) {
                        *dst = src.to_le_bytes();
                    }
                    file.write_all(
                        bytes.get(..block.len() * 4).ok_or_else(|| io::Error::other("invalid write size"))?,
                    )?;
                }
            }
        }
        Ok(())
    }
}
