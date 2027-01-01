// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[test]
fn a_track_that_plays_no_notes_is_offered_no_instrument_or_midi_effect() {
    assert!(offered("instrument", None), "an instrument makes a new track");
    for kind in ["instrument", "midi_effect"] {
        assert!(offered(kind, Some(true)), "{kind} on a MIDI track");
        assert!(!offered(kind, Some(false)), "{kind} on an audio track");
    }
    for kind in ["effect", "midi_effect"] {
        assert!(!offered(kind, None), "{kind} goes on the selected track only");
    }
    assert!(offered("effect", Some(false)) && offered("effect", Some(true)));
    for kind in ["sample", "midi"] {
        assert!(offered(kind, Some(false)) && offered(kind, Some(true)) && offered(kind, None), "{kind}");
    }
    for kind in ["project", "audio_effect", "stems", ""] {
        assert!(!offered(kind, None), "{kind} is added from the browser");
    }
}

#[test]
fn the_header_names_the_bar_and_the_beat_within_it() {
    assert_eq!(place_label(0.0, 4.0), "Bar 1");
    assert_eq!(place_label(64.0, 4.0), "Bar 17");
    assert_eq!(place_label(66.0, 4.0), "Bar 17.3");
    assert_eq!(place_label(6.5, 3.0), "Bar 3", "half a beat into the bar is still its start");
    assert_eq!(place_label(7.5, 3.0), "Bar 3.2");
    assert_eq!(place_label(8.0, 0.0), "Bar 3", "a bar of no length counts as four beats");
}

#[test]
fn refusing_says_why() {
    let found = Found {
        item: Item::Device("sampler".into()),
        name: "Sampler".into(),
        kind: "instrument",
        detail: None,
        plugin: false,
        format: None,
        folder: None,
    };
    assert!(refused(&found, Some(false)).is_some_and(|w| w.contains("MIDI track")));
    assert_eq!(refused(&found, Some(true)), None);
    assert_eq!(kind_label(&found), "Instrument");
}

fn plugin(name: &str, kind: &'static str, format: PluginFormat) -> Found {
    Found {
        item: Item::Plugin(format!("{}:/{name}#{name}", format.name())),
        name: name.into(),
        kind,
        detail: None,
        plugin: true,
        format: Some(format),
        folder: None,
    }
}

#[test]
fn a_plugin_row_shows_its_format_at_the_right_and_in_its_name() {
    let diva = plugin("Diva", "instrument", PluginFormat::Vst3);
    let shown = row(&diva);
    assert_eq!(shown.tag.as_deref(), Some("VST3"));
    assert_eq!(shown.label, "Add Diva (VST3)");
    assert_eq!(shown.text, "Diva\nPlug-in instrument");
}

#[test]
fn the_format_buttons_keep_plugins_of_the_chosen_formats_while_they_show() {
    let vst2 = plugin("Diva", "instrument", PluginFormat::Vst2);
    let clap = plugin("Diva", "instrument", PluginFormat::Clap);
    let builtin = Found { format: None, plugin: false, ..plugin("EQ", "effect", PluginFormat::Vst3) };
    let mut filter = Filter { kinds: Vec::new(), formats: vec![PluginFormat::Clap] };
    assert!(filter.keeps(&vst2, false), "no instruments or effects chosen: the format buttons are hidden and keep all");
    filter.kinds = vec![Kind::Instruments];
    assert!(filter.shows_formats(false));
    assert!(!filter.keeps(&vst2, false) && filter.keeps(&clap, false), "only CLAP");
    assert!(filter.keeps(&builtin, false), "a built-in device has no format and stays");
    filter.formats.clear();
    assert!(filter.keeps(&vst2, false), "no format chosen: every format");
    filter.kinds = vec![Kind::Samples];
    assert!(!filter.shows_formats(false));
}

