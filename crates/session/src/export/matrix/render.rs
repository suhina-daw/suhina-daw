// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Turn compatible matrix cells into one traversal. A group of encoders reads
//! the retained samples only after the graph has finished using them.
use super::*;
use crate::export::scratch::{MEMORY_SAMPLES, Scratch};
use std::collections::BTreeMap;
use suhina_engine::ExportMode;

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Pass {
    rate: u32,
    isolated: Option<Source>,
    gate: Option<u64>,
}

struct Cell<'a> {
    source: &'a Source,
    start: u64,
    stop: u64,
    offset: usize,
    samples: usize,
    peak: f32,
}

fn io_error(e: std::io::Error) -> CommandError {
    format!("export storage: {e}").into()
}

impl Cell<'_> {
    /// Take only the intersection of this cell with the current compensated block.
    fn capture(
        &mut self,
        store: &mut Scratch,
        renderer: &Renderer,
        main: &[f32],
        first: u64,
        channels: usize,
        isolated: bool,
    ) -> Result<(), CommandError> {
        let begin = self.start.max(first);
        let end = self.stop.min(first + (main.len() / 2) as u64);
        if begin >= end {
            return Ok(());
        }
        let region = (begin - first) as usize * 2..(end - first) as usize * 2;
        let mut buffer = [0.0f32; BLOCK_FRAMES * 2];
        let stereo = buffer.get_mut(..region.len()).ok_or("invalid block length")?;
        if isolated || self.source.tracks.is_empty() {
            stereo.copy_from_slice(main.get(region).ok_or("invalid main block")?);
        } else {
            for id in &self.source.tracks {
                let tap = renderer
                    .export_tap(TrackId(*id))
                    .and_then(|block| block.get(region.clone()))
                    .ok_or_else(|| format!("track {id} has no render output"))?;
                for (sum, sample) in stereo.iter_mut().zip(tap) {
                    *sum += sample;
                }
            }
        }
        let mut mono = [0.0; BLOCK_FRAMES];
        let mut incoming = if channels == 1 {
            for (dest, [l, r]) in mono.iter_mut().zip(stereo.as_chunks::<2>().0) {
                *dest = (l + r) * 0.5;
            }
            mono.get(..stereo.len() / 2).ok_or("invalid mono block")?
        } else {
            &*stereo
        };
        let mut position = (begin - self.start) as usize * channels;
        while !incoming.is_empty() {
            let at = position % self.samples;
            let (part, rest) = incoming.split_at(incoming.len().min(self.samples - at));
            let mut folded = [0.0; BLOCK_FRAMES * 2];
            let out = if position >= self.samples {
                let previous = folded.get_mut(..part.len()).ok_or("invalid loop block")?;
                store.read(self.offset + at, previous).map_err(io_error)?;
                for (a, b) in previous.iter_mut().zip(part) {
                    *a += b;
                }
                &*previous
            } else {
                part
            };
            for s in out {
                self.peak = self.peak.max(s.abs());
            }
            store.write(self.offset + at, out).map_err(io_error)?;
            position += part.len();
            incoming = rest;
        }
        Ok(())
    }
}

struct Encoded {
    index: usize,
    file: write::StagedAudio,
    summary: Value,
}

struct Encode<'a> {
    store: &'a Scratch,
    channels: u8,
    overwrite: bool,
    normalize: bool,
    progress: &'a ExportProgress,
}

