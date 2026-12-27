// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Read-only excerpts for local analysis and explicitly requested MCP audio.
use crate::clip_audio::{MARKER_GAP_SECONDS, note_start_frames};
use crate::commands::{Args, CommandKind, CommandSpec, ParamType, PathKind, named_clip, optional, track_at};
use crate::{CommandError, ExportData, Policy, Session};
use serde_json::{Value, json};
use std::path::Path;
use suhina_dsp::measurement::{EDGES, Meter};
use suhina_engine::{RenderInputs, RenderOptions, Renderer};
use suhina_model::ArrangementLane;

pub(crate) static COMMANDS: &[CommandSpec] = &[CommandSpec {
    id: "audio.analyze",
    label: "Measure loudness, dynamics, spectrum and stereo locally for a mix, track, group, clip, sample or reference",
    params: &[
        optional("track", ParamType::Track, "track or group id or name; omit all sources for the mix"),
        optional("clip", ParamType::Clip, "isolated arrangement or launcher clip id or name"),
        optional("sample", ParamType::Path(PathKind::File), "raw audio file"),
        optional("reference", ParamType::Path(PathKind::File), "reference file, bypassing project processing"),
        optional("start", ParamType::Number, "seconds into source, default 0"),
        optional("seconds", ParamType::Number, "duration, default through the end"),
    ],
    kind: CommandKind::READ,
    policy: Policy::DEFAULT,
    run: |session: &mut Session, params| analyze(session.export_data(), params),
}];

pub const MAX_PREVIEW_SECONDS: f64 = 4.0;

pub struct Preview {
    pub rate: u32,
    pub samples: Vec<f32>,
    pub description: Value,
}

struct Selection {
    start: u64,
    end: u64,
    rate: u32,
    more: bool,
    missing: u64,
    /// The source goes on past the one-hour limit and no duration was asked for.
    capped: bool,
}

impl Selection {
    fn validate(args: Args<'_>, listen: bool) -> Result<(f64, Option<f64>), CommandError> {
        let start = args.opt_f64("start")?.unwrap_or(0.0);
        let seconds = args.opt_f64("seconds")?;
        let limit = if listen { MAX_PREVIEW_SECONDS } else { suhina_engine::MAX_RENDER_SECONDS };
        if !(0.0..suhina_engine::MAX_RENDER_SECONDS).contains(&start) || seconds.is_some_and(|s| s <= 0.0 || s > limit)
        {
            return Err(
                format!("start must be within one hour and duration positive and at most {limit} seconds").into()
            );
        }
        Ok((start, seconds.or(listen.then_some(limit))))
    }

    fn new((start, seconds): (f64, Option<f64>), rate: u32, frames: u64, listen: bool) -> Result<Self, CommandError> {
        let frames_at = |s: f64| (s * f64::from(rate)).round() as u64;
        let first = frames_at(start);
        let requested = seconds.map_or(frames, |s| frames_at(start + s));
        let limit = frames_at(suhina_engine::MAX_RENDER_SECONDS);
        let mut end = requested.min(frames);
        // With no duration asked for, a source longer than the limit is read up to it.
        let capped = seconds.is_none() && end > limit;
        if capped {
            end = limit;
        }
        if listen {
            // Keep the base64 PCM16 stereo WAV below one MiB even at high sample rates.
            end = end.min(first + 192_000);
        }
        if end <= first || end > limit {
            return Err("empty or out-of-range audio selection".into());
        }
        // A start at the limit is refused, so a selection that ends there has no next one.
        let more = end < frames && end < limit;
        Ok(Self { start: first, end, rate, more, missing: requested.saturating_sub(frames), capped })
    }

