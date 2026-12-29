// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

#![allow(clippy::unwrap_used)] // Test fixtures outside #[test] functions.

#[path = "../../tests/temp_dir.rs"]
mod temp_dir;

use super::*;
use suhina_test_support::{WavFormat, write_wav};
use temp_dir::TempDir;

fn settings(dir: &Path, pattern: &str) -> Value {
    json!({"path":dir,"matrix":{"pattern":pattern,
        "ranges":[{"name":"Verse","start":0,"end":128,"frameRate":48000,"sources":["main"]}],
        "formats":[{"format":"wav","sampleRate":48000}]}})
}

fn example() -> ExportData {
    let mut session = Session::new(crate::demo_project());
    session.set_implicit_tones(true);
    session.export_data()
}

fn sample(path: &Path) -> ExportData {
    write_wav(path, 48000, 1, WavFormat::Float32, &[0.25; 4096]);
    let mut session = Session::new(crate::blank_project());
    session.execute("clip.addFiles", &json!({"paths":[path],"start":0})).unwrap();
    session.export_data()
}

fn run(store: &Store<'_>, data: &ExportData, id: &str, params: Value) -> Value {
    store.dispatch(data, id, &params, &ExportProgress::default()).unwrap()
}

fn count(folder: &Path, ext: &str) -> usize {
    fs::read_dir(folder).unwrap().flatten().filter(|e| e.path().extension().is_some_and(|s| s == ext)).count()
}

#[test]
fn a_new_process_recovers_an_interrupted_job_paused_and_never_repeats_a_finished_one() {
    let dir = TempDir::new("queue-restart");
    let store = Store::desktop(dir.join("queue"));
    let data = example();
    let mut params = settings(&dir, "mix");
    params["overwrite"] = json!(true);
    run(&store, &data, "queue.add", params);
    {
        let (_lock, mut index) = store.read().unwrap();
        index.jobs[0].status = Status::Running;
        store.save(&index).unwrap();
    }
    let store = Store::desktop(dir.join("queue"));
    let result = run(&store, &data, "queue.run", json!({}));
    assert_eq!(result["jobs"][0]["status"], "paused");
    assert_eq!(result["jobs"][0]["overwrite"], false);
    assert!(!dir.join("mix.wav").exists());
    let result = run(&store, &data, "queue.retry", json!({"job":1}));
    assert_eq!(result["jobs"][0]["status"], "finished", "{result}");
    assert_eq!(count(&dir.join("queue"), "suhina"), 0);
    fs::remove_file(dir.join("mix.wav")).unwrap();
    run(&store, &data, "queue.run", json!({}));
    assert!(!dir.join("mix.wav").exists());
    assert!(store.dispatch(&data, "queue.retry", &json!({"job":1}), &Default::default()).is_err());
}

#[test]
fn stable_media_is_verified_relinked_and_retried_without_blocking_another_project() {
    let dir = TempDir::new("queue-stable");
    let store = Store::desktop(dir.join("queue"));
    let path = dir.join("take.wav");
    let original = sample(&path);
    run(&store, &original, "queue.add", settings(&dir, "take mix"));
    let other = example();
    run(&store, &other, "queue.add", settings(&dir, "other"));
    let moved = dir.join("moved.wav");
    fs::rename(&path, &moved).unwrap();
    write_wav(&path, 48000, 1, WavFormat::Float32, &[0.5; 4096]);
    let result = run(&store, &other, "queue.run", json!({}));
    assert_eq!(result["jobs"][0]["status"], "attention", "{result}");
    assert_eq!(result["jobs"][1]["status"], "finished");
    assert!(!dir.join("take mix.wav").exists());
    assert!(dir.join("other.wav").is_file());
    let source = &result["jobs"][0]["missing"][0];
    assert!(
        store
            .dispatch(&other, "queue.relink", &json!({"job":1,"source":source,"path":path}), &Default::default())
            .is_err()
    );
    fs::remove_file(&path).unwrap();
    let result = run(&store, &other, "queue.retry", json!({"job":1}));
    assert_eq!(result["jobs"][0]["status"], "attention");
    run(&store, &other, "queue.relink", json!({"job":1,"source":source,"path":moved}));
    let result = run(&store, &other, "queue.retry", json!({"job":1}));
    assert_eq!(result["jobs"][0]["status"], "finished", "{result}");
    let rendered = suhina_media::decode_file(&dir.join("take mix.wav")).unwrap();
    assert_eq!(rendered.frames(), 128);
    assert!(rendered.samples.iter().any(|s| *s != 0.0));
    assert!(moved.is_file(), "only private media may be released");
}