impl Encode<'_> {
    fn stage(&self, cell: &Cell<'_>, file: &Output, index: usize, done: &AtomicU64) -> Result<Encoded, CommandError> {
        let mut cursor = cell.offset;
        let peak = if self.normalize && cell.peak > 0.0 { 10f32.powf(-0.3 / 20.0) } else { cell.peak };
        let gain = if peak == cell.peak { 1.0 } else { peak / cell.peak };
        let mut read = |samples: &mut [f32]| {
            self.store.read(cursor, samples).map_err(|e| e.to_string())?;
            cursor += samples.len();
            if gain != 1.0 {
                for x in samples {
                    *x *= gain;
                }
            }
            Ok(())
        };
        let frames = cell.samples / usize::from(self.channels);
        let mut counted = 0u64;
        let mut report = |fraction: f32| {
            let now = (fraction.clamp(0.0, 1.0) * frames as f32).round() as u64;
            let delta = now.saturating_sub(counted);
            counted = now;
            let total = done.fetch_add(delta, Ordering::Relaxed) + delta;
            self.progress.done.fetch_max(total, Ordering::Relaxed);
        };
        let spec = &file.spec;
        let staged = write::stage_audio_file(
            &file.path,
            write::AudioBlocks { channels: self.channels, samples: cell.samples, read: &mut read },
            spec,
            write::WriteMode::Export { overwrite: self.overwrite },
            &mut report,
            &|| self.progress.cancelled(),
        )?;
        let summary = json!({"path":file.path.display().to_string(),"format":spec.format.name(),"channels":self.channels,
            "sample_rate":spec.sample_rate,"frames":frames,"seconds":frames as f64/f64::from(spec.sample_rate),"peak":peak,
            "bit_depth":spec.format.has_depth().then(||spec.depth.name())});
        Ok(Encoded { index, file: staged, summary })
    }
}

fn available_space(root: &Path) -> Option<u64> {
    let real = std::fs::canonicalize(root).ok()?;
    let disks = sysinfo::Disks::new_with_refreshed_list().ok()?;
    disks
        .iter()
        .filter(|disk| real.starts_with(disk.mount_point()))
        .max_by_key(|disk| disk.mount_point().components().count())
        .map(sysinfo::Disk::available_space)
}

struct Batch<'a> {
    data: &'a ExportData,
    job: &'a Matrix,
    root: &'a Path,
    overwrite: bool,
    progress: &'a ExportProgress,
    destination: PathBuf,
    lengths: BTreeMap<u32, u64>,
}

