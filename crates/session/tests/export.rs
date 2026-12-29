// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! `project.export`'s tests: the export is the float render round-tripped through the file,
//! the range and tail bound it, the refusals say the spec's texts.

#![allow(clippy::unwrap_used, clippy::panic)] // test helpers outside #[test] functions

use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use suhina_engine::model::*;
use suhina_session::Session;

const SR: u32 = 48_000;

fn run(session: &mut Session, params: Value) -> Result<Value, String> {
    session.execute("project.export", &params).map_err(String::from)
}

/// A file to export to, in a folder of its own that goes when the file does.
struct TempFile {
    path: PathBuf,
    _dir: crate::temp_dir::TempDir,
}

impl std::ops::Deref for TempFile {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.path
    }
}

impl AsRef<Path> for TempFile {
    fn as_ref(&self) -> &Path {
        &self.path
    }
}

fn temp_file(name: &str, extension: &str) -> TempFile {
    let dir = crate::temp_dir::TempDir::new(&format!("export-{name}"));
    TempFile { path: dir.join(format!("{name}.{extension}")), _dir: dir }
}

fn samples_of(path: &Path) -> Vec<f32> {
    hound::WavReader::open(path).unwrap().samples::<f32>().map(Result::unwrap).collect()
}

/// A project with one track ("Bass", one note on one beat) and its channel, ids assigned.
fn one_track() -> Project {
    let mut project = Project {
        tracks: vec![Track {
            content: ContentKinds { notes: true, audio: false },
            channel: Some(ChannelId(1)),
            ..Track::new(TrackId(1), "Bass")
        }],
        channels: vec![Channel::new(ChannelId(1), "Bass")],
        contents: vec![ClipContent {
            linked: false,
            id: ContentId(1),
            name: "Riff".into(),
            length: 1.0,
            lanes: vec![ContentLane { target: None, data: LaneData::Notes(vec![Note::new(0.0, 1.0, 69, 0.8)].into()) }]
                .into(),
            extensions: Extensions::default(),
            scale: None,
        }],
        arrangement: Arrangement {
            lanes: vec![ArrangementLane {
                id: Default::default(),
                name: "Bass".into(),
                track: Some(TrackId(1)),
                clips: vec![Clip::new(ContentId(1), 0.0, 1.0)],
            }],
            markers: Default::default(),
            takes: Vec::new(),
        },
        ..Project::default()
    };
    assert_eq!(project.assign_ids(), Ok(()));
    project
}

#[test]
fn the_whole_arrangement_export_round_trips_the_float_render() {
    let project = one_track();
    let mut session = crate::support::toned(project.clone());
    let path = temp_file("whole", "wav");
    let result = run(&mut session, json!({ "path": path.display().to_string() })).unwrap();
    assert_eq!(result["format"], "wav");
    assert_eq!(result["bit_depth"], "32f");
    let written = samples_of(&path);
    let rendered = suhina_engine::render_offline(&project, SR, 512, suhina_session::devices()).unwrap();
    assert_eq!(written, rendered);
}

#[test]
fn an_empty_arrangement_refuses_to_export() {
    let mut project = suhina_session::blank_project();
    assert_eq!(project.assign_ids(), Ok(()));
    let mut session = crate::support::toned(project);
    let path = temp_file("empty", "wav");
    let error = run(&mut session, json!({ "path": path.display().to_string() })).unwrap_err();
    assert_eq!(error, "the arrangement is empty; add a clip before exporting");
}

#[test]
fn preparation_warnings_reach_the_finished_export() {
    let mut session = crate::support::toned(one_track());
    let mut data = session.export_data();
    data.warnings.push("Test instrument: reading its settings failed; using its last settings".into());
    let path = temp_file("state-warning", "wav");
    let result = suhina_session::export_from(&data, &json!({"path": path.display().to_string()})).unwrap();
    assert_eq!(result["warnings"], json!(data.warnings));
    assert!(samples_of(&path).iter().any(|sample| sample.abs() > 0.01));
}

#[test]
fn a_worker_export_keeps_the_commands_parameter_validation() {
    let mut session = crate::support::toned(one_track());
    let data = session.export_data();
    let path = temp_file("unknown-parameter", "wav");
    let params = json!({"path": path.display().to_string(), "bogus": true});
    let direct = session.execute("project.export", &params).unwrap_err();
    let worker = suhina_session::export_from(&data, &params).unwrap_err();
    assert_eq!(worker.message(), direct.message());
    assert!(worker.message().contains("unknown parameter"));
    assert!(!path.exists());
}