/// A library refresh that lands after the quick-add search ran must run it again, so a
/// preset deleted from an indexed Presets folder cannot stay listed from the stale index.
#[test]
fn a_library_refresh_runs_the_quick_add_search_again() {
    let dir = std::env::temp_dir().join(format!("suhina-quick-add-refresh-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let presets = dir.join("Presets/fm-synth/User");
    std::fs::create_dir_all(&presets).unwrap();
    let preset = presets.join("Home Squeeze.fm-synth.preset.suhina");
    std::fs::write(
        &preset,
        r#"{ "format": "suhina-preset", "version": 1, "device": "fm-synth", "role": "instrument", "name": "Home Squeeze", "params": {} }"#,
    )
    .unwrap();
    let settings = dir.join("settings");
    std::fs::create_dir_all(&settings).unwrap();
    let mut library = suhina_library::Library::new(Some(settings));
    library.add_folder(&presets).unwrap();
    let mut app = blank_app();
    app.set_file_library(library);
    app.set_library_base(dir.clone());
    let project = app.projects.active().unwrap();
    app.quick_add_filter = Filter { kinds: vec![Kind::Presets], formats: Vec::new() };
    app.quick_add = Some(QuickAdd {
        trial: false,
        text: "squeeze".into(),
        picked: 0,
        project,
        track: None,
        beat: 0.0,
        devices_only: false,
        found: Vec::new(),
        searched: None,
        job: None,
        focus: false,
        delete_confirm: None,
    });
    let ctx = egui::Context::default();
    // By file, not by name: a preset that ships may have the same name.
    let keys =
        |app: &App| -> Vec<String> { app.quick_add.as_ref().unwrap().found.iter().map(|f| f.item.key()).collect() };
    // As paths: Windows writes the same one with either slash.
    let lists = |app: &App| keys(app).iter().any(|key| std::path::Path::new(key) == preset);
    app.quick_add_search(&ctx);
    assert!(lists(&app), "the preset is listed: {:?}", keys(&app));

    // The file is gone and the refresh finishes after the last search: the next frame must
    // search again against the new index.
    std::fs::remove_file(&preset).unwrap();
    app.projects_mut().file_library_mut().refresh(Some(&presets)).unwrap();
    app.quick_add_search(&ctx);
    assert!(!lists(&app), "the stale row is gone: {:?}", keys(&app));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_kind_buttons_choose_what_is_searched() {
    assert_eq!(Filter::default().categories(false), [Category::All], "nothing chosen: everything");
    let filter = Filter { kinds: vec![Kind::Presets, Kind::Samples], formats: Vec::new() };
    assert_eq!(
        filter.categories(false),
        [Category::Samples, Category::Midi, Category::Presets],
        "in the buttons' order"
    );
    let mut kinds = vec![Kind::Effects];
    toggle(&mut kinds, Kind::Effects);
    toggle(&mut kinds, Kind::Instruments);
    assert_eq!(kinds, [Kind::Instruments]);
    assert!(offered("preset", Some(false)), "a preset says itself whether the track can take it");
}

#[test]
fn a_device_only_palette_lists_devices_and_presets_but_not_samples() {
    let devices = [Category::Instruments, Category::Effects, Category::Presets];
    assert_eq!(Filter::default().categories(true), devices, "no samples or MIDI files");
    let samples = Filter { kinds: vec![Kind::Samples], formats: Vec::new() };
    assert_eq!(samples.categories(true), devices, "only samples chosen: every device still listed");
    let both = Filter { kinds: vec![Kind::Instruments, Kind::Samples], formats: Vec::new() };
    assert_eq!(both.categories(true), [Category::Instruments], "only the chosen device kind");
    for kind in ["instrument", "effect", "midi_effect", "preset"] {
        assert!(adds_device(kind), "{kind} adds a device");
    }
    for kind in ["sample", "midi", "project", ""] {
        assert!(!adds_device(kind), "{kind} does not add a device");
    }
    assert!(Filter { kinds: vec![Kind::Instruments], formats: Vec::new() }.shows_formats(true));
    assert!(!Filter { kinds: vec![Kind::Presets], formats: Vec::new() }.shows_formats(true));
}

#[test]
fn the_search_hint_names_only_what_the_palette_lists() {
    assert_eq!(search_hint(false), "Search devices, plug-ins, samples and presets");
    assert_eq!(search_hint(true), "Search devices, plug-ins and presets", "a device-only palette lists no samples");
}

#[test]
fn a_device_only_palette_drops_samples_from_the_results() {
    let mut app = blank_app();
    let project = app.projects.active().unwrap();
    app.quick_add = Some(QuickAdd {
        trial: false,
        text: String::new(),
        picked: 0,
        project,
        track: Some(TrackId(1)),
        beat: 0.0,
        devices_only: true,
        found: Vec::new(),
        searched: None,
        job: None,
        focus: false,
        delete_confirm: None,
    });
    let found = |name: &str, kind: &'static str| Found {
        item: Item::Device("fm-synth".into()),
        name: name.into(),
        kind,
        detail: None,
        plugin: false,
        format: None,
        folder: None,
    };
    app.quick_add_results(vec![
        found("Kick", "sample"),
        found("Beat", "midi"),
        found("FM Synth", "instrument"),
        found("Home Squeeze", "preset"),
        found("EQ", "effect"),
    ]);
    let names: Vec<String> = app.quick_add.as_ref().unwrap().found.iter().map(|f| f.name.clone()).collect();
    assert_eq!(names, ["FM Synth", "Home Squeeze", "EQ"], "only what adds a device");
}

#[test]
fn switching_projects_closes_quick_add_instead_of_retargeting_it() {
    let mut app = App::new();
    let first = app.open_project(Session::new(suhina_session::blank_project()), &[], OpenAs::NewTab).unwrap();
    app.shown = View::Arrangement;
    app.arrangement.selected_tracks = vec![TrackId(1)];
    app.arrangement.track_focus = true;
    app.do_action("view.quickAdd", &mut Vec::new());
    assert!(app.quick_add_open());
    assert_eq!(app.quick_add.as_ref().unwrap().project, first);

    let second = app.open_project(Session::new(suhina_session::blank_project()), &[], OpenAs::NewTab).unwrap();
    assert_ne!(first, second);
    assert_eq!(app.projects.active(), Some(second), "the new project is active");
    let ctx = egui::Context::default();
    let mut output = ctx.run_ui(Default::default(), |ui| app.quick_add_ui(ui.ctx()));
    output.textures_delta.clear();

    assert!(!app.quick_add_open(), "the palette closes when its project is no longer active");
    for id in [first, second] {
        let session = app.projects.get(id).unwrap();
        assert!(
            session.project().channels.iter().all(|c| c.devices.is_empty()),
            "nothing was added to project {}",
            id.0
        );
    }
}

/// The tracks' names and devices, to compare two ways of adding.
fn tracks_and_devices(app: &App) -> Vec<(String, Vec<String>)> {
    let p = app.session().map(|s| s.project().clone()).unwrap_or_default();
    p.tracks
        .iter()
        .map(|t| {
            let devices = p.channel_of_track(t.id).map(|c| c.devices.iter().map(|d| d.name.clone()).collect());
            (p.shown_track_name(t.id), devices.unwrap_or_default())
        })
        .collect()
}

fn blank_app() -> App {
    let mut app = App::new();
    app.set_session(suhina_session::Session::new(suhina_session::blank_project()), &[]);
    app
}

/// A device from the palette lands as a drag from the browser does: the same commands, so the
/// same names (a track named after its new instrument, #946) and the same devices.
#[test]
fn a_device_from_the_palette_lands_as_a_drag_from_the_browser_does() {
    let device = |id: &str, name: &str, kind: &'static str| Found {
        item: Item::Device(id.into()),
        name: name.into(),
        kind,
        detail: None,
        plugin: false,
        format: None,
        folder: None,
    };
    let dragged =
        |found: &Found, kind| BrowserItem { key: found.item.key(), name: found.name.clone(), kind, plugin: false };
    let fm = device("fm-synth", "FM Synth", "instrument");
    let sampler = device("sampler", "Sampler", "instrument");
    let reverb = device("reverb", "Reverb", "effect");
    // An effect with no track selected is not added from the palette (see below).
    let cases: [(&Found, drop::ItemKind, Option<TrackId>); 3] = [
        (&fm, drop::ItemKind::Instrument, Some(TrackId(2))),
        (&reverb, drop::ItemKind::Effect, Some(TrackId(3))),
        (&fm, drop::ItemKind::Instrument, None),
    ];
    for (found, kind, track) in cases {
        let (mut palette, mut drag) = (blank_app(), blank_app());
        // An instrument already there is replaced, and the track's name follows.
        for app in [&mut palette, &mut drag] {
            app.quick_add_choose(&sampler, Some(TrackId(2)), 0.0);
        }
        palette.quick_add_choose(found, track, 0.0);
        let target = match track {
            Some(track) => DropTarget::Track(track),
            None => DropTarget::NewTracks { beat: Some(0.0), scene: None },
        };
        drag.drop_items(&[dragged(found, kind)], target, false);
        assert_eq!(tracks_and_devices(&palette), tracks_and_devices(&drag), "{} on {track:?}", found.name);
    }
}

#[test]
fn a_drum_kit_from_the_palette_lands_as_a_drag_from_the_browser_does() {
    let kit = Found {
        item: Item::Device("drum-kit".into()),
        name: "Drum Kit".into(),
        kind: "instrument",
        detail: None,
        plugin: false,
        format: None,
        folder: None,
    };
    let dragged =
        BrowserItem { key: kit.item.key(), name: kit.name.clone(), kind: drop::ItemKind::Instrument, plugin: false };
    for track in [Some(TrackId(2)), None] {
        let (mut palette, mut drag) = (blank_app(), blank_app());
        palette.quick_add_choose(&kit, track, 0.0);
        let target = match track {
            Some(track) => DropTarget::Track(track),
            None => DropTarget::NewTracks { beat: Some(0.0), scene: None },
        };
        drag.drop_items(std::slice::from_ref(&dragged), target, false);
        assert_eq!(tracks_and_devices(&palette), tracks_and_devices(&drag), "Drum Kit on {track:?}");
    }
}

/// A drum kit preset from the palette decodes its pad samples on the drop worker, as a drop
/// does, and says when a sample did not load.
#[test]
fn a_kit_preset_from_the_palette_decodes_its_samples_on_the_worker() {
    let dir = std::env::temp_dir().join(format!("suhina-quick-add-kit-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let sample = dir.join("kick.wav");
    let mut writer = hound::WavWriter::create(
        &sample,
        hound::WavSpec {
            channels: 1,
            sample_rate: 48_000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        },
    )
    .unwrap();
    for _ in 0..4_800 {
        writer.write_sample(1_000_i16).unwrap();
    }
    writer.finalize().unwrap();
    let mut source = suhina_session::Session::new(suhina_session::blank_project());
    source.set_library_base(dir.clone());
    source.execute("device.addDrumKit", &json!({ "track": 1 })).unwrap();
    source
        .execute("device.loadSample", &json!({ "track": 1, "device": "0/1/0", "path": sample.display().to_string() }))
        .unwrap();
    let saved = source.execute("device.savePreset", &json!({ "track": 1, "device": 0, "name": "Kit A" })).unwrap();
    let found = Found {
        item: Item::File(PathBuf::from(saved["preset"].as_str().unwrap())),
        name: "Kit A".into(),
        kind: "preset",
        detail: None,
        plugin: false,
        format: None,
        folder: None,
    };
    let mut app = blank_app();
    let before = app.session().unwrap().project().clone();
    app.quick_add_choose(&found, Some(TrackId(1)), 0.0);
    assert!(app.pending_drop.is_some(), "the preset's sample is decoded on the worker");
    assert_eq!(app.session().unwrap().project(), &before, "nothing is added before decoding finishes");
    app.finish_drop();
    let after = app.session().unwrap().project().clone();
    let channel = after.track(TrackId(1)).and_then(|t| t.channel).unwrap();
    let group = after.channel(channel).unwrap().devices[0].as_group().cloned().unwrap();
    assert!(group.drum_kit);
    assert_eq!(group.branches[1].devices[0].sample_file(), Some(sample.display().to_string().as_str()));
    assert!(matches!(&app.status, Status::Done(_)), "{:?}", app.status);

    // A missing sample file still adds the kit, and the status names it.
    std::fs::remove_file(&sample).unwrap();
    let mut app = blank_app();
    app.quick_add_choose(&found, Some(TrackId(2)), 0.0);
    let Status::Hint(message) = &app.status else { panic!("{:?}", app.status) };
    assert!(message.contains("sample did not load"), "{message}");
    let after = app.session().unwrap().project().clone();
    let channel = after.track(TrackId(2)).and_then(|t| t.channel).unwrap();
    assert!(after.channel(channel).unwrap().devices[0].as_group().is_some_and(|group| group.drum_kit));
    let _ = std::fs::remove_dir_all(&dir);
}

/// A Cab Loader from the palette and one dragged start on the file its folder lists first
/// ([docs/spec/nam-amp-and-cab.md]): the same commands, so the same state.
#[test]
fn the_palette_and_the_drag_start_the_cab_loader_on_its_folders_first_file() {
    use suhina_engine::model::*;
    let dir = std::env::temp_dir().join(format!("suhina-quick-add-nam-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let irs = dir.join("IRs");
    std::fs::create_dir_all(irs.join("Suhina")).unwrap();
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 48_000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(irs.join("Suhina").join("green.wav"), spec).unwrap();
    writer.write_sample(16_384_i16).unwrap();
    drop(writer);

    let found = Found {
        item: Item::Device("nam-cab-loader".into()),
        name: "Cab Loader".into(),
        kind: "effect",
        detail: None,
        plugin: false,
        format: None,
        folder: None,
    };
    let dragged =
        |found: &Found, kind| BrowserItem { key: found.item.key(), name: found.name.clone(), kind, plugin: false };
    let (mut palette, mut drag) = (blank_app(), blank_app());
    for app in [&mut palette, &mut drag] {
        app.set_nam_default_folders(dir.join("models"), irs.clone());
    }
    palette.quick_add_choose(&found, Some(TrackId(3)), 0.0);
    drag.drop_items(&[dragged(&found, drop::ItemKind::Effect)], DropTarget::Track(TrackId(3)), false);
    assert_eq!(tracks_and_devices(&palette), tracks_and_devices(&drag), "the palette matches the drag");
    let file_of = |app: &App| {
        let session = app.session().unwrap();
        let channel = session.project().tracks.iter().find(|t| t.id.0 == 3).and_then(|t| t.channel).unwrap();
        let device = session.project().channel(channel).unwrap().devices.last().unwrap();
        String::from_utf8(device.state.as_ref().map(|b| b.as_ref().to_vec()).unwrap_or_default()).unwrap_or_default()
    };
    let wanted = irs.join("Suhina").join("green.wav").display().to_string();
    assert_eq!(file_of(&palette), wanted, "the palette's cab runs the folder's first file");
    assert_eq!(file_of(&drag), wanted, "the drag's cab runs the folder's first file");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn an_effect_with_no_track_selected_says_to_select_one_and_adds_nothing() {
    let mut app = blank_app();
    let before = tracks_and_devices(&app);
    let reverb = Found {
        item: Item::Device("reverb".into()),
        name: "Reverb".into(),
        kind: "effect",
        detail: None,
        plugin: false,
        format: None,
        folder: None,
    };
    app.quick_add_choose(&reverb, None, 0.0);
    assert_eq!(tracks_and_devices(&app), before);
    assert!(matches!(&app.status, Status::Hint(why) if why.contains("Select a track")), "{:?}", app.status);
}