    fn describe(&self, params: &Value, mut warnings: Vec<String>) -> Value {
        let rate = f64::from(self.rate);
        if self.capped {
            warnings.push("The source is longer than one hour; the selection ends at the one-hour limit.".into());
        }
        let missing_tail = (!self.more && self.missing > 0 && Args::new(params).has("seconds")).then(|| {
            warnings.push("The source ends before the requested interval is complete.".into());
            json!({"start":self.end as f64 / rate, "seconds":self.missing as f64 / rate})
        });
        let source = ["clip", "track", "sample", "reference"]
            .into_iter()
            .find(|k| Args::new(params).has(k))
            .map_or_else(|| json!({"mix":true}), |k| json!({(k):params.get(k)}));
        json!({
            "source": source, "start": self.start as f64 / rate,
            "start_frame": self.start, "end_frame": self.end, "missing_tail": missing_tail,
            "seconds": (self.end-self.start) as f64 / rate,
            "sample_rate": self.rate, "next_start": self.more.then_some(self.end as f64 / rate),
            "warnings": warnings
        })
    }
}

enum Output {
    Listen(Vec<f32>),
    Analyze(Option<Box<Analysis>>),
}

struct Analysis {
    meter: Meter,
    rate: u32,
    buffer: Vec<f32>,
    origin: usize,
    transients: Vec<f64>,
}

impl Analysis {
    fn add(&mut self, samples: &[f32]) -> Result<(), CommandError> {
        self.meter.add(samples).map_err(|e| e.to_string())?;
        self.buffer.extend_from_slice(samples);
        if self.buffer.len() >= 4 * self.rate as usize {
            self.detect(false);
        }
        Ok(())
    }

    /// Finds the note starts of what the buffer holds: the ones `clip.transients` lists, not every
    /// jump of the level, which counts the swings of a low drum. A window at a time, so an hour of
    /// audio is never held whole: the 400 ms kept on both sides of a boundary are more than the
    /// detector looks at around a note, and a window starts on its 5 ms grid.
    fn detect(&mut self, last: bool) {
        let rate = self.rate as usize;
        let hop = ((0.005 * self.rate as f32) as usize).max(16);
        let context = (rate * 2 / 5).div_ceil(hop) * hop;
        let frames = self.buffer.len() / 2;
        let keep_from = if self.origin == 0 { 0 } else { context };
        let end = if last { frames } else { frames.saturating_sub(context) / hop * hop };
        // At a very low rate the buffer may not hold more than the context yet.
        if !last && end <= context {
            return;
        }
        for frame in note_start_frames(&self.buffer, 2, self.rate) {
            if !(keep_from..end).contains(&frame) {
                continue;
            }
            let seconds = (self.origin + frame) as f64 / f64::from(self.rate);
            if self.transients.last().is_none_or(|last| seconds - last >= MARKER_GAP_SECONDS) {
                self.transients.push(seconds);
            }
        }
        if !last {
            let advance = end - context;
            self.buffer.drain(..advance * 2);
            self.origin += advance;
        }
    }
}

impl Output {
    fn begin(&mut self, rate: u32) -> Result<(), CommandError> {
        if let Self::Analyze(meter) = self {
            *meter = Some(Box::new(Analysis {
                meter: Meter::new(rate).map_err(|e| e.to_string())?,
                rate,
                buffer: Vec::new(),
                origin: 0,
                transients: Vec::new(),
            }));
        }
        Ok(())
    }

    fn add(&mut self, block: &mut [f32]) -> Result<(), CommandError> {
        for sample in block.iter_mut() {
            if !sample.is_finite() {
                *sample = 0.0;
            }
        }
        match self {
            Self::Listen(samples) => samples.extend_from_slice(block),
            Self::Analyze(Some(analysis)) => analysis.add(block)?,
            Self::Analyze(None) => return Err("meter has no sample rate".into()),
        }
        Ok(())
    }
}