#[test]
fn an_existing_file_is_never_replaced_without_overwrite() {
    let mut session = crate::support::toned(one_track());
    let path = temp_file("again", "wav");
    run(&mut session, json!({ "path": path.display().to_string() })).unwrap();
    let error = run(&mut session, json!({ "path": path.display().to_string() })).unwrap_err();
    assert_eq!(error, format!("{} already exists; pass overwrite: true to replace it", path.display()));
    run(&mut session, json!({ "path": path.display().to_string(), "overwrite": true })).unwrap();
}

#[test]
fn a_flac_export_decodes_to_the_source() {
    let project = one_track();
    let mut session = crate::support::toned(project.clone());
    let source = suhina_engine::render_offline(&project, SR, 512, suhina_session::devices()).unwrap();
    for depth in ["24", "16"] {
        let path = temp_file("flac", "flac");
        let result = run(&mut session, json!({ "path": path.display().to_string(), "bitDepth": depth })).unwrap();
        assert_eq!(result["format"], "flac");
        assert_eq!(result["bit_depth"], depth);
        let decoded = suhina_media::decode_file(&path).unwrap();
        assert_eq!(decoded.sample_rate, SR);
        assert_eq!(decoded.channels, 2);
        assert_eq!(decoded.samples.len(), source.len(), "the float render's length");
        // Within two least-significant bits of the dither's span.
        let lsb = if depth == "24" { 1.0 / 8_388_608.0 } else { 1.0 / 32_768.0 };
        let worst = source.iter().zip(&decoded.samples).fold(0.0f32, |m, (a, b)| m.max((a - b).abs()));
        assert!(worst <= 2.01 * lsb, "{depth}: worst {worst} against {lsb}");
    }
    // The float depth is refused, with the text the dialog's note shows before the click.
    let refused = temp_file("flac", "flac");
    let error = run(&mut session, json!({ "path": refused.display().to_string(), "bitDepth": "32f" })).unwrap_err();
    assert_eq!(error, "flac is written at 24 or 16 bits, not 32f");
}

/// Every format exports to a decodable file and finishes its progress at 100%; the formats'
/// tests above check the sound, this one the shared export path and its progress report.
#[test]
fn every_format_exports_and_finishes_its_progress() {
    let mut session = crate::support::toned(one_track());
    let data = session.export_data();
    for extension in ["wav", "flac", "ogg", "mp3"] {
        let path = temp_file(&format!("all-formats-{extension}"), extension);
        let progress = suhina_session::ExportProgress::default();
        let result =
            suhina_session::export_from_with_progress(&data, &json!({ "path": path.display().to_string() }), &progress)
                .unwrap();
        assert_eq!(result["format"], extension, "{extension} reported its own format");
        let snapshot = progress.snapshot();
        assert_eq!(snapshot.stage, suhina_session::ExportStage::Finished, "{extension} finished");
        assert!(snapshot.total > 0, "{extension} knew its frame count");
        assert_eq!(snapshot.done, snapshot.total, "{extension} reached the end of its total");
        assert_eq!(snapshot.percent(), 100, "{extension} says 100%");
        let decoded = suhina_media::decode_file(&path).unwrap();
        assert_eq!(decoded.sample_rate, SR, "{extension} keeps the sample rate");
        assert_eq!(decoded.channels, 2, "{extension} keeps stereo");
        assert!(!decoded.samples.is_empty(), "{extension} decoded no audio");
    }
}

/// A cancelled export writes nothing and leaves no part file behind.
#[test]
fn a_cancelled_export_writes_nothing() {
    let mut session = crate::support::toned(one_track());
    let data = session.export_data();
    let path = temp_file("cancelled", "wav");
    let progress = suhina_session::ExportProgress::default();
    progress.cancel();
    let error = suhina_session::export_from_with_progress(
        &data,
        &json!({ "path": path.display().to_string(), "overwrite": true }),
        &progress,
    )
    .unwrap_err();
    assert_eq!(error.message(), suhina_session::EXPORT_CANCELLED);
    assert!(!path.exists(), "a cancelled export wrote its destination");
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let staged_prefix = format!(".{name}.suhina-part-");
    let leftovers = std::fs::read_dir(path.parent().unwrap_or(Path::new(".")))
        .unwrap()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().starts_with(&staged_prefix))
        .count();
    assert_eq!(leftovers, 0, "a cancelled export left a staged file");
}