#[test]
fn temporary_audio_is_shared_until_the_last_consumer_finishes() {
    let dir = TempDir::new("queue-private");
    let root = dir.join("queue");
    let store = Store::desktop(root.clone());
    let path = dir.join("imported.wav");
    let mut data = sample(&path);
    data.imported_media = data.origins.values().cloned().collect();
    run(&store, &data, "queue.add", settings(&dir, "first"));
    run(&store, &data, "queue.add", settings(&dir, "second"));
    assert_eq!(count(&root, "pcm"), 1);
    fs::remove_file(&path).unwrap();
    drop(data);
    let context = Session::new(crate::blank_project()).queue_context();
    let copy = run(&store, &context, "queue.duplicate", json!({"job":1}));
    assert_eq!(copy["job"], 3);
    assert_ne!(copy["jobs"][0]["files"], copy["jobs"][2]["files"]);
    run(&store, &context, "queue.remove", json!({"job":1}));
    run(&store, &context, "queue.move", json!({"job":3,"index":0}));
    let changed = run(&store, &context, "queue.edit", json!({"job":3,"matrix":settings(&dir,"changed")["matrix"]}));
    assert_eq!(changed["jobs"][0]["job"], 3);
    run(&store, &context, "queue.cancel", json!({"job":2}));
    let result = run(&store, &context, "queue.run", json!({}));
    assert_eq!(result["jobs"][0]["status"], "finished", "{result}");
    assert_eq!(result["jobs"][1]["status"], "paused");
    assert_eq!(count(&root, "pcm"), 1);
    assert!(dir.join("changed.wav").is_file());
    run(&store, &context, "queue.remove", json!({"job":2}));
    assert_eq!(count(&root, "pcm"), 0);
    assert_eq!(count(&root, "suhina"), 0);
}

#[test]
fn cancellation_and_a_late_destination_leave_the_file_alone() {
    let dir = TempDir::new("queue-conflict");
    let store = Store::desktop(dir.join("queue"));
    let data = example();
    run(&store, &data, "queue.add", settings(&dir, "Mix"));
    assert!(store.dispatch(&data, "queue.add", &settings(&dir, "mix"), &Default::default()).is_err());
    let stop = ExportProgress::default();
    stop.cancel();
    let result = store.dispatch(&data, "queue.run", &json!({}), &stop).unwrap();
    assert_eq!(result["jobs"][0]["status"], "paused");
    let path = dir.join("Mix.wav");
    fs::write(&path, b"existing").unwrap();
    let result = run(&store, &data, "queue.retry", json!({"job":1}));
    assert_eq!(result["jobs"][0]["status"], "attention");
    assert_eq!(fs::read(&path).unwrap(), b"existing");
    run(&store, &data, "queue.edit", json!({"job":1,"overwrite":true}));
    let result = run(&store, &data, "queue.run", json!({}));
    assert_eq!(result["jobs"][0]["status"], "finished");
    assert_eq!(suhina_media::decode_file(&path).unwrap().frames(), 128);
}

#[test]
fn confined_jobs_are_separate_and_require_both_input_and_output_grants() {
    let dir = TempDir::new("queue-grants");
    let root = dir.join("queue");
    let output = dir.join("allowed");
    fs::create_dir(&output).unwrap();
    let roots = [output.canonicalize().unwrap()];
    let data = sample(&dir.join("outside.wav"));
    let desktop = Store::desktop(root.clone());
    run(&desktop, &data, "queue.add", settings(&output, "desktop"));
    let restricted = Store::confined(root.clone(), &roots, &roots).unwrap();
    assert_eq!(restricted.list().unwrap()["jobs"], json!([]));
    let allowed = settings(&output, "allowed");
    assert!(restricted.dispatch(&data, "queue.add", &allowed, &Default::default()).is_err());
    assert!(restricted.dispatch(&example(), "queue.add", &settings(&dir, "outside"), &Default::default()).is_err());
    run(&restricted, &example(), "queue.add", allowed);
    let revoked = Store::confined(root, &[], &roots).unwrap();
    assert_eq!(revoked.list().unwrap()["jobs"], json!([]));
    run(&revoked, &example(), "queue.run", json!({}));
    assert!(!output.join("allowed.wav").exists());
    assert!(!output.join("desktop.wav").exists());
}