fn read(
    mut data: ExportData,
    params: &Value,
    output: &mut Output,
    allowed: impl Fn() -> bool,
) -> Result<(Selection, Vec<String>), CommandError> {
    let spec = COMMANDS.first().ok_or("audio analysis is unavailable")?;
    crate::commands::check_params(spec.id, spec.params, params)?;
    let args = Args::new(params);
    let listen = matches!(output, Output::Listen(_));
    if ["sample", "reference", "track", "clip"].iter().filter(|key| args.has(key)).count() > 1 {
        return Err("choose one audio source".into());
    }
    let check = || if allowed() { Ok(()) } else { Err("audio sharing was revoked") };
    check()?;
    // Refuse malformed ranges before opening a file or starting any plug-in.
    let times = Selection::validate(args, listen)?;
    if let Some(path) = args.raw_str("sample").or_else(|| args.raw_str("reference")) {
        let reader = suhina_media::AudioReader::open(Path::new(path))?;
        let (rate, channels) = (reader.sample_rate(), reader.channels());
        if !(8000..=384000).contains(&rate) || !(1..=2).contains(&channels) {
            return Err("choose a mono or stereo file at 8 to 384 kHz".into());
        }
        let hour = (suhina_engine::MAX_RENDER_SECONDS * f64::from(rate)).round() as u64;
        // Plan against the longest legal source, then describe the actual EOF.
        let planned = Selection::new(times, rate, hour, listen)?;
        output.begin(rate)?;
        let mut block = [0.0; 1024];
        let frames = reader.read_blocks(
            planned.start..planned.end,
            || check().map_err(String::from),
            |samples| {
                for source in samples.chunks(512 * usize::from(channels)) {
                    let stereo = &mut block[..source.len() * 2 / usize::from(channels)];
                    if channels == 1 {
                        for (pair, &sample) in stereo.as_chunks_mut::<2>().0.iter_mut().zip(source) {
                            pair.fill(sample);
                        }
                    } else {
                        stereo.copy_from_slice(source);
                    }
                    output.add(stereo)?;
                }
                Ok(())
            },
        )?;
        let range = Selection::new(times, rate, frames, listen)?;
        return Ok((range, Vec::new()));
    }
    let rate = 48000;
    let mut origin = 0;
    let mut clip_frames = None;
    let source = if let Some(named) = named_clip(&data.project, params)? {
        let mut clip = data.project.all_clips().find(|clip| clip.id == named.id).cloned().ok_or("clip is missing")?;
        origin = suhina_engine::frame_of_beat(&data.project, clip.start, rate);
        let end = suhina_engine::frame_of_beat(&data.project, clip.start + clip.length, rate);
        clip_frames = Some(end.saturating_sub(origin));
        clip.enabled = true;
        data.project.arrangement.lanes =
            vec![ArrangementLane { track: Some(named.track), clips: vec![clip], ..Default::default() }];
        data.project.launcher.columns.clear();
        data.frozen = Default::default();
        Some(named.track)
    } else if args.has("track") {
        Some(track_at(&data.project, params, "track")?)
    } else {
        None
    };
    check()?;
    // A headless project can be opened without decoding its media.
    if data.audio.files.is_empty()
        && let Some(folder) = &data.folder
    {
        let (pool, warnings) = suhina_media::decode_project_audio_trusted(&data.project, folder, &data.trusted);
        data.audio = pool;
        data.warnings.extend(warnings);
        check()?;
    }
    let (frozen, started) =
        data.frozen.start(&data.project, &data.audio, data.plugins.as_deref(), rate, data.implicit_tones);
    let mut renderer = Renderer::build(
        &data.project,
        RenderInputs::from_audio(&data.audio, crate::devices())
            .with_assets(&data.assets)
            .with_plugins(started.plugins)
            .with_frozen(frozen),
        rate,
        RenderOptions { source, ..RenderOptions::PLAYING },
    )
    .map_err(|e| e.to_string())?;
    renderer.set_offline(true);
    renderer.set_follow_loop(false);
    renderer.set_implicit_tones(data.implicit_tones);
    let range = Selection::new(times, rate, clip_frames.unwrap_or_else(|| renderer.length()), listen)?;
    output.begin(rate)?;
    let offset = origin.checked_add(u64::from(renderer.latency())).ok_or("clip starts too late")?;
    let end = offset.checked_add(range.end).ok_or("range ends too late")?;
    if end > (suhina_engine::MAX_RENDER_SECONDS * f64::from(rate)) as u64 + u64::from(renderer.latency()) {
        return Err("selection ends past the one-hour render limit".into());
    }
    let start = offset + range.start;
    let mut block = [0.0; 1024];
    let mut position = 0;
    while position < end {
        check()?;
        let count = (end - position).min(512);
        let samples = &mut block[..count as usize * 2];
        renderer.process(samples);
        if position + count > start {
            output.add(&mut samples[start.saturating_sub(position) as usize * 2..])?;
        }
        position += count;
    }
    let mut warnings = crate::export::missing_warnings(&data);
    warnings.extend(data.warnings);
    warnings.extend(started.notices);
    warnings.extend(crate::export::send_warnings(&data.project, source));
    if source.is_some() {
        warnings.push("Node output excludes downstream groups and main processing.".into());
    }
    if renderer.plugin_misses() > 0 {
        warnings.push(format!("{} missed plug-in blocks", renderer.plugin_misses()));
    }
    Ok((range, warnings))
}

