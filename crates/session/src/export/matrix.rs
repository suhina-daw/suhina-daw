// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Compile the UI and command matrix to the same finite list of files before touching disk.
use super::*;
use serde::Deserialize;
use std::collections::HashSet;
mod render;
pub(super) use render::run;

const MAX_FILES: usize = 4096;

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Matrix {
    ranges: Vec<Range>,
    formats: Vec<Value>,
    #[serde(default = "pattern")]
    pattern: String,
    #[serde(default)]
    prefix: String,
    #[serde(default)]
    suffix: String,
    #[serde(default)]
    mono: bool,
    #[serde(default)]
    normalize: bool,
    #[serde(default)]
    returns: bool,
    #[serde(default)]
    main_fx: bool,
    #[serde(default)]
    tail_mode: Tail,
    #[serde(default)]
    tail: f64,
    date: Option<String>,
    project: Option<String>,
}
fn pattern() -> String {
    "{range} - {source}".into()
}

#[derive(Deserialize, Clone, Copy, PartialEq, Default)]
#[serde(rename_all = "lowercase")]
enum Tail {
    #[default]
    Cut,
    Extra,
    Decay,
    Wrap,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Range {
    name: String,
    sources: Vec<Value>,
    start: Option<f64>,
    end: Option<f64>,
    frame_rate: Option<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Mix {
    name: String,
    tracks: Vec<u32>,
    #[serde(default)]
    routed: bool,
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Source {
    tracks: Vec<u32>,
    routed: bool,
}
impl Source {
    fn parse(project: &Project, v: &Value) -> Result<(Self, String, usize), CommandError> {
        if v.as_str() == Some("main") {
            return Ok((Self { tracks: vec![], routed: false }, "Main".into(), 0));
        }
        if v.is_object() {
            let mix: Mix = serde_json::from_value(v.clone()).map_err(|e| format!("mix: {e}"))?;
            if mix.tracks.is_empty() || mix.tracks.len() > project.tracks.len() || mix.name.trim().is_empty() {
                return Err("a mix needs a name and at least one source".into());
            }
            let mut ids = HashSet::new();
            for id in &mix.tracks {
                let track = project.track(TrackId(*id)).ok_or("unknown mix track")?;
                if !ids.insert(track.channel.ok_or("a folder has no audio output")?) {
                    return Err("a track is repeated in a mix".into());
                }
            }
            for channel in &ids {
                if project.output_chain(*channel).any(|out| ids.contains(&out)) {
                    return Err(format!("{} includes a track and its output bus. Remove one of them.", mix.name).into());
                }
            }
            let tracks = project
                .tracks
                .iter()
                .filter(|t| t.channel.is_some_and(|id| ids.contains(&id)))
                .map(|t| t.id.0)
                .collect();
            return Ok((Self { tracks, routed: mix.routed }, mix.name, 0));
        }
        let id = track_at(project, &json!({"source":v}), "source")?;
        let (i, t) = project.tracks.iter().enumerate().find(|(_, t)| t.id == id).ok_or("unknown track")?;
        if t.channel.is_none() {
            return Err("a folder has no audio output".into());
        }
        Ok((Self { tracks: vec![id.0], routed: false }, t.name.clone(), i + 1))
    }
}

struct Output {
    path: PathBuf,
    spec: AudioFileSpec,
    source: Source,
    start: u64,
    end: Option<u64>,
    extra: u64,
}
struct Plan {
    files: Vec<Output>,
    job: Matrix,
    warnings: Vec<String>,
}

fn safe_text(s: &str) -> String {
    s.chars().map(|c| if c.is_control() || "<>:/\\|?*\"".contains(c) { '_' } else { c }).collect()
}

/// Only literal separators in the user's pattern can create subfolders. Substitution
/// is single pass so braces in a track name never expand as tokens.
fn expand(pattern: &str, fields: &[(&str, &str)]) -> Result<String, CommandError> {
    if pattern.len() > 1024 {
        return Err("file pattern is too long".into());
    }
    let mut name = String::new();
    let mut rest = pattern;
    while let Some((before, after)) = rest.split_once('{') {
        name.push_str(before);
        let (token, suffix) = after.split_once('}').ok_or("unclosed file name field")?;
        let value = fields.iter().find(|(k, _)| *k == token).ok_or_else(|| format!("unknown file field {token}"))?.1;
        if value.len() > 255 {
            return Err("file name field is too long".into());
        }
        name.push_str(&safe_text(value));
        rest = suffix;
    }
    name.push_str(rest);
    if name.len() > 2048 || name.split('/').count() > 64 {
        return Err("output path is too long".into());
    }
    for part in name.split('/') {
        let device = part.split('.').next().unwrap_or_default().trim().to_ascii_uppercase();
        let reserved = matches!(device.as_str(), "CON" | "PRN" | "AUX" | "NUL")
            || (device.len() == 4
                && (device.starts_with("COM") || device.starts_with("LPT"))
                && device.ends_with(|c: char| c.is_ascii_digit()));
        if part.trim().is_empty()
            || part.ends_with(['.', ' '])
            || part.len() > 204
            || safe_text(part) != part
            || reserved
        {
            return Err(format!("{part} is not a valid file name").into());
        }
    }
    Ok(name)
}

fn bounds(p: &Project, r: &Range, rate: u32, m: &Matrix) -> Result<(u64, Option<u64>, u64), CommandError> {
    let (a, b) = match (r.start, r.end) {
        (None, None) if r.frame_rate.is_none() => {
            if m.tail_mode == Tail::Cut {
                return Ok((0, None, 0));
            }
            (
                0.0,
                p.arrangement
                    .lanes
                    .iter()
                    .flat_map(|lane| &lane.clips)
                    .filter(|clip| clip.enabled)
                    .map(|clip| clip.start + clip.length)
                    .fold(0.0_f64, f64::max),
            )
        }
        (Some(a), Some(b)) if a.is_finite() && b.is_finite() && a >= 0.0 && b > a => (a, b),
        _ => return Err("set a nonnegative start and a later end".into()),
    };
    let map = p.transport.tempo_map(f64::from(rate));
    let (start, end, end_beat) = if let Some(hz) = r.frame_rate {
        if !(8000..=384000).contains(&hz) || a.fract() != 0.0 || b.fract() != 0.0 {
            return Err("invalid sample frame bounds".into());
        }
        let scale = f64::from(rate) / f64::from(hz);
        ((a * scale).round() as u64, (b * scale).round() as u64, map.beat_at(b * scale))
    } else {
        (map.time_at(a).round() as u64, map.time_at(b).round() as u64, b)
    };
    if end <= start || end_beat + m.tail > suhina_engine::MAX_START_BEAT {
        return Err("range must cover at least one frame within the timeline".into());
    }
    let extra =
        if m.tail_mode == Tail::Cut { 0 } else { (map.time_at(end_beat + m.tail).round() as u64).saturating_sub(end) };
    if end.saturating_add(extra) > (MAX_RANGE_SECONDS * f64::from(rate)) as u64 {
        return Err("a range may contain at most one hour of audio".into());
    }
    Ok((start, Some(end), extra))
}

fn compile(project: &Project, title: &str, root: &Path, v: &Value) -> Result<Plan, CommandError> {
    let job: Matrix = serde_json::from_value(v.clone()).map_err(|e| format!("matrix: {e}"))?;
    if job.ranges.len() > 1024
        || job.formats.is_empty()
        || job.formats.len() > 4
        || job.tail < 0.0
        || job.tail > suhina_engine::MAX_START_BEAT
    {
        return Err("select 1 to 4 formats, up to 1024 ranges and a valid tail".into());
    }
    // Only the pattern may create subfolders. Affixes always belong to
    // the file itself, next to its stem and before the encoder extension.
    if [&job.prefix, &job.suffix].iter().any(|a| a.contains(['/', '\\'])) {
        return Err("a file prefix or suffix cannot contain a path separator".into());
    }
    let at = job.pattern.rfind('/').map_or(0, |i| i + 1);
    let (folder, leaf) = job.pattern.split_at(at);
    if leaf.trim().is_empty() || matches!(leaf, "." | "..") {
        return Err("enter a file name after the last folder".into());
    }
    let pattern = format!("{folder}{}{leaf}{}", job.prefix, job.suffix);
    let mut files = Vec::new();
    let mut warnings = Vec::new();
    let mut names = HashSet::new();
    let mut formats = Vec::new();
    let date = job.date.clone().unwrap_or_else(|| crate::backup::file_stamp_now().chars().take(10).collect());
    let title = job.project.as_deref().unwrap_or(if title.is_empty() { "Untitled" } else { title });
    if title.len() > 1024 || root.as_os_str().len() > 4096 {
        return Err("export title or folder is too long".into());
    }
    for settings in &job.formats {
        if let Some(obj) = settings.as_object() {
            for field in obj.keys() {
                if !matches!(field.as_str(), "format" | "sampleRate" | "bitDepth" | "mp3Rate" | "dither" | "seed") {
                    return Err(format!("unknown format field {field}").into());
                }
            }
        }
        let format = settings
            .get("format")
            .and_then(Value::as_str)
            .and_then(AudioFormat::from_extension)
            .ok_or("choose wav, flac, ogg or mp3")?;
        for field in ["bitDepth", "mp3Rate"] {
            if settings.get(field).is_some_and(|v| !v.is_string() && !v.is_null()) {
                return Err(format!("{field} must be text").into());
            }
        }
        if settings.get("seed").is_some_and(|v| v.as_u64().is_none()) {
            return Err("seed must be an unsigned integer".into());
        }
        let spec = encoder(settings, format, title)?;
        if format == AudioFormat::Mp3
            && !matches!(spec.sample_rate, 8000 | 11025 | 12000 | 16000 | 22050 | 24000 | 32000 | 44100 | 48000)
        {
            return Err("unsupported MP3 sample rate".into());
        }
        formats.push(spec);
    }
    for r in &job.ranges {
        if r.name.trim().is_empty() {
            return Err("name every range".into());
        }
        for source in &r.sources {
            let (src, name, number) = Source::parse(project, source)?;
            if files.len().saturating_add(formats.len()) > MAX_FILES {
                return Err("an export is limited to 4096 files".into());
            }
            for (spec, settings) in formats.iter().zip(&job.formats) {
                let (start, end, extra) = bounds(project, r, spec.sample_rate, &job)?;
                let stem = expand(
                    &pattern,
                    &[
                        ("source", &name),
                        ("tracknumber", &format!("{number:02}")),
                        ("range", &r.name),
                        ("counter", &format!("{:02}", files.len() + 1)),
                        ("date", &date),
                        ("format", spec.format.name()),
                        ("project", title),
                        ("samplerate", &spec.sample_rate.to_string()),
                    ],
                )?;
                let output = format!("{stem}.{}", spec.format.name());
                if !names.insert(output.to_lowercase()) {
                    return Err(format!("two files are named {output}. Add a counter or rename a range.").into());
                }
                let mut spec = spec.clone();
                // Unrelated stems should not share correlated quantization noise. Changing
                // a folder, the matrix order or the file pattern must not change the bytes.
                if settings.get("seed").is_none() {
                    spec.seed = export_seed(
                        &json!({"format":settings,"tracks":src.tracks,"routed":src.routed,"start":start,"end":end}),
                    );
                }
                files.push(Output { path: root.join(output), spec, source: src.clone(), start, end, extra });
            }
        }
    }
    for file in &files {
        if file.path.strip_prefix(root).ok().is_some_and(|rel| {
            rel.ancestors().skip(1).any(|dir| names.contains(&dir.to_string_lossy().replace('\\', "/").to_lowercase()))
        }) {
            return Err("a file name is also used as an output folder".into());
        }
    }
    if files.is_empty() {
        return Err("select at least one source and range".into());
    }
    if (job.main_fx || job.normalize) && files.iter().any(|f| !f.source.tracks.is_empty()) {
        warnings.push("Processing stems separately may change their combined level.".to_string());
    }
    Ok(Plan { files, job, warnings })
}

/// Expand the final names without opening files or building a renderer.
pub fn export_preview(
    project: &Project,
    title: &str,
    root: &Path,
    matrix: &Value,
) -> Result<Vec<PathBuf>, CommandError> {
    Ok(compile(project, title, root, matrix)?.files.into_iter().map(|f| f.path).collect())
}

/// Check every directory in the relative part, including existing links. Check again
/// before publishing: another process may have created a file while we were rendering.
fn prepare(root: &Path, target: &Path, overwrite: bool, create: bool) -> Result<(), CommandError> {
    let mut current = root.to_path_buf();
    let folder =
        target.parent().ok_or("no output directory")?.strip_prefix(root).map_err(|_| "invalid output folder")?;
    for part in folder.components() {
        if !matches!(part, std::path::Component::Normal(_)) {
            return Err("invalid subfolder".into());
        }
        current.push(part);
        match std::fs::symlink_metadata(&current) {
            Ok(m) if m.is_symlink() || !m.is_dir() => {
                return Err(format!("{} is not a plain folder", current.display()).into());
            }
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                if create {
                    std::fs::create_dir(&current).map_err(|e| format!("{}: {e}", current.display()))?
                }
            }
            Err(e) => return Err(e.to_string().into()),
        }
    }
    if let Some(e) = blocked_target(target, overwrite) {
        return Err(e);
    }
    Ok(())
}