#[test]
fn a_damaged_index_is_never_replaced_or_used_for_cleanup() {
    let dir = TempDir::new("queue-damaged");
    let root = dir.join("queue");
    let store = Store::desktop(root.clone());
    let data = example();
    run(&store, &data, "queue.add", settings(&dir, "mix"));
    let path = root.join("queue.json");
    for broken in [r#"{"version":123,"next":1,"jobs":[]}"#, r#"{"version":1,"jobs":[]"#] {
        fs::write(&path, broken).unwrap();
        assert!(store.dispatch(&data, "queue.remove", &json!({"job":1}), &Default::default()).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), broken);
        assert_eq!(count(&root, "suhina"), 1);
    }
}

#[cfg(unix)]
#[test]
fn an_output_subfolder_swapped_for_a_link_is_refused_when_the_job_starts() {
    let dir = TempDir::new("queue-link");
    let store = Store::desktop(dir.join("queue"));
    let data = example();
    let output = dir.join("output");
    run(&store, &data, "queue.add", settings(&output, "linked/file"));
    fs::create_dir(&output).unwrap();
    std::os::unix::fs::symlink(&*dir, output.join("linked")).unwrap();
    let result = run(&store, &data, "queue.run", json!({}));
    assert_eq!(result["jobs"][0]["status"], "attention");
    assert!(!dir.join("file.wav").exists());
}

#[test]
fn captures_with_bad_plugin_state_do_not_publish_outputs() {
    let dir = TempDir::new("queue-plugin");
    let store = Store::desktop(dir.join("queue"));
    let mut data = example();
    data.warnings.push("The plug-in did not return its state".into());
    let result = run(&store, &data, "queue.add", settings(&dir, "failed"));
    assert_eq!(result["jobs"][0]["status"], "attention");
    let result = run(&store, &data, "queue.retry", json!({"job":1}));
    assert_eq!(result["jobs"][0]["status"], "attention");
    assert!(!dir.join("failed.wav").exists());
}

#[test]
fn a_missing_sample_can_be_relinked_after_an_unreadable_choice() {
    let dir = TempDir::new("queue-relink");
    let store = Store::desktop(dir.join("queue"));
    let file = dir.join("take.wav");
    let mut data = sample(&file);
    let moved = dir.join("moved.wav");
    fs::rename(&file, &moved).unwrap();
    data.audio.files.clear();
    let result = run(&store, &data, "queue.add", settings(&dir, "mix"));
    let source = &result["jobs"][0]["missing"][0];
    assert_eq!(result["jobs"][0]["status"], "attention");
    fs::write(&file, b"broken").unwrap();
    let invalid = json!({"job":1,"source":source,"path":file});
    assert!(store.dispatch(&data, "queue.relink", &invalid, &Default::default()).is_err());
    let result = run(&store, &data, "queue.relink", json!({"job":1,"source":source,"path":moved}));
    assert_eq!(result["jobs"][0]["status"], "pending");
}

#[test]
fn an_agent_cannot_use_decoded_audio_without_its_authorized_origin() {
    let dir = TempDir::new("queue-origin");
    let roots = [dir.canonicalize().unwrap()];
    let store = Store::confined(dir.join("queue"), &roots, &roots).unwrap();
    let mut data = sample(&dir.join("audio.wav"));
    assert_eq!(media_origins(&data).unwrap().len(), 1);
    data.origins.clear();
    assert!(media_origins(&data).is_err());
    assert!(store.dispatch(&data, "queue.add", &settings(&dir, "render"), &Default::default()).is_err());
}

#[test]
fn a_failed_index_commit_releases_new_private_assets() {
    let dir = TempDir::new("queue-commit");
    let root = dir.join("queue");
    let store = Store::desktop(root.clone());
    let mut data = sample(&dir.join("imported.wav"));
    data.imported_media = data.origins.values().cloned().collect();
    fs::create_dir_all(root.join("queue.json.saving")).unwrap();
    assert!(store.dispatch(&data, "queue.add", &settings(&dir, "render"), &Default::default()).is_err());
    assert_eq!(count(&root, "pcm"), 0);
    assert_eq!(count(&root, "suhina"), 0);
    assert_eq!(store.list().unwrap()["jobs"], json!([]));
}