pub fn listen(data: ExportData, params: &Value, allowed: impl Fn() -> bool) -> Result<Preview, CommandError> {
    let mut output = Output::Listen(Vec::new());
    let (range, warnings) = read(data, params, &mut output, allowed)?;
    let Output::Listen(samples) = output else { return Err("missing preview".into()) };
    Ok(Preview { rate: range.rate, samples, description: range.describe(params, warnings) })
}

pub fn analyze(data: ExportData, params: &Value) -> Result<Value, CommandError> {
    let mut output = Output::Analyze(None);
    let (range, warnings) = read(data, params, &mut output, || true)?;
    let Output::Analyze(Some(mut analysis)) = output else { return Err("missing meter".into()) };
    analysis.detect(true);
    let m = analysis.meter.finish().map_err(|e| e.to_string())?;
    let db = |v: f64| (v > 0.0).then(|| 20.0 * v.log10());
    let mut result = range.describe(params, warnings);
    result["channels"] = Value::Array(
        (0..2)
            .map(|i| {
                let peak = f64::from(m.peak[i]);
                json!({
                    "peak_dbfs":db(peak), "rms_dbfs":db(m.rms[i]), "clipped":peak>1.0,
                    "true_peak_dbtp":db(m.true_peak[i]), "crest_db":db(peak/m.rms[i]),
                    "max_change":m.max_change[i]
                })
            })
            .collect(),
    );
    result["loudness"] = json!({
        "momentary_lufs":m.momentary, "short_term_lufs":m.short_term,
        "integrated_lufs":m.integrated, "range_lu":m.range
    });
    result["events"] = json!({"transient_seconds":analysis.transients});
    let mut unavailable = Vec::new();
    let duration = (range.end - range.start) as f64 / f64::from(range.rate);
    if duration < 0.4 {
        unavailable.push("Momentary and integrated loudness require 400 ms.");
    }
    if duration < 3.0 {
        unavailable.push("Short-term loudness and range require 3 seconds.");
    }
    if m.peak.contains(&0.0) {
        unavailable.push("A silent channel has no dB level, crest factor or stereo correlation.");
    }
    if m.side_fraction.is_none() {
        unavailable.push("Silence has no stereo width.");
    }
    if duration >= 0.4 && m.integrated.is_none() {
        unavailable.push("No loudness blocks passed the gate.");
    }
    if duration >= 0.4 && m.momentary.is_none() {
        unavailable.push("The final 400 ms are silent.");
    }
    if duration >= 3.0 && m.short_term.is_none() {
        unavailable.push("The final 3 seconds are silent.");
    }
    result["unavailable"] = json!(unavailable);
    result["spectrum"] = json!({"edges_hz":EDGES,"energy_fraction":m.band_fraction});
    result["stereo"] = json!({"correlation":m.correlation,"side_fraction":m.side_fraction});
    Ok(result)
}

#[cfg(test)]
#[path = "excerpt_tests.rs"]
mod tests;