#[test]
fn tail_goes_with_a_range() {
    let mut session = crate::support::toned(one_track());
    let path = temp_file("tail", "wav");
    // A tail without a range says so, rather than being ignored.
    let error = run(&mut session, json!({ "path": path.display().to_string(), "tail": 2.0 })).unwrap_err();
    assert_eq!(error, "tail goes with range");
    // A negative one is refused on the path that reads it.
    let error = run(
        &mut session,
        json!({ "path": path.display().to_string(), "range": { "start": 0.0, "end": 1.0 }, "tail": -1.0 }),
    )
    .unwrap_err();
    assert_eq!(error, "tail must be at least 0 beats");
}

#[test]
fn a_range_over_the_sample_budget_is_refused_by_bytes() {
    let mut session = crate::support::toned(one_track());
    let path = temp_file("budget", "wav");
    // 1 500 beats at the default tempo is 750 s; at 384 000 Hz that is 2.1 GiB of f32
    // samples, past the 2 GiB cap — refused before a byte is rendered.
    let error = run(
        &mut session,
        json!({ "path": path.display().to_string(), "sampleRate": 384_000, "range": { "start": 0.0, "end": 1500.0 } }),
    )
    .unwrap_err();
    assert!(error.starts_with("the export would be 2.1 GiB of samples"), "{error}");
    // The same range at 48 000 Hz is 0.3 GiB, under the cap and under the seconds cap too.
    let ok = run(&mut session, json!({ "path": path.display().to_string(), "range": { "start": 0.0, "end": 1500.0 } }))
        .unwrap();
    assert_eq!(ok["seconds"], 750.0);
}

#[test]
fn a_node_render_names_the_returns_its_sends_go_to() {
    // Bass sends to the return Echo; a node render of Bass leaves the return out and says so.
    let mut project = one_track();
    project.tracks.push(Track { channel: Some(ChannelId(7)), ..Track::new(TrackId(7), "Echo") });
    project.channels.push(Channel { role: ChannelRole::Effect, ..Channel::new(ChannelId(7), "Echo") });
    project.channels[0].sends = vec![Send { target: ChannelId(7), level: 1.0, pre_fader: false }];
    assert_eq!(project.assign_ids(), Ok(()));
    let mut session = crate::support::toned(project.clone());
    let path = temp_file("send", "wav");
    let result = run(&mut session, json!({ "path": path.display().to_string(), "source": "Bass" })).unwrap();
    let warnings: Vec<String> = serde_json::from_value(result["warnings"].clone()).unwrap();
    assert_eq!(warnings, vec!["sends to Echo are not in this render".to_string()], "{warnings:?}");
    // The whole mix renders its sends, so it says nothing.
    let whole = run(&mut session, json!({ "path": path.display().to_string(), "overwrite": true })).unwrap();
    let warnings: Vec<String> = serde_json::from_value(whole["warnings"].clone()).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
}

#[test]
fn an_mp3_export_decodes_to_the_signal_and_is_deterministic() {
    let project = one_track();
    let mut session = crate::support::toned(project.clone());
    let source = suhina_engine::render_offline(&project, SR, 512, suhina_session::devices()).unwrap();
    let path = temp_file("mp3", "mp3");
    let result = run(&mut session, json!({ "path": path.display().to_string(), "mp3Rate": "320" })).unwrap();
    assert_eq!(result["format"], "mp3");
    // An mp3 has no bit depth, so the result names none.
    assert!(result["bit_depth"].is_null(), "{}", result["bit_depth"]);
    let decoded = suhina_media::decode_file(&path).unwrap();
    assert_eq!(decoded.sample_rate, SR);
    assert_eq!(decoded.channels, 2);
    // The encoder's delay and padding ride along; the length is within a few frames.
    assert!(
        ((decoded.samples.len() as i64) - source.len() as i64).abs() < 10_000,
        "decoded {} samples for {}",
        decoded.samples.len(),
        source.len()
    );
    let rms = |values: &[f32]| {
        let sum: f64 = values.iter().map(|s| f64::from(*s) * f64::from(*s)).sum();
        (sum / values.len().max(1) as f64).sqrt()
    };
    let source_rms = rms(&source);
    let decoded_rms = rms(&decoded.samples);
    let db = 20.0 * (decoded_rms / source_rms).log10();
    assert!(db.abs() < 1.5, "the mp3 decodes at {db:.2} dB of the source's level");
    // The same export writes the same bytes, header and LAME tag included.
    let second = temp_file("mp3-second", "mp3");
    run(&mut session, json!({ "path": second.display().to_string(), "mp3Rate": "320" })).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), std::fs::read(&second).unwrap());
}