#[test]
fn preset_matches_groups_and_mix_members_by_kind_and_name_across_sessions() {
    use suhina_model::ChannelRole;
    let dir = TempDir::new("preset-bus");
    let store = Store::desktop(dir.join("queue"));
    let mut data = example();
    data.project.channels[0].role = ChannelRole::Submix;
    let preset = json!({"name":"Mix delivery","default":true,"matrix":{
        "project":"Yesterday","date":"2001-01-01","pattern":"{range}/{source}",
        "prefix":"{project}-","suffix":"-dry",
        "formats":[{"format":"wav"}],
        "ranges":[{"name":"Intro","start":0,"end":2,"sources":[1,{"name":"Duo","tracks":[1,2],"routed":true}]}]
    }});
    let save = run(&store, &data, "queue.presetSave", preset.clone());
    assert_eq!(save["default"], "Mix delivery");
    assert!(store.preset(&data.project, "queue.presetSave", &preset).is_err());
    let next = Store::desktop(dir.join("queue"));
    let name = json!({"name":"Mix delivery"});
    let mut another = example();
    another.project.channels[2].role = ChannelRole::Submix;
    another.project.tracks[2].name = "Drums".into();
    let load = run(&next, &another, "queue.presetLoad", name.clone());
    let matrix = &load["matrix"];
    assert_eq!(matrix["ranges"][0]["sources"][0], 3);
    assert_eq!(matrix["ranges"][0]["sources"][1]["tracks"], json!([3, 2]));
    assert_eq!(matrix["ranges"][0]["sources"][1]["routed"], true);
    assert!(matrix.get("date").is_none() && matrix.get("project").is_none());
    let paths = export_preview(&another.project, "Today", &dir, matrix).unwrap();
    assert_eq!(paths[0], dir.join("Intro/Today-Drums-dry.wav"));
    assert_eq!(paths[1], dir.join("Intro/Today-Duo-dry.wav"));
    another.project.channels[0].role = ChannelRole::Submix;
    let ambiguous = run(&next, &another, "queue.presetLoad", name.clone());
    assert!(ambiguous["matrix"].is_null());
    another.project.tracks[0].name = "Kick".into();
    another.project.tracks[2].name = "Snare".into();
    assert!(run(&next, &another, "queue.presetLoad", name.clone())["matrix"].is_null());
    let picked = json!({"name":"Mix delivery","tracks":[3,2]});
    assert_eq!(run(&next, &another, "queue.presetLoad", picked)["matrix"], *matrix);
    let wrong = json!({"name":"Mix delivery","tracks":[2,3]});
    assert!(next.preset(&another.project, "queue.presetLoad", &wrong).is_err());
    assert!(run(&next, &data, "queue.presetRemove", name)["default"].is_null());
    assert_eq!(run(&next, &data, "queue.presets", json!({}))["presets"], json!([]));
}

#[test]
fn filename_affixes_are_applied_inside_the_folder_before_extension_and_checked_before_writing() {
    let dir = TempDir::new("preset-affix");
    let store = Store::desktop(dir.join("queue"));
    let data = example();
    let mut params = settings(&dir, "{range}/{source}");
    for key in ["prefix", "suffix"] {
        for bad in ["../", "no/", "bad\\", "{bogus}"] {
            params["matrix"][key] = json!(bad);
            assert!(export_preview(&data.project, "Test", &dir, &params["matrix"]).is_err());
        }
        params["matrix"][key] = json!("");
    }
    params["matrix"]["prefix"] = json!("v1-");
    params["matrix"]["suffix"] = json!("-{samplerate}");
    run(&store, &data, "queue.add", params);
    run(&store, &data, "queue.duplicate", json!({"job":1}));
    run(&store, &data, "queue.run", json!({}));
    assert!(dir.join("Verse/v1-Main-48000.wav").is_file());
    assert!(dir.join("Verse/v1-Main-48000 (2).wav").is_file());
}

#[test]
fn broken_preset_data_is_rejected_without_overwriting_the_library() {
    let dir = TempDir::new("preset-broken");
    let store = Store::desktop(dir.join("queue"));
    let data = example();
    let (path, _) = store.preset_file(false).unwrap();
    let damaged =
        br#"{"version":1,"default":"Kit","presets":{"Kit":{"sources":{},"matrix":42,"follow":false,"single":false}}}"#;
    fs::write(&path, damaged).unwrap();
    assert!(store.preset(&data.project, "queue.presetLoad", &json!({"name":"Kit"})).is_err());
    assert_eq!(fs::read(path).unwrap(), damaged);
}
