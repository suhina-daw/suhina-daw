// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Suhina's sampler as Live's Simpler (`OriginalSimpler`) with one sample: the reverse of
//! `devices.rs` › `sampler` (`docs/spec/als-format.md` › Writing a Live Set › Simpler).

use suhina_model::Device;

use crate::xml::Xml;

/// The voices Live offers, by the index `Globals/NumVoices` stores (the reader's `VOICES`).
const VOICES: [f64; 14] = [1., 2., 3., 4., 5., 6., 8., 10., 12., 14., 16., 20., 24., 32.];

/// The sample file's length in frames and its sample rate, when known.
pub(crate) type SampleInfo = Option<(f64, f64)>;

/// Writes the inside of an `OriginalSimpler` for `device`. `used` is told every parameter id
/// it wrote; the caller lists the others as left out.
pub(crate) fn sampler(
    x: &mut Xml,
    device: &Device,
    info: SampleInfo,
    used: &mut dyn FnMut(&str),
    notes: &mut Vec<String>,
) {
    let get = |id: &str| device.params.iter().find(|p| p.id == id).map(|p| p.value);
    let mut take = |id: &str| {
        let value = get(id);
        if value.is_some() {
            used(id);
        }
        value
    };
    let start = take("start").unwrap_or(0.0).clamp(0.0, 1.0);
    let end = take("end").unwrap_or(1.0).clamp(start, 1.0);
    let loop_start = take("loop_start");
    take("loop_end");
    let playback = take("playback").unwrap_or(0.0).round() as i64;
    let mode = take("mode").unwrap_or(0.0).round() as i64;
    let looped = mode != 2 && playback == 2;
    let slices = device.sample_slices().unwrap_or_default();

    x.open("Player", &[]);
    x.open("MultiSampleMap", &[]);
    x.open("SampleParts", &[]);
    x.open("MultiSamplePart", &[("Id", "0")]);
    if let Some(v) = take("root") {
        x.value("RootKey", v.round());
    }
    let range = |x: &mut Xml, name: &str, low: Option<f64>, high: Option<f64>, scale: f64, top: f64| {
        x.open(name, &[]);
        x.value("Min", (low.unwrap_or(0.0) * scale).round());
        x.value("Max", (high.unwrap_or(top / scale) * scale).round());
        x.close(name);
    };
    let (key_low, key_high) = (take("key_low"), take("key_high"));
    range(x, "KeyRange", key_low, key_high, 1.0, 127.0);
    let (velocity_low, velocity_high) = (take("velocity_low"), take("velocity_high"));
    range(x, "VelocityRange", velocity_low.or(Some(1.0 / 127.0)), velocity_high, 127.0, 127.0);
    if let Some((frames, _)) = info {
        x.value("SampleStart", 0);
        x.value("SampleEnd", (frames - 1.0).max(0.0));
    }
    if mode == 2 {
        if let Some(v) = take("slice_by") {
            x.value("SlicingStyle", v.round());
        }
        if let Some(v) = take("sensitivity") {
            x.value("SlicingThreshold", v * 100.0);
        }
        if let Some(v) = take("slice_regions") {
            x.value("SlicingRegions", v.round());
        }
    }
    if !slices.is_empty() {
        match info {
            Some((frames, rate)) if rate > 0.0 => {
                x.open("ManualSlicePoints", &[]);
                for (i, slice) in slices.iter().enumerate() {
                    let seconds = (slice * frames / rate).to_string();
                    x.with_id(
                        "SlicePoint",
                        i,
                        &[("TimeInSeconds", &seconds), ("Rank", "0"), ("NormalizedEnergy", "1")],
                    );
                }
                x.close("ManualSlicePoints");
            }
            _ => notes.push("Simpler: the sample's slices are left out (its length is not known)".into()),
        }
    }
    let warp = take("warp").is_some_and(|w| w >= 0.5);
    let warp_mode = take("warp_mode");
    let source_bpm = take("source_bpm");
    if warp {
        x.open("SampleWarpProperties", &[]);
        x.value("IsWarped", true);
        if warp_mode.is_some_and(|m| m.round() != 4.0) {
            notes.push(
                "Simpler: only the Complex warp mode is written so far; the sampler's mode is Complex in Live".into(),
            );
        }
        x.value("WarpMode", 4);
        if let Some(bpm) = source_bpm.filter(|b| *b > 0.0) {
            x.open("WarpMarkers", &[]);
            x.with_id("WarpMarker", 0, &[("SecTime", "0"), ("BeatTime", "0")]);
            x.with_id("WarpMarker", 1, &[("SecTime", "1"), ("BeatTime", &(bpm / 60.0).to_string())]);
            x.close("WarpMarkers");
        }
        x.close("SampleWarpProperties");
    }
    write_sample_ref(x, device, info);
    x.close("MultiSamplePart");
    x.close("SampleParts");
    x.close("MultiSampleMap");

    x.open("LoopModulators", &[]);
    x.manual("SampleStart", start);
    x.manual("SampleLength", end - start);
    x.manual("LoopOn", looped);
    if looped {
        let length = if end > start { (end - loop_start.unwrap_or(start)) / (end - start) } else { 1.0 };
        x.manual("LoopLength", length.clamp(0.0, 1.0));
    }
    x.close("LoopModulators");
    let reverse = take("reverse").is_some_and(|r| r >= 0.5);
    x.manual("Reverse", reverse);
    x.close("Player");

    x.open("Pitch", &[]);
    if let Some(v) = take("pitch") {
        x.manual("TransposeKey", v);
    }
    if let Some(v) = take("cents") {
        x.manual("TransposeFine", v);
    }
    let pitch_env = take("pitch_env");
    let (pitch_attack, pitch_decay) = (take("pitch_attack"), take("pitch_decay"));
    if let Some(amount) = pitch_env {
        x.open("Envelope", &[]);
        x.manual("IsOn", true);
        x.open("Slot", &[]);
        x.open("Value", &[]);
        x.open("SimplerPitchEnvelope", &[]);
        x.manual("Amount", amount);
        if let Some(v) = pitch_attack {
            x.manual("AttackTime", v * 1000.0);
        }
        if let Some(v) = pitch_decay {
            x.manual("DecayTime", v * 1000.0);
        }
        x.close("SimplerPitchEnvelope");
        x.close("Value");
        x.close("Slot");
        x.close("Envelope");
    }
    x.close("Pitch");

    let filter = take("filter").unwrap_or(0.0).round() as i64;
    let cutoff = take("cutoff");
    let slope = take("filter_slope");
    let resonance = take("resonance");
    let filter_env = take("filter_env");
    let filter_times: Vec<(&str, Option<f64>, f64)> = [
        ("AttackTime", "filter_attack", 1000.0),
        ("DecayTime", "filter_decay", 1000.0),
        ("SustainLevel", "filter_sustain", 1.0),
        ("ReleaseTime", "filter_release", 1000.0),
    ]
    .into_iter()
    .map(|(theirs, ours, by)| (theirs, take(ours), by))
    .collect();
    x.open("Filter", &[]);
    x.manual("IsOn", filter > 0);
    if filter > 0 {
        x.open("Slot", &[]);
        x.open("Value", &[]);
        x.open("SimplerFilter", &[]);
        x.manual_step("Type", (filter - 1).clamp(0, 3) as f64);
        x.manual("Freq", cutoff.unwrap_or(20000.0));
        x.manual("Slope", slope.is_some_and(|s| s >= 0.5));
        if let Some(q) = resonance {
            // The reader's Q = 0.707 × 14.14^Res, turned round.
            x.manual("Res", ((q.max(0.1) / 0.707).ln() / 14.14f64.ln()).clamp(0.0, 1.25));
        }
        if let Some(amount) = filter_env {
            x.open("Envelope", &[]);
            x.manual("IsOn", true);
            x.manual("Amount", amount * 12.0);
            for (theirs, value, by) in &filter_times {
                if let Some(v) = value {
                    x.manual(theirs, v * by);
                }
            }
            x.close("Envelope");
        }
        x.close("SimplerFilter");
        x.close("Value");
        x.close("Slot");
    }
    x.close("Filter");

    x.open("VolumeAndPan", &[]);
    if let Some(v) = take("gain") {
        x.manual("Volume", v);
    }
    if let Some(v) = take("pan") {
        x.manual("Panorama", v);
    }
    if let Some(v) = take("velocity") {
        x.manual("VolumeVelScale", v);
    }
    x.open("Envelope", &[]);
    for (theirs, ours, by) in [
        ("AttackTime", "attack", 1000.0),
        ("DecayTime", "decay", 1000.0),
        ("SustainLevel", "sustain", 1.0),
        ("ReleaseTime", "release", 1000.0),
    ] {
        if let Some(v) = take(ours) {
            x.manual(theirs, v * by);
        }
    }
    x.close("Envelope");
    let release = take("slice_release");
    let (fade_in, fade_out) = (take("fade_in"), take("fade_out"));
    x.open("OneShotEnvelope", &[]);
    if let Some(v) = fade_in {
        x.manual("FadeInTime", v);
    }
    if let Some(v) = fade_out {
        x.manual("FadeOutTime", v);
    }
    let gate = if mode == 2 { release.is_some_and(|r| r >= 0.5) } else { false };
    x.manual_step("SustainMode", if gate { 1.0 } else { 0.0 });
    x.close("OneShotEnvelope");
    x.close("VolumeAndPan");

    x.open("Globals", &[]);
    let live_mode = match (mode, playback) {
        (2, _) => 2,
        (_, 1) => 1,
        _ => 0,
    };
    x.value("PlaybackMode", live_mode);
    if let Some(voices) = take("poly") {
        let index = VOICES
            .iter()
            .position(|v| (*v - voices).abs() < 0.5)
            .unwrap_or_else(|| VOICES.iter().position(|v| *v >= voices).unwrap_or(VOICES.len() - 1));
        x.value("NumVoices", index);
    }
    take("voice_mode");
    if let Some(v) = take("retrigger") {
        x.value("RetriggerMode", v >= 0.5);
    }
    if let Some(glide) = take("glide").filter(|g| *g > 0.0) {
        x.manual_step("PortamentoMode", 1.0);
        x.manual("PortamentoTime", glide * 1000.0);
    }
    x.close("Globals");
    if mode == 2
        && let Some(v) = take("slice_overlap")
    {
        x.open("SimplerSlicing", &[]);
        x.value("PlaybackMode", v.round());
        x.close("SimplerSlicing");
    }
}

/// The sampler's file as a `SampleRef`, like an audio clip's.
fn write_sample_ref(x: &mut Xml, device: &Device, info: SampleInfo) {
    let Some(file) = device.sample_file() else { return };
    let absolute = device.sample_absolute_file().filter(|a| *a != file || std::path::Path::new(file).is_absolute());
    x.open("SampleRef", &[]);
    x.open("FileRef", &[]);
    let relative = !std::path::Path::new(file).is_absolute();
    x.value("RelativePath", if relative { file } else { "" });
    x.value("Path", absolute.unwrap_or(if relative { "" } else { file }));
    x.close("FileRef");
    if let Some((frames, rate)) = info {
        x.value("DefaultDuration", frames.round());
        x.value("DefaultSampleRate", rate.round());
    }
    x.close("SampleRef");
}