#[test]
fn an_mp3_export_refuses_what_does_not_apply() {
    let mut session = crate::support::toned(one_track());
    let path = temp_file("mp3-no", "mp3");
    // A rate the encoder does not write.
    let error = run(&mut session, json!({ "path": path.display().to_string(), "sampleRate": 96_000 })).unwrap_err();
    assert!(error.contains("96000 is not one the encoder writes"), "{error}");
    // A depth mp3 does not take.
    let error = run(&mut session, json!({ "path": path.display().to_string(), "bitDepth": "16" })).unwrap_err();
    assert_eq!(error, "bitDepth does not apply to mp3");
    // The mp3 rate goes with mp3 only.
    let wav = temp_file("mp3-no", "wav");
    let error = run(&mut session, json!({ "path": wav.display().to_string(), "mp3Rate": "320" })).unwrap_err();
    assert_eq!(error, "mp3Rate goes with mp3");
    // An unknown rate name.
    let error = run(&mut session, json!({ "path": path.display().to_string(), "mp3Rate": "v9" })).unwrap_err();
    assert_eq!(error, "v9 is not an mp3 rate; 128, 192, 256, 320, v0 or v2");
    // A format the command does not know is refused, not passed over for the extension; its
    // case does not matter.
    let error = run(&mut session, json!({ "path": wav.display().to_string(), "format": "aiff" })).unwrap_err();
    assert_eq!(error, "aiff is not a format; wav, flac, ogg or mp3");
    let error = run(&mut session, json!({ "path": wav.display().to_string(), "format": "MP3" })).unwrap_err();
    assert_eq!(error, "the file name says .wav, and the format says mp3");
    assert!(!wav.exists(), "a refused export wrote the file");
}

/// A track with no instrument is silent in an export by default (#1384), and plays its notes as
/// sine tones only with the setting on.
#[test]
fn a_track_with_no_instrument_exports_silence_unless_the_tones_are_on() {
    let export = |on: bool, name: &str| {
        let mut session = suhina_session::Session::new(one_track());
        assert!(!session.implicit_tones(), "off by default");
        session.set_implicit_tones(on);
        let path = temp_file(name, "wav");
        run(&mut session, json!({ "path": path.display().to_string() })).unwrap();
        samples_of(&path).iter().fold(0.0f32, |m, s| m.max(s.abs()))
    };
    assert_eq!(export(false, "tones-off"), 0.0);
    assert!(export(true, "tones-on") > 0.01);
}

/// A device with latency delays the whole mix by as much; the export takes it out, so the file
/// starts where the project does (an imported song's plug-in latency was silence at the start
/// and missing at the end).
#[test]
fn an_export_takes_out_the_devices_latency() {
    let plain = one_track();
    let mut limited = plain.clone();
    limited.channels[0].devices.push(Device::new("Limiter", DeviceKind::Builtin("limiter".into())));
    assert_eq!(limited.assign_ids(), Ok(()));
    let renderer = suhina_engine::Renderer::build(
        &limited,
        suhina_engine::RenderInputs::from_audio(&suhina_engine::AudioPool::new(), suhina_session::devices()),
        SR,
        suhina_engine::RenderOptions::PLAYING,
    )
    .unwrap();
    assert!(renderer.latency() > 0, "the limiter looks ahead");
    let export = |project: Project, name: &str| {
        let mut session = crate::support::toned(project);
        let path = temp_file(name, "wav");
        run(&mut session, json!({ "path": path.display().to_string() })).unwrap();
        samples_of(&path)
    };
    let (plain, limited) = (export(plain, "plain"), export(limited, "limited"));
    let first = |s: &[f32]| s.iter().position(|v| v.abs() > 1e-4).unwrap();
    assert_eq!(first(&limited), first(&plain), "it starts where the project does");
}