impl Pass {
    fn render(&self, batch: &mut Batch<'_>, outputs: &[(usize, &Output)]) -> Result<Vec<Encoded>, CommandError> {
        let (data, job, root, overwrite, progress) =
            (batch.data, batch.job, batch.root, batch.overwrite, batch.progress);
        if progress.cancelled() {
            return Err(EXPORT_CANCELLED.into());
        }
        progress.preparing();
        if let Some((_, file)) = outputs.first() {
            progress.writing(&file.path);
        }
        let tracks: Vec<_> = outputs
            .iter()
            .flat_map(|(_, f)| f.source.tracks.iter().copied())
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .map(TrackId)
            .collect();
        let mode = match &self.isolated {
            None => ExportMode::Shared(&tracks),
            Some(src) => {
                ExportMode::Mix { tracks: &tracks, routed: src.routed, returns: job.returns, main_fx: job.main_fx }
            }
        };
        // A pre-rendered bus contains the full sum. Isolation and event stops need the live graph.
        let live = crate::FrozenFiles::default();
        let cache = if self.gate.is_some() || self.isolated.is_some() { &live } else { &data.frozen };
        let (frozen, started) =
            cache.start(&data.project, &data.audio, data.plugins.as_deref(), self.rate, data.implicit_tones);
        if !started.notices.is_empty() {
            return Err(started.notices.join("\n").into());
        }
        let mut renderer = Renderer::for_export(
            &data.project,
            RenderInputs::from_audio(&data.audio, crate::devices())
                .with_assets(&data.assets)
                .with_plugins(started.plugins)
                .with_frozen(frozen),
            self.rate,
            mode,
        )
        .map_err(|e| e.to_string())?;
        renderer.set_implicit_tones(data.implicit_tones);
        renderer.set_follow_loop(false);
        if let Some(frame) = self.gate {
            renderer.set_export_end(frame);
        }
        let latency = u64::from(renderer.latency());
        let channels = if job.mono { 1usize } else { 2 };
        let mut count = 0usize;
        let mut cells = Vec::new();
        let mut distinct = BTreeMap::new();
        let mut writers = Vec::new();
        let mut work = 0u64;
        let mut last = 0;
        for &(index, file) in outputs {
            // Shared passes sort first. Use the same whole length even when a
            // subsequent isolated pass has to replace frozen tracks with live devices.
            let end = file.end.unwrap_or_else(|| *batch.lengths.entry(self.rate).or_insert_with(|| renderer.length()));
            let stop = end + file.extra;
            if stop <= file.start || stop > (MAX_RANGE_SECONDS * f64::from(self.rate)) as u64 {
                return Err("invalid export length".into());
            }
            last = last.max(stop + latency);
            let frames = if job.tail_mode == Tail::Wrap { end } else { stop } - file.start;
            let size = usize::try_from(frames).ok().and_then(|n| n.checked_mul(channels)).ok_or("file too long")?;
            let key = (&file.source, file.start, end, file.extra);
            let id = match distinct.get(&key) {
                Some(&id) => id,
                None => {
                    let id = cells.len();
                    cells.push(Cell {
                        source: &file.source,
                        start: file.start + latency,
                        stop: stop + latency,
                        offset: count,
                        samples: size,
                        peak: 0.0,
                    });
                    count = count.checked_add(size).ok_or("too many samples")?;
                    distinct.insert(key, id);
                    id
                }
            };
            work += frames;
            writers.push((index, file, id));
        }
        // Free space is advisory. Files may share a volume with other jobs and compressed
        // sizes are unknown, so still handle every I/O error when staging.
        let scratch = if count > MEMORY_SAMPLES { count as u64 * 4 } else { 0 };
        let needed = writers.iter().fold(scratch, |bytes, (_, file, id)| {
            let samples = cells.get(*id).map_or(0, |cell| cell.samples as u64);
            bytes.saturating_add(match file.spec.format {
                AudioFormat::Wav => {
                    samples
                        * match file.spec.depth {
                            BitDepth::Float32 => 4,
                            BitDepth::Pcm24 => 3,
                            BitDepth::Pcm16 => 2,
                        }
                }
                _ => 0,
            })
        });
        if needed > 0
            && let Some(free) = available_space(root)
            && free < needed
        {
            return Err(format!("insufficient disk space: need at least {needed} bytes, {free} available").into());
        }
        let mut store = Scratch::new(root, count).map_err(io_error)?;
        progress.begin(ExportStage::Rendering, last, self.rate);
        let mut buffer = [0.0; BLOCK_FRAMES * 2];
        let mut first = 0;
        while first < last {
            if progress.cancelled() {
                return Err(EXPORT_CANCELLED.into());
            }
            let frames = (last - first).min(BLOCK_FRAMES as u64);
            let block = buffer.get_mut(..frames as usize * 2).ok_or("invalid render length")?;
            renderer.process(block);
            if renderer.plugin_misses() != 0 {
                return Err("a plug-in missed an offline block".into());
            }
            for cell in &mut cells {
                cell.capture(&mut store, &renderer, block, first, channels, self.isolated.is_some())?;
            }
            first += frames;
            progress.rendered(first);
        }
        drop(renderer);
        if job.tail_mode == Tail::Wrap {
            // The folded samples may cancel the original peak.
            for cell in &mut cells {
                cell.peak = 0.0;
                for pos in (0..cell.samples).step_by(buffer.len()) {
                    if progress.cancelled() {
                        return Err(EXPORT_CANCELLED.into());
                    }
                    let n = (cell.samples - pos).min(buffer.len());
                    let block = buffer.get_mut(..n).ok_or("invalid peak block")?;
                    store.read(cell.offset + pos, block).map_err(io_error)?;
                    cell.peak = block.iter().fold(cell.peak, |m, v| m.max(v.abs()));
                }
            }
        }
        progress.begin(ExportStage::Encoding, work, self.rate);
        let encode = Encode { store: &store, channels: channels as u8, overwrite, normalize: job.normalize, progress };
        let done = AtomicU64::new(0);
        let workers = std::thread::available_parallelism().map_or(1, usize::from).min(4);
        let mut encoded = Vec::new();
        for group in writers.chunks(workers) {
            if std::fs::canonicalize(root).map_err(io_error)? != batch.destination {
                return Err("export folder changed".into());
            }
            for (_, file, _) in group {
                prepare(root, &file.path, overwrite, false)?;
            }
            if let Some((_, file, _)) = group.first() {
                progress.writing(&file.path);
            }
            std::thread::scope(|scope| -> Result<(), CommandError> {
                let mut handles = Vec::new();
                for &(index, file, id) in group {
                    let cell = cells.get(id).ok_or("missing render cell")?;
                    let (encode, done) = (&encode, &done);
                    handles.push(
                        std::thread::Builder::new()
                            .name("audio encoder".into())
                            .spawn_scoped(scope, move || encode.stage(cell, file, index, done))
                            .map_err(io_error)?,
                    );
                }
                for handle in handles {
                    encoded.push(handle.join().map_err(|_| "audio encoder failed")??);
                }
                Ok(())
            })?;
        }
        Ok(encoded)
    }
}

