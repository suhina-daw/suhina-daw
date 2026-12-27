// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use suhina_model::*;

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("suhina-media-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("set")).unwrap();
    dir
}

fn write_wav(path: &Path, channels: u16, frames: usize) {
    let spec =
        hound::WavSpec { channels, sample_rate: 44_100, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
    let mut w = hound::WavWriter::create(path, spec).unwrap();
    for i in 0..frames * usize::from(channels) {
        w.write_sample(if i % 2 == 0 { 16_384i16 } else { -16_384 }).unwrap();
    }
    w.finalize().unwrap();
}

fn project_with_audio(file: &str, absolute: Option<String>) -> Project {
    Project {
        contents: vec![ClipContent {
            linked: false,
            id: ContentId(1),
            name: "a".into(),
            length: 4.0,
            lanes: vec![ContentLane {
                target: None,
                data: LaneData::Audio(AudioRegion { absolute_file: absolute, ..AudioRegion::new(file) }),
            }]
            .into(),
            extensions: Extensions::default(),
            scale: None,
        }],
        ..Project::default()
    }
}

#[test]
fn decode_budgets_reject_hostile_formats_and_growth_before_allocating() {
    assert!(decode_limit(1_000_000, 64).is_err());
    assert!(decode_limit(999, 1).is_err());
    assert_eq!(decode_limit(384000, 32).unwrap(), MAX_DECODED_SAMPLES);
    let mut samples = vec![0.; 8];
    let capacity = samples.capacity();
    assert!(reserve_audio(&mut samples, 9, 16).is_err());
    assert!(reserve_audio(&mut samples, usize::MAX, 16).is_err());
    assert_eq!(samples.capacity(), capacity);
    reserve_audio(&mut samples, 8, 16).unwrap();
    assert!(samples.capacity() <= 16);
}

#[test]
fn project_sources_cannot_escape_by_absolute_path_parent_or_symlink() {
    let dir = temp_dir("confined");
    write_wav(&dir.join("outside.wav"), 1, 16);
    for name in ["../outside.wav".to_string(), dir.join("outside.wav").display().to_string()] {
        let mut project = project_with_audio(&name, Some(name.clone()));
        project.channels.push(Channel::new(ChannelId(1), "Sampler"));
        project.channels[0].devices.push(Device {
            instrument: false,
            inputs: Vec::new(),
            id: Default::default(),
            name: "Sampler".into(),
            kind: DeviceKind::Builtin("sampler".into()),
            enabled: true,
            state: None,
            params: vec![],
            hidden_params: vec![],
            knob_params: Vec::new(),
            automation: vec![],
            clip_host: false,
            extensions: Extensions::default(),
        });
        project.channels[0].devices[0].set_sample_file(&name);
        let (pool, warnings) = load_project_audio(&project, &dir.join("set"));
        assert!(pool.files.is_empty() && !warnings.is_empty());
        assert!(!missing_audio(&project, &dir.join("set")).is_empty());
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(dir.join("outside.wav"), dir.join("set/link.wav")).unwrap();
        assert!(locate("link.wav", None, &dir.join("set"), &Trusted::default()).is_none());
    }
    #[cfg(windows)]
    {
        if std::os::windows::fs::symlink_file(dir.join("outside.wav"), dir.join("set/link.wav")).is_ok() {
            assert!(locate("link.wav", None, &dir.join("set"), &Trusted::default()).is_none());
        }
        assert!(locate(r"\\untrusted-server\share\sound.wav", None, &dir.join("set"), &Trusted::default()).is_none());
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn decodes_wav_to_interleaved_f32() {
    let dir = temp_dir("decode");
    let path = dir.join("tone.wav");
    write_wav(&path, 2, 1000);
    let data = decode_file(&path).unwrap();
    assert_eq!((data.sample_rate, data.channels, data.frames()), (44_100, 2, 1000));
    assert!((data.samples[0] - 0.5).abs() < 1e-3 && (data.samples[1] + 0.5).abs() < 1e-3);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Counts bytes read rather than measuring elapsed time: prefix decoding must leave the tail.
struct CountedSource {
    cursor: std::io::Cursor<Vec<u8>>,
    read: Arc<AtomicUsize>,
}

impl std::io::Read for CountedSource {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        let count = std::io::Read::read(&mut self.cursor, out)?;
        self.read.fetch_add(count, Ordering::Relaxed);
        Ok(count)
    }
}

impl std::io::Seek for CountedSource {
    fn seek(&mut self, pos: std::io::SeekFrom) -> std::io::Result<u64> {
        std::io::Seek::seek(&mut self.cursor, pos)
    }
}

impl symphonia::core::io::MediaSource for CountedSource {
    fn is_seekable(&self) -> bool {
        true
    }
    fn byte_len(&self) -> Option<u64> {
        Some(self.cursor.get_ref().len() as u64)
    }
}

#[test]
fn prefix_decoding_stops_reading_after_the_requested_frames() {
    let dir = temp_dir("prefix-reads");
    let path = dir.join("long.wav");
    write_wav(&path, 2, 10 * 44_100);
    let bytes = std::fs::read(&path).unwrap();
    let total = bytes.len();
    let read = Arc::new(AtomicUsize::new(0));
    let source = CountedSource { cursor: std::io::Cursor::new(bytes), read: Arc::clone(&read) };
    let stream = MediaSourceStream::new(Box::new(source), Default::default());
    let mut hint = Hint::new();
    hint.with_extension("wav");
    let data = AudioReader::new(stream, &hint).unwrap().collect(Some(2.0)).unwrap();
    assert_eq!((data.channels, data.frames()), (2, 2 * 44_100));
    assert_eq!(&data.samples[..2], &[0.5, -0.5]);
    assert!(read.load(Ordering::Relaxed) < total / 2, "the rest of the file is not read");
    for seconds in [0.0, -1.0, f64::NAN, f64::INFINITY, MAX_SECONDS + 1.0] {
        assert!(decode_file_prefix(&path, seconds).is_err());
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_compressed_prefix_matches_the_full_decode_and_short_files_are_kept() {
    use crate::write::{AudioFileSpec, AudioFormat, BitDepth, WriteMode, write_audio_file};
    let dir = temp_dir("prefix-flac");
    let path = dir.join("long.flac");
    let samples: Vec<f32> = (0..3 * 8_000).flat_map(|i| [((i % 100) as f32 - 50.0) / 100.0; 2]).collect();
    let spec = AudioFileSpec { format: AudioFormat::Flac, depth: BitDepth::Pcm16, ..AudioFileSpec::float_wav(8_000) };
    write_audio_file(&path, &samples, &spec, WriteMode::Export { overwrite: false }).unwrap();
    let whole = decode_file(&path).unwrap();
    let mut selected = Vec::new();
    let seen = AudioReader::open(&path)
        .unwrap()
        .read_blocks(
            12_345..17_777,
            || Ok(()),
            |samples| {
                selected.extend_from_slice(samples);
                Ok(())
            },
        )
        .unwrap();
    assert_eq!(seen, 17_778);
    assert_eq!(selected, whole.samples[24_690..35_554]);
    let prefix = decode_file_prefix(&path, 2.0).unwrap();
    assert_eq!(prefix.frames(), 16_000);
    assert_eq!(prefix.samples, whole.samples[..32_000]);
    assert_eq!(decode_file_prefix(&path, 5.0).unwrap().samples, whole.samples);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn project_paths_stay_inside_the_project_folder() {
    let dir = temp_dir("resolve");
    write_wav(&dir.join("shared.wav"), 1, 100);
    // A shared project cannot read a sibling folder.
    let (pool, warnings) = load_project_audio(&project_with_audio("../shared.wav", None), &dir.join("set"));
    assert!(pool.files.is_empty() && warnings.len() == 1);
    write_wav(&dir.join("set/shared.wav"), 1, 100);

    // Relative path broken, absolute path still good.
    let absolute = dir.join("set/shared.wav").display().to_string();
    let (pool, warnings) = load_project_audio(&project_with_audio("moved/away.wav", Some(absolute)), &dir.join("set"));
    assert!(warnings.is_empty(), "{warnings:?}");
    assert!(pool.files.contains_key("moved/away.wav"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn missing_files_are_listed_with_their_clips() {
    let dir = std::env::temp_dir().join(format!("suhina-media-missing-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("set")).unwrap();
    write_wav(&dir.join("set").join("here.wav"), 1, 100);
    let mut project =
        project_with_audio("gone.wav", Some(dir.join("elsewhere").join("gone.wav").display().to_string()));
    let missing = missing_audio(&project, &dir.join("set"));
    assert_eq!(missing.len(), 1);
    assert_eq!(missing[0].file, "gone.wav");
    assert_eq!(missing[0].last_path, dir.join("elsewhere").join("gone.wav"));
    assert_eq!(missing[0].clips, project.arrangement.lanes.iter().map(|l| l.clips.len()).sum::<usize>());
    project = project_with_audio("here.wav", None);
    assert!(missing_audio(&project, &dir.join("set")).is_empty());
    assert_eq!(locate("here.wav", None, &dir.join("set"), &Trusted::default()), Some(dir.join("set").join("here.wav")));
    let _ = std::fs::remove_dir_all(&dir);
}

/// A sampler inside a device group plays its file as one on the track does: the file is
/// decoded with the project, listed when it is missing, and counted as a sampler, not a clip.
#[test]
fn a_grouped_sampler_s_file_is_decoded_and_missed_like_a_track_s() {
    let dir = temp_dir("grouped-sampler");
    write_wav(&dir.join("set").join("kick.wav"), 1, 100);
    let sampler = |file: &str| {
        let mut device = Device::new("Sampler", DeviceKind::Builtin("sampler".into()));
        device.set_sample_file(file);
        device
    };
    let grouped = |file: &str| {
        let mut branch = Branch::new("Branch 1");
        branch.devices.push(sampler(file));
        Device::group("Group", DeviceGroup::with_branches(vec![branch]))
    };
    let mut project = Project::default();
    project.channels.push(Channel::new(ChannelId(1), "Drums"));
    project.channels[0].devices.push(grouped("kick.wav"));
    let decoded = decode_project_audio_found(&project, &dir.join("set"), &Trusted::default());
    assert!(decoded.pool.files.contains_key("kick.wav"), "{:?}", decoded.warnings);

    project.channels[0].devices.push(grouped("gone.wav"));
    project.channels[0].devices.push(sampler("gone.wav"));
    let missing = missing_audio(&project, &dir.join("set"));
    assert_eq!(missing.len(), 1);
    assert_eq!((missing[0].file.as_str(), missing[0].clips, missing[0].samplers), ("gone.wav", 0, 2));
    let _ = std::fs::remove_dir_all(&dir);
}

/// A name a sampler and a clip share resolves through whichever of them names a file that is
/// there: the sampler's stale absolute path does not leave the clip silent or missing.
#[test]
fn a_stale_reference_does_not_hide_a_good_one_of_the_same_name() {
    let dir = temp_dir("shared-name");
    let good = dir.join("library").join("loop.wav");
    std::fs::create_dir_all(good.parent().unwrap()).unwrap();
    write_wav(&good, 1, 100);
    let mut project = project_with_audio("loop.wav", Some(good.display().to_string()));
    let mut sampler = Device::new("Sampler", DeviceKind::Builtin("sampler".into()));
    sampler.set_sample_reference("loop.wav", &dir.join("gone").join("loop.wav").display().to_string());
    project.channels.push(Channel::new(ChannelId(1), "Keys"));
    project.channels[0].devices.push(sampler);
    let trusted = Trusted { local: true, ..Trusted::default() };
    let decoded = decode_project_audio_found(&project, &dir.join("set"), &trusted);
    assert!(decoded.pool.files.contains_key("loop.wav"), "{:?}", decoded.warnings);
    assert!(missing_audio_trusted(&project, &dir.join("set"), &trusted).is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

/// A sampler that plays a name whole finds the file a clip playing one of its tracks found,
/// when its own absolute path is stale.
#[test]
fn a_name_played_whole_takes_the_file_a_track_of_it_found() {
    let dir = temp_dir("whole-and-track");
    let good = dir.join("library").join("loop.wav");
    std::fs::create_dir_all(good.parent().unwrap()).unwrap();
    write_wav(&good, 1, 100);
    let mut project = project_with_audio("loop.wav", Some(good.display().to_string()));
    if let LaneData::Audio(region) = &mut project.contents[0].lanes[0].data {
        region.stream = Some(0);
    }
    let mut sampler = Device::new("Sampler", DeviceKind::Builtin("sampler".into()));
    sampler.set_sample_reference("loop.wav", &dir.join("gone").join("loop.wav").display().to_string());
    project.channels.push(Channel::new(ChannelId(1), "Keys"));
    project.channels[0].devices.push(sampler);
    let trusted = Trusted { local: true, ..Trusted::default() };
    let decoded = decode_project_audio_found(&project, &dir.join("set"), &trusted);
    assert!(decoded.pool.files.contains_key("loop.wav"), "{:?}", decoded.warnings);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_empty_region_names_no_file_so_nothing_is_decoded_or_missed() {
    // An empty audio clip (clip.create on an audio track) has no file yet.
    let (pool, warnings) = load_project_audio(&project_with_audio("", None), Path::new("nowhere"));
    assert!(pool.files.is_empty() && warnings.is_empty(), "{warnings:?}");
    assert!(missing_audio(&project_with_audio("", None), Path::new("nowhere")).is_empty());
}

#[test]
fn missing_and_broken_files_are_warnings() {
    let dir = temp_dir("broken");
    std::fs::write(dir.join("set").join("noise.wav"), b"definitely not audio").unwrap();
    let (pool, warnings) = load_project_audio(&project_with_audio("gone.wav", None), &dir.join("set"));
    assert!(pool.files.is_empty() && warnings[0].contains("not found"));
    let (pool, warnings) = load_project_audio(&project_with_audio("noise.wav", None), &dir.join("set"));
    assert!(pool.files.is_empty() && warnings.len() == 1, "{warnings:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn decoding_says_which_file_each_name_was_read_from() {
    let dir = temp_dir("found");
    let set = std::path::absolute(dir.join("set")).unwrap();
    write_wav(&set.join("in.wav"), 1, 16);
    let outside = std::path::absolute(dir.join("out.wav")).unwrap();
    write_wav(&outside, 1, 16);
    std::fs::write(set.join("noise.wav"), b"definitely not audio").unwrap();
    let trusted = Trusted { files: [outside.clone()].into(), ..Trusted::default() };
    // In the project's folder, and outside it where trusted, under the name the clip gives it.
    let decoded = decode_project_audio_found(&project_with_audio("in.wav", None), &set, &trusted);
    assert_eq!(decoded.found.get("in.wav"), Some(&set.join("in.wav")));
    let named = project_with_audio("moved/out.wav", Some(outside.display().to_string()));
    let decoded = decode_project_audio_found(&named, &set, &trusted);
    assert_eq!(decoded.found.get("moved/out.wav"), Some(&outside));
    assert!(decoded.pool.files.contains_key("moved/out.wav"));
    // A file that is missing or does not decode was read from nowhere.
    for name in ["gone.wav", "noise.wav"] {
        let decoded = decode_project_audio_found(&project_with_audio(name, None), &set, &trusted);
        assert!(decoded.found.is_empty() && decoded.pool.files.is_empty() && decoded.warnings.len() == 1, "{name}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_stems_file_is_decoded_once_with_a_key_per_track() {
    let data = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests").join("data");
    let mut project = project_with_audio("tones-aac.stem.mp4", None);
    let lane = project.contents[0].lanes[0].clone();
    project.contents[0].lanes.clear();
    // Stems 1 and 3, and the same file played whole (its first track, the master).
    for stream in [Some(1), Some(3), None] {
        let mut lane = lane.clone();
        if let LaneData::Audio(region) = &mut lane.data {
            region.stream = stream;
        }
        project.contents[0].lanes.push(lane);
    }
    let (pool, warnings) = load_project_audio(&project, &data);
    assert!(warnings.is_empty(), "{warnings:?}");
    let mut keys: Vec<_> = pool.files.keys().cloned().collect();
    keys.sort();
    assert_eq!(
        keys,
        [
            "tones-aac.stem.mp4",
            "tones-aac.stem.mp4#0",
            "tones-aac.stem.mp4#1",
            "tones-aac.stem.mp4#2",
            "tones-aac.stem.mp4#3",
            "tones-aac.stem.mp4#4"
        ]
    );
    assert_eq!(pool.files["tones-aac.stem.mp4#1"].frames(), 44_100);
}

/// A project opened by its bare file name has the empty path as its folder: its files are
/// found in the current folder (the tests run in the crate's folder).
#[test]
fn a_project_opened_by_its_bare_name_finds_its_files_beside_it() {
    let found = locate("tests/data/tones-plain.stem.mp4", None, std::path::Path::new(""), &Trusted::default());
    assert!(found.is_some_and(|p| p.ends_with("tones-plain.stem.mp4")));
}

#[test]
fn generated_audio_must_fit_the_project_decoder() {
    assert!(project_sample_count(48_000, 1, 0).is_err());
    let frames = 48_000 * 60 * 50;
    assert_eq!(project_sample_count(48_000, 1, frames).unwrap(), frames);
    assert!(project_sample_count(48_000, 2, frames).is_err());
    let last = MAX_DECODED_SAMPLES / 2;
    assert_eq!(project_sample_count(48_000, 2, last).unwrap(), MAX_DECODED_SAMPLES);
    assert!(project_sample_count(48_000, 2, last + 1).is_err());
    assert!(project_sample_count(48_000, 2, usize::MAX).is_err());
    assert!(project_sample_count(8000, 1, 7200 * 8000 + 1).is_err());
}

#[test]
fn a_late_wav_selection_skips_the_prefix_and_reports_exact_eof() {
    let dir = temp_dir("late-wav");
    let path = dir.join("long.wav");
    write_wav(&path, 2, 441_000);
    let bytes = std::fs::read(&path).unwrap();
    let size = bytes.len();
    let read = Arc::new(AtomicUsize::new(0));
    let source = CountedSource { cursor: std::io::Cursor::new(bytes), read: Arc::clone(&read) };
    let stream = MediaSourceStream::new(Box::new(source), Default::default());
    let mut hint = Hint::new();
    hint.with_extension("wav");
    let mut selected = Vec::new();
    let frames = AudioReader::new(stream, &hint)
        .unwrap()
        .read_blocks(
            440_987..441_000,
            || Ok(()),
            |block| {
                selected.extend_from_slice(block);
                Ok(())
            },
        )
        .unwrap();
    assert_eq!(frames, 441_000);
    assert_eq!(selected, [0.5, -0.5].repeat(13));
    assert!(read.load(Ordering::Relaxed) < size / 2);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn an_empty_project_wav_is_refused_before_creating_a_file() {
    let dir = temp_dir("empty-project-wav");
    let path = dir.join("empty.wav");
    let result = crate::write::write_project_wav(&path, &[], 48_000, 2);
    assert!(result.is_err());
    assert!(!path.exists());
    let _ = std::fs::remove_dir_all(dir);
}