/// The main channel's devices delay the mix after every track was lined up; an export takes that
/// out too, so the file starts where the project does and keeps its end (#1780).
#[test]
fn an_export_takes_out_the_main_channels_latency() {
    let export = |main: bool, track: bool| {
        let mut project = one_track();
        let limiter = || Device::new("Limiter", DeviceKind::Builtin("limiter".into()));
        let mut channel = Channel { role: ChannelRole::Master, ..Channel::new(ChannelId(100), "Main") };
        if main {
            channel.devices.push(limiter());
        }
        if track {
            project.channels[0].devices.push(limiter());
        }
        project.channels.push(channel);
        assert_eq!(project.assign_ids(), Ok(()));
        let mut session = crate::support::toned(project);
        let path = temp_file("main-latency", "wav");
        run(&mut session, json!({ "path": path.display().to_string() })).unwrap();
        samples_of(&path)
    };
    let plain = export(false, false);
    let first = |s: &[f32]| s.iter().position(|v| v.abs() > 1e-4).unwrap();
    let last = |s: &[f32]| s.iter().rposition(|v| v.abs() > 1e-4).unwrap();
    for track in [false, true] {
        let limited = export(true, track);
        assert_eq!(first(&limited), first(&plain), "it starts where the project does (track too: {track})");
        assert_eq!(last(&limited), last(&plain), "it keeps its end (track too: {track})");
    }
}

#[test]
fn six_cells_share_one_pass_and_match_independent_exports_without_saving() {
    let dir = crate::temp_dir::TempDir::new("matrix-six");
    let mut project = one_track();
    project.transport.tempo_changes = vec![TempoPoint { beat: 0.75, bpm: 95.0, ramp: true }].into();
    project.transport.time_signature_changes =
        vec![TimeSignatureChange { bar: 1, time_signature: TimeSignature { numerator: 3, denominator: 4 } }];
    let mut session = crate::support::toned(project);
    let sources = json!(["main",1,{"name":"Backing","tracks":[1]}]);
    let matrix = json!({"pattern":"{range}/{source}","formats":[{"format":"wav"},{"format":"mp3","mp3Rate":"192"}],
        "ranges":[{"name":"A","start":0,"end":0.55,"sources":sources},{"name":"B","start":0.25,"end":1.0,"sources":sources}]});
    let preview = suhina_session::export_preview(session.project(), "", &dir, &matrix).unwrap();
    let result = run(&mut session, json!({"matrix":matrix,"path":dir.as_os_str().to_string_lossy()})).unwrap();
    assert_eq!(result["passes"], 1);
    let files = result["files"].as_array().unwrap();
    assert_eq!(files.len(), 12);
    assert_eq!(preview.len(), 12);
    for (f, path) in files.iter().zip(preview) {
        assert_eq!(f["path"], json!(path));
        let audio = suhina_media::decode_file(&path).unwrap();
        assert_eq!(audio.channels, 2);
        assert!(audio.samples.iter().any(|s| s.abs() > 0.01));
    }
    for (name, start, end) in [("A", 0.0, 0.55), ("B", 0.25, 1.0)] {
        let reference = dir.join(format!("{name}.wav"));
        run(&mut session, json!({"path":reference,"range":{"start":start,"end":end}})).unwrap();
        let original = std::fs::read(reference).unwrap();
        for stem in ["Main", "Bass", "Backing"] {
            let bytes = std::fs::read(dir.join(name).join(format!("{stem}.wav"))).unwrap();
            assert!(bytes == original, "{name}/{stem} differs from a separate render");
        }
    }
    assert!(session.source().is_none());
    assert!(!session.can_undo());
}

#[test]
fn exact_frame_ranges_include_the_first_frame_and_exclude_the_end() {
    let dir = crate::temp_dir::TempDir::new("matrix-frame");
    let mut session = crate::support::toned(one_track());
    let reference = dir.join("reference.wav");
    run(&mut session, json!({"path":reference})).unwrap();
    let matrix = json!({"pattern":"{range}","formats":[{"format":"wav"}],
        "ranges":[{"name":"Frame","start":513,"end":514,"frameRate":SR,"sources":["main"]}]});
    let result = run(&mut session, json!({"path":dir.display().to_string(),"matrix":matrix})).unwrap();
    assert_eq!(result["files"][0]["frames"], 1);
    assert_eq!(samples_of(&dir.join("Frame.wav")), samples_of(&reference)[1026..1028]);
    let legacy = dir.join("short.wav");
    run(&mut session, json!({"path":legacy,"range":{"start":513.0/24000.0,"end":514.0/24000.0}})).unwrap();
    assert_eq!(samples_of(&legacy), samples_of(&dir.join("Frame.wav")));
}