pub(in crate::export) fn run(
    data: &ExportData,
    root: &Path,
    matrix: &Value,
    overwrite: bool,
    progress: &ExportProgress,
) -> Result<Value, CommandError> {
    let Plan { job, files, warnings } = compile(&data.project, &data.title, root, matrix)?;
    if !data.warnings.is_empty() {
        return Err(data.warnings.join("\n").into());
    }
    crate::export_queue::media_problems(data)?;
    if !data.project.arrangement.lanes.iter().any(|lane| lane.clips.iter().any(|c| c.enabled)) {
        return Err("the arrangement is empty; add a clip before exporting".into());
    }
    let wet_buses: HashSet<_> = data
        .project
        .channels
        .iter()
        .filter(|ch| ch.role == suhina_model::ChannelRole::Effect)
        .flat_map(|ch| data.project.output_chain(ch.id))
        .collect();
    let mut passes = BTreeMap::new();
    for (index, file) in files.iter().enumerate() {
        prepare(root, &file.path, overwrite, false)?;
        let omit_return =
            file.source.tracks.iter().any(|id| {
                data.project.track(TrackId(*id)).and_then(|t| t.channel).is_some_and(|c| wet_buses.contains(&c))
            });
        let isolated = (!file.source.tracks.is_empty()
            && (omit_return || file.source.routed || job.returns || job.main_fx))
            .then(|| file.source.clone());
        let gate = if matches!(job.tail_mode, Tail::Decay | Tail::Wrap) { file.end } else { None };
        passes.entry(Pass { rate: file.spec.sample_rate, isolated, gate }).or_insert_with(Vec::new).push((index, file));
    }
    std::fs::create_dir_all(root).map_err(io_error)?;
    let dest = std::fs::canonicalize(root).map_err(io_error)?;
    if std::fs::symlink_metadata(root).map_err(io_error)?.is_symlink() {
        return Err("export folder cannot be a symbolic link".into());
    }
    for file in &files {
        prepare(root, &file.path, overwrite, true)?;
    }
    let mut staged = Vec::new();
    let mut batch =
        Batch { data, job: &job, root, overwrite, progress, destination: dest.clone(), lengths: BTreeMap::new() };
    for (pass, outputs) in &passes {
        staged.extend(pass.render(&mut batch, outputs)?);
    }
    if std::fs::canonicalize(root).map_err(io_error)? != dest {
        return Err("export folder changed".into());
    }
    for file in &files {
        prepare(root, &file.path, overwrite, false)?;
    }
    if progress.cancelled() {
        return Err(EXPORT_CANCELLED.into());
    }
    staged.sort_by_key(|x| x.index);
    let mut summaries = Vec::new();
    for item in staged {
        item.file.publish()?;
        summaries.push(item.summary);
    }
    progress.finish();
    Ok(
        json!({"path":files.first().map(|f|f.path.display().to_string()),"files":summaries,"passes":passes.len(),"warnings":warnings,"misses":0}),
    )
}