#[test]
fn every_encoder_writes_one_channel_and_pcm_keeps_the_normalized_peak() {
    let dir = crate::temp_dir::TempDir::new("matrix-mono");
    let mut session = crate::support::toned(one_track());
    let matrix = json!({"mono":true,"normalize":true,"pattern":"{source}",
        "ranges":[{"name":"Part","sources":[1],"start":0,"end":1}],
        "formats":[{"format":"wav"},{"format":"flac","bitDepth":"16"},{"format":"ogg"},{"format":"mp3","mp3Rate":"v2"}]});
    let params = json!({"path":dir.display().to_string(),"matrix":matrix,"overwrite":true});
    run(&mut session, params.clone()).unwrap();
    let flac = std::fs::read(dir.join("Bass.flac")).unwrap();
    run(&mut session, params).unwrap();
    assert!(flac == std::fs::read(dir.join("Bass.flac")).unwrap());
    for format in ["wav", "flac", "ogg", "mp3"] {
        let audio = suhina_media::decode_file(&dir.join(format!("Bass.{format}"))).unwrap();
        assert_eq!(audio.channels, 1, "{format}");
        let peak = audio.samples.iter().fold(0.0_f32, |peak, s| peak.max(s.abs()));
        assert!(peak > 0.1);
        if matches!(format, "wav" | "flac") {
            assert_eq!(audio.samples.len(), 24000);
            assert!((peak - 10f32.powf(-0.3 / 20.0)).abs() < 0.0001);
        }
    }
}

#[test]
fn tails_cut_continue_release_and_fold_at_the_same_boundary() {
    let dir = crate::temp_dir::TempDir::new("matrix-tail");
    let mut project = one_track();
    project.arrangement.lanes[0].clips.push(Clip::new(ContentId(1), 1.0, 1.0));
    project.assign_ids().unwrap();
    let mut session = crate::support::toned(project);
    let mut take = |kind: &str| {
        let matrix = json!({"tailMode":kind,"tail":0.5,"pattern":kind,"ranges":[{"name":"A","sources":["main"],"start":0,"end":1}],"formats":[{"format":"wav"}]});
        run(&mut session, json!({"matrix":matrix,"path":dir.display().to_string()})).unwrap();
        samples_of(&dir.join(format!("{kind}.wav")))
    };
    let (cut, extra, decay, wrap) = (take("cut"), take("extra"), take("decay"), take("wrap"));
    assert_eq!(cut.len(), 48000);
    assert_eq!(wrap.len(), cut.len());
    assert_eq!(extra.len(), 72000);
    assert_eq!(decay.len(), extra.len());
    assert!(extra[48000..] != decay[48000..]);
    for (i, sample) in wrap.iter().enumerate() {
        assert_eq!(*sample, cut[i] + decay.get(48000 + i).copied().unwrap_or_default());
    }
}

#[test]
fn the_whole_batch_is_checked_before_writing() {
    let dir = crate::temp_dir::TempDir::new("matrix-conflict");
    let mut session = crate::support::toned(one_track());
    let existing = dir.join("Bass.wav");
    std::fs::write(&existing, b"previous take").unwrap();
    for pattern in ["{source}", "../{source}", "/absolute", "{unknown}", "same", "CON/{source}"] {
        let params = json!({"matrix":{"pattern":pattern,"formats":[{"format":"wav"}],"ranges":[{"name":"A","sources":["main",1]}]},"path":dir.display().to_string()});
        assert!(run(&mut session, params).is_err(), "{pattern}");
        assert_eq!(std::fs::read(&existing).unwrap(), b"previous take");
        assert_eq!(std::fs::read_dir(&*dir).unwrap().count(), 1);
    }
}

#[cfg(unix)]
#[test]
fn matrix_does_not_follow_links_in_output_patterns() {
    let dir = crate::temp_dir::TempDir::new("matrix-link");
    let outside = crate::temp_dir::TempDir::new("matrix-outside");
    std::os::unix::fs::symlink(&*outside, dir.join("A")).unwrap();
    let mut session = crate::support::toned(one_track());
    let matrix =
        json!({"pattern":"{range}/{source}","formats":[{"format":"wav"}],"ranges":[{"name":"A","sources":[1]}]});
    assert!(run(&mut session, json!({"matrix":matrix,"path":dir.display().to_string(),"overwrite":true})).is_err());
    assert_eq!(std::fs::read_dir(&*outside).unwrap().count(), 0);
}
