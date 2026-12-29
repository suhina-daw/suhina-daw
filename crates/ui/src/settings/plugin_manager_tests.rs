// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use crate::settings::settings_view::PluginRow;

#[test]
fn rows_are_picked_alone_with_ctrl_and_as_a_run_with_shift() {
    let order: Vec<String> = ["a", "b", "c", "d"].map(String::from).to_vec();
    let mut state = ManagerState::default();
    state.pick("b", false, false, &order);
    state.pick("d", true, false, &order);
    assert_eq!(state.picked, ["b", "d"]);
    state.pick("b", true, false, &order);
    assert_eq!(state.picked, ["d"], "Ctrl takes a picked row out");
    state.pick("a", false, true, &order);
    assert_eq!(state.picked, ["a", "b"], "Shift takes the run from the row clicked last");
    state.pick("c", false, false, &order);
    assert_eq!(state.picked, ["c"], "a plain click picks that row only");
}

#[test]
fn a_right_click_turns_the_picked_rows_in_view_on_or_off() {
    let strings = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let picked = strings(&["b", "gone", "d", "hidden"]);
    // The search shows a to d; "hidden" is out of it, "gone" went in a rescan.
    let order = strings(&["a", "b", "c", "d"]);
    assert_eq!(batch(&picked, "d", &order), ["b", "d"]);
    assert_eq!(batch(&picked, "c", &order), ["c"], "a row not picked: that one alone");
}

fn plugin(name: &str, vendor: &str, kind: &str, format: &str, enabled: bool) -> PluginRow {
    PluginRow {
        name: name.into(),
        vendor: vendor.into(),
        kind: kind.into(),
        format: format.into(),
        version: "1".into(),
        file: format!("/{format}/{name}.{format}"),
        spec: format!("{format}:/{format}/{name}.{format}#00"),
        enabled,
        owned: false,
        hosting: "binary".into(),
        ara: false,
        ara_disabled: false,
        presets: Vec::new(),
    }
}

fn view() -> PluginsView {
    PluginsView {
        found: vec![
            plugin("Verb 10", "Zeta", "effect", "vst3", true),
            plugin("Verb 9", "Alpha", "effect", "vst3", false),
            plugin("Keys", "Alpha", "instrument", "clap", true),
        ],
        failed: vec![("/vst3/Broken.vst3".into(), "the plug-in has no factory".into())],
        incompatible: vec![("/vst/Old.dll".into(), "built for x86_64 only; Suhina runs on arm64".into(), None)],
        ..PluginsView::default()
    }
}

fn names(plugins: &PluginsView, state: &ManagerState) -> Vec<String> {
    lines(plugins, state).iter().map(|l| l.cells[1].clone()).collect()
}

#[test]
fn the_table_lists_plugins_and_files_sorted_and_searched() {
    let plugins = view();
    let mut state = ManagerState { sort: (1, false), ..ManagerState::default() };
    assert_eq!(names(&plugins, &state), ["Broken.vst3", "Keys", "Old.dll", "Verb 9", "Verb 10"], "natural order");
    state.sort = (2, false);
    let vendors: Vec<String> = lines(&plugins, &state).iter().map(|l| l.cells[2].clone()).collect();
    assert_eq!(vendors[2..], ["Alpha", "Alpha", "Zeta"]);
    state.sort = (6, true);
    let first = lines(&plugins, &state).into_iter().next().map(|l| l.cells[6].clone());
    assert_eq!(first.as_deref(), Some("Wrong architecture"), "status, descending");
    state.search = "zeta".into();
    assert_eq!(lines(&plugins, &state).len(), 1);
    state.search = "x86".into();
    let found = lines(&plugins, &state);
    assert_eq!((found.len(), found[0].kind), (1, Kind::Incompatible(0)), "the reason is searched too");
}

#[test]
fn the_sidebar_shows_a_shelf_a_type_some_formats_and_a_vendor() {
    let plugins = view();
    let mut state = ManagerState { sort: (1, false), ..ManagerState::default() };
    state.shelf = Shelf::Enabled;
    assert_eq!(names(&plugins, &state), ["Keys", "Verb 10"]);
    state.shelf = Shelf::Disabled;
    assert_eq!(names(&plugins, &state), ["Verb 9"]);
    state.shelf = Shelf::Attention;
    assert_eq!(names(&plugins, &state), ["Broken.vst3", "Old.dll"], "failed and other processor");
    state.shelf = Shelf::Failed;
    assert_eq!(names(&plugins, &state), ["Broken.vst3"]);
    state.shelf = Shelf::Incompatible;
    assert_eq!(names(&plugins, &state), ["Old.dll"]);
    state.shelf = Shelf::Plugins;
    assert_eq!(names(&plugins, &state), ["Keys", "Verb 9", "Verb 10"], "the plug-ins, no files");
    state.shelf = Shelf::All;
    state.types = TypeFilter::Instruments;
    assert_eq!(names(&plugins, &state), ["Keys"], "a type leaves the files out");
    state.types = TypeFilter::Effects;
    assert_eq!(names(&plugins, &state), ["Verb 9", "Verb 10"]);
    state.types = TypeFilter::All;
    state.formats = vec!["vst2".into()];
    assert_eq!(names(&plugins, &state), ["Old.dll"], "a library file is a VST2 one");
    state.formats.push("clap".into());
    assert_eq!(names(&plugins, &state), ["Keys", "Old.dll"]);
    state.formats.clear();
    state.vendor = Some("Alpha".into());
    assert_eq!(names(&plugins, &state), ["Keys", "Verb 9"]);
    state.search = "verb".into();
    state.reset_filters();
    assert_eq!(names(&plugins, &state).len(), 5, "Reset filters shows every row again");
    assert_eq!(vendors(&plugins), ["Alpha", "Zeta"], "each vendor once");
}

#[test]
fn the_notice_counts_the_files_that_need_attention() {
    let counts = Counts::of(&view());
    assert_eq!((counts.plugins, counts.enabled, counts.disabled, counts.attention()), (3, 2, 1, 2));
    assert_eq!(counts.notice().as_deref(), Some("1 file failed to scan · 1 uses an incompatible architecture"));
    let many = Counts { failed: 6, incompatible: 6, ..Counts::default() };
    assert_eq!(many.notice().as_deref(), Some("6 files failed to scan · 6 use an incompatible architecture"));
    let other = Counts { incompatible: 2, ..Counts::default() };
    assert_eq!(other.notice().as_deref(), Some("2 files use an incompatible architecture"));
    assert_eq!(Counts::default().notice(), None, "nothing to review, no notice");
}

#[test]
fn the_file_fills_what_the_other_columns_leave() {
    let area = Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, ROW));
    let spans = spans(area, &WIDTHS, true, true);
    assert_eq!(spans[0].0, 0.0);
    assert!((spans[FILE].1 - 1000.0).abs() < 0.01, "the columns fill the width, the file last");
    let laid: Vec<(f32, f32)> = LAYOUT.iter().map(|&c| spans[c]).collect();
    assert!(laid.windows(2).all(|w| (w[0].1 - w[1].0).abs() < 0.01), "no gaps");
    assert!(spans[ACTION].1 <= spans[FILE].0 + 0.01, "Scan again before the file, beside the status");
    let without = spans_of_file(area, false);
    assert!(without > spans[FILE].1 - spans[FILE].0, "no file rows: the action column gives its room to the file");
    let hidden = super::spans(area, &WIDTHS, true, false);
    assert!((hidden[ACTION].1 - 1000.0).abs() < 0.01, "a hidden file: the name takes its room");
    assert!(hidden[1].1 - hidden[1].0 > WIDTHS[1]);
}

fn spans_of_file(area: Rect, actions: bool) -> f32 {
    let (left, right) = spans(area, &WIDTHS, actions, true)[FILE];
    right - left
}

#[test]
fn a_dragged_width_is_kept_no_narrower_than_the_column_allows() {
    let mut state = ManagerState::default();
    assert_eq!(state.column_widths(), WIDTHS, "the widths at first");
    state.set_width(2, 260.4);
    assert_eq!(state.widths.len(), COLUMN_COUNT, "every width is kept once one is dragged");
    assert_eq!(state.widths[2], 260);
    assert_eq!(state.column_widths()[1], WIDTHS[1], "the others keep theirs");
    state.set_width(1, 3.0);
    assert_eq!(state.column_widths()[1], MIN_WIDTHS[1]);
    // Widths read back from the settings, shorter than the columns, fill the rest from the start.
    let read = ManagerState { widths: vec![28, 300], ..ManagerState::default() };
    assert_eq!(read.column_widths()[1], 300.0);
    assert_eq!(read.column_widths()[3], WIDTHS[3]);
}

#[test]
fn files_of_the_same_name_in_two_folders_get_a_scan_again_each() {
    let (one, two) = ("/system/d3dcompiler_47.dll", "/plugins/vst/d3dcompiler_47.dll");
    assert_ne!(scan_again_id(one), scan_again_id(two), "the id is made from the whole path (#1461)");
    assert_ne!(scan_again_label(one), scan_again_label(two), "the label names the folder too");
    assert!(scan_again_label(one).starts_with("Scan again d3dcompiler_47.dll"), "and still the file");
    assert!(scan_again_label(two).ends_with("/plugins/vst"), "{}", scan_again_label(two));
}

#[test]
fn an_incompatible_audio_units_bundle_can_be_revealed() {
    assert_eq!(
        reveal_path("au:aumu/old1/Old1", Some("/Library/Audio/Plug-Ins/Components/Old.component")),
        Some("/Library/Audio/Plug-Ins/Components/Old.component".into())
    );
    assert_eq!(reveal_path("au:aumu/old1/Old1", None), None, "a registered component with no bundle has no folder");
    assert_eq!(
        reveal_path("/Library/Audio/Plug-Ins/VST3/Old.vst3", None),
        Some("/Library/Audio/Plug-Ins/VST3/Old.vst3".into())
    );
    let mut plugins = view();
    plugins.incompatible = vec![(
        "au:aumu/old1/Old1".into(),
        "built for x86_64 only; Suhina runs on arm64".into(),
        Some("/Library/Audio/Plug-Ins/Components/Old.component".into()),
    )];
    let line = lines(&plugins, &ManagerState::default())
        .into_iter()
        .find(|line| line.file == "au:aumu/old1/Old1")
        .unwrap_or_else(|| panic!("the incompatible Audio Unit is listed"));
    assert_eq!(line.reveal.as_deref(), Some("/Library/Audio/Plug-Ins/Components/Old.component"));
}

#[test]
fn each_of_two_same_named_files_is_scanned_again_by_its_own_button() {
    use egui_kittest::{Harness, kittest::Queryable};
    let one = "/one/d3dcompiler_47.dll".to_string();
    let two = "/two/d3dcompiler_47.dll".to_string();
    let plugins = PluginsView {
        failed: vec![(one.clone(), "could not load".into())],
        incompatible: vec![(two.clone(), "built for x86 only".into(), None)],
        ..PluginsView::default()
    };
    // Wide enough for the table to show every column up to Scan again without scrolling.
    let mut harness = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(1600.0, 600.0)).build_ui_state(
        |ui, state: &mut (PluginsView, Option<PluginRequest>)| {
            crate::kit::theme::install(ui.ctx());
            let area = ui.max_rect();
            if let Some(request) = show(ui, area, &mut state.0).request {
                state.1 = Some(request);
            }
        },
        (plugins, None),
    );
    harness.run();
    let first = harness.get_by_label(&scan_again_label(&one)).rect();
    let second = harness.get_by_label(&scan_again_label(&two)).rect();
    assert_ne!(first, second, "two buttons, one in each row");
    // Both, so a shared id, which would hand every click to one of them, fails here.
    harness.get_by_label(&scan_again_label(&one)).click();
    harness.run();
    assert_eq!(harness.state().1, Some(PluginRequest::ScanFiles(vec![one])), "the first row's own file");
    harness.get_by_label(&scan_again_label(&two)).click();
    harness.run();
    assert_eq!(harness.state().1, Some(PluginRequest::ScanFiles(vec![two])), "the second row's own file");
}

#[test]
fn a_preset_type_two_plug_ins_open_has_a_choice_and_the_first_is_the_default() {
    use egui_kittest::{Harness, kittest::Queryable};
    let (vst3, vst2) =
        (plugin("Lead", "Maker", "instrument", "vst3", true), plugin("Lead", "Maker", "instrument", "vst2", true));
    let row = PresetRow {
        key: "vst2:4C656164".into(),
        files: ".fxp and .fxb".into(),
        plugin: vst3.spec.clone(),
        choices: vec![vst3.spec.clone(), vst2.spec.clone()],
    };
    let mut harness = Harness::builder().allow_missing_glyphs().with_size(egui::vec2(400.0, 300.0)).build_ui_state(
        |ui, state: &mut (PluginsView, PresetRow, Option<Option<String>>)| {
            crate::kit::theme::install(ui.ctx());
            let rect = Rect::from_min_size(ui.max_rect().min, Vec2::new(260.0, 24.0));
            if let Some(picked) = preset_choice(ui, rect, &state.0, &state.1, ".fxp and .fxb presets open in") {
                state.2 = Some(picked);
            }
        },
        (PluginsView { found: vec![vst3, vst2.clone()], ..PluginsView::default() }, row, None),
    );
    harness.run();
    harness.get_by_label(".fxp and .fxb presets open in: Lead (VST3)").click();
    harness.run();
    harness.get_by_label("Lead (VST2)").click();
    harness.run();
    assert_eq!(harness.state().2, Some(Some(vst2.spec.clone())));
    // The first is what the type opens in without a choice, so picking it takes the choice away.
    harness.state_mut().1.plugin = vst2.spec;
    harness.run();
    harness.get_by_label(".fxp and .fxb presets open in: Lead (VST2)").click();
    harness.run();
    harness.get_by_label("Lead (VST3)").click();
    harness.run();
    assert_eq!(harness.state().2, Some(None));
}

#[test]
fn columns_are_hidden_and_shown_again_and_a_wide_table_scrolls_sideways() {
    let mut state = ManagerState::default();
    assert!((0..COLUMN_COUNT).all(|c| state.shows(c)), "every column at first");
    state.set_shown(FILE, false);
    state.set_shown(2, false);
    assert_eq!(state.hidden, ["File", "Vendor"]);
    assert!(!state.shows(FILE) && !state.shows(2));
    state.set_shown(1, false);
    assert!(state.shows(1), "the name is never hidden");
    let widths = state.shown_widths();
    assert_eq!((widths[2], widths[FILE]), (0.0, 0.0), "a hidden column takes no width");
    let area = Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, ROW));
    let spans = spans(area, &widths, true, false);
    assert_eq!(spans[FILE].0, spans[FILE].1, "the file hidden: no width for it");
    state.set_shown(FILE, true);
    assert_eq!(state.hidden, ["Vendor"]);
    // Narrower than the columns and a path's room: the table is laid out wider and scrolls.
    let all = ManagerState::default();
    let others: f32 = WIDTHS.iter().enumerate().filter(|(i, _)| *i != FILE).map(|(_, w)| w).sum();
    assert_eq!(all.content_width(400.0, true), others + FILE_WANT);
    assert_eq!(all.content_width(5000.0, true), 5000.0, "wide enough: the table fills the room");
}

#[test]
fn the_menu_offers_only_the_switch_that_changes_something() {
    let plugins = view();
    let spec = |name: &str| plugins.found.iter().find(|p| p.name == name).map(|p| p.spec.clone()).unwrap_or_default();
    let keys = vec![spec("Verb 10"), spec("Verb 9"), spec("Keys"), file_key("/vst3/Broken.vst3")];
    let (on, off) = split_by_state(&keys, &plugins);
    assert_eq!(on, [spec("Verb 10"), spec("Keys")], "Turn off: the ones on");
    assert_eq!(off, [spec("Verb 9")], "Turn on: the ones off; the file is neither");
    let (on, off) = split_by_state(&[spec("Verb 9")], &plugins);
    assert!(on.is_empty() && off.len() == 1, "every one picked is off: no Turn off");
}

#[test]
fn one_switch_turns_every_picked_plug_in_on_or_off() {
    let plugins = view();
    let spec = |name: &str| plugins.found.iter().find(|p| p.name == name).map(|p| p.spec.clone()).unwrap_or_default();
    let mixed = vec![spec("Verb 10"), spec("Verb 9")];
    assert_eq!(
        switch_for_many(&mixed, &plugins),
        Some((false, vec![spec("Verb 9")], true)),
        "some off: shows off, turns them on"
    );
    let on = vec![spec("Verb 10"), spec("Keys")];
    assert_eq!(switch_for_many(&on, &plugins), Some((true, on.clone(), false)), "all on: shows on, turns them all off");
    assert_eq!(switch_for_many(&[file_key("/vst3/Broken.vst3")], &plugins), None, "files only: no switch");
}

#[test]
fn the_rest_of_a_vendor_is_what_is_on_and_not_marked_as_owned() {
    let mut plugins = view();
    let spec = |plugins: &PluginsView, name: &str| {
        plugins.found.iter().find(|p| p.name == name).map(|p| p.spec.clone()).unwrap_or_default()
    };
    plugins.found.push(plugin("Comp", "Alpha", "effect", "vst3", true));
    assert!(rest_of_vendor("Alpha", &plugins).is_empty(), "nothing marked: nothing is turned off");
    if let Some(keys) = plugins.found.iter_mut().find(|p| p.name == "Keys") {
        keys.owned = true;
    }
    assert_eq!(rest_of_vendor("Alpha", &plugins), [spec(&plugins, "Comp")], "on and not owned; Verb 9 is off already");
    assert!(rest_of_vendor("Zeta", &plugins).is_empty(), "another vendor is left alone");
    let state = ManagerState { shelf: Shelf::Owned, ..ManagerState::default() };
    assert_eq!(names(&plugins, &state), ["Keys"], "the Owned shelf");
    let keys = vec![spec(&plugins, "Keys"), spec(&plugins, "Comp")];
    assert_eq!(split_by_owned(&keys, &plugins), (vec![spec(&plugins, "Keys")], vec![spec(&plugins, "Comp")]));
    assert_eq!(Counts::of(&plugins).owned, 1);
}

#[test]
fn owned_first_lists_the_marked_plug_ins_above_the_rest_each_in_its_sort() {
    let mut plugins = view();
    plugins.found.push(plugin("Amp", "Alpha", "effect", "vst3", true));
    for p in plugins.found.iter_mut().filter(|p| p.name == "Keys" || p.name == "Verb 10") {
        p.owned = true;
    }
    let mut state = ManagerState { sort: (1, false), owned_first: true, ..ManagerState::default() };
    assert_eq!(names(&plugins, &state), ["Keys", "Verb 10", "Amp", "Broken.vst3", "Old.dll", "Verb 9"]);
    state.sort = (1, true);
    assert_eq!(
        names(&plugins, &state),
        ["Verb 10", "Keys", "Verb 9", "Old.dll", "Broken.vst3", "Amp"],
        "descending too: the owned stay on top"
    );
    state.owned_first = false;
    assert_eq!(names(&plugins, &state)[0], "Verb 10", "off: the plain sort");
}

#[test]
fn the_panel_shows_only_a_row_that_is_picked() {
    let order: Vec<String> = ["a", "b", "c"].map(String::from).to_vec();
    let mut state = ManagerState::default();
    state.pick("a", false, false, &order);
    state.pick("b", true, false, &order);
    assert_eq!(state.shown_row(), Some("b"));
    state.pick("b", true, false, &order);
    assert_eq!(state.picked, ["a"]);
    assert_eq!(state.shown_row(), Some("a"), "Ctrl took b out: the panel shows a, not b");
    state.pick("c", false, true, &order);
    assert_eq!(state.picked, ["b", "c"], "Shift still runs from the row clicked last");
    state.picked.clear();
    assert_eq!(state.shown_row(), None, "nothing picked, nothing shown");
}

#[test]
fn picks_of_rows_a_rescan_took_away_are_let_go() {
    let mut state = ManagerState {
        picked: vec!["a".into(), "gone".into()],
        anchor: Some("gone".into()),
        ..ManagerState::default()
    };
    let keys: std::collections::HashSet<&str> = ["a", "b"].into_iter().collect();
    state.keep_picks_of(&keys);
    assert_eq!(state.picked, ["a"]);
    assert_eq!(state.anchor.as_deref(), Some("a"));
}

#[test]
fn the_shelves_count_what_the_other_filters_leave() {
    let plugins = view();
    let all = all_lines(&plugins);
    let state = ManagerState { vendor: Some("Alpha".into()), ..ManagerState::default() };
    let counts = Counts::shown(&all, &plugins, &state);
    assert_eq!((counts.plugins, counts.enabled, counts.disabled), (2, 1, 1), "Alpha's two plug-ins");
    assert_eq!(counts.attention(), 0, "a vendor leaves the files out, so Needs attention says 0");
    let searched = ManagerState { search: "x86".into(), ..ManagerState::default() };
    assert_eq!(Counts::shown(&all, &plugins, &searched).incompatible, 1);
}

/// The sidebar keeps its layout while filters hide every file that needs attention, so the next
/// click lands where it was aimed (#1496); without such a file the two lines are left out.
#[test]
fn the_sidebar_keeps_its_place_when_filters_hide_the_files_that_need_attention() {
    use egui_kittest::{Harness, kittest::Queryable};
    let open = |plugins: PluginsView, height: f32| {
        // Steps enough for a turn of the wheel to come to rest.
        let mut harness = Harness::builder()
            .allow_missing_glyphs()
            .with_size(egui::vec2(1600.0, height))
            .with_max_steps(20)
            .build_ui_state(
                |ui, plugins: &mut PluginsView| {
                    crate::kit::theme::install(ui.ctx());
                    let area = ui.max_rect();
                    show(ui, area, plugins);
                },
                plugins,
            );
        harness.run();
        harness
    };
    // In a short window too: the two buttons at the bottom stay in reach.
    for height in [800.0, 632.0] {
        let mut harness = open(view(), height);
        let bottom = |h: &Harness<'_, PluginsView>| {
            ["Scan locations: the folders scans look in", "Reset filters"].map(|name| h.get_by_label(name).rect())
        };
        let buttons = bottom(&harness);
        let before = harness.get_by_label("Show All types").rect();
        harness.get_by_label("Show Instruments").click();
        harness.run();
        assert_eq!(harness.get_by_label("Show All types").rect(), before, "{height}: nothing below moves");
        assert_eq!(bottom(&harness), buttons, "{height}: nor do the buttons");
        assert!(harness.query_by_label("Show Failed (0)").is_some());
        harness.get_by_label("Reset filters").click();
        harness.run();
        assert!(harness.query_by_label("Show Failed (1)").is_some(), "{height}: every row is back");
    }
    // Where the lines have no room, they scroll above the buttons and never lie over them.
    let mut harness = open(view(), 420.0);
    let scan = harness.get_by_label("Scan locations: the folders scans look in").rect();
    let vendor = |h: &Harness<'_, PluginsView>| h.query_by_label("Vendor: All vendors").map(|v| v.rect());
    assert!(vendor(&harness).is_none_or(|v| v.top() >= scan.top() - 8.0), "the last line has no room yet");
    harness.hover_at(harness.get_by_label("Show Plug-ins (3)").rect().center());
    harness.run();
    harness.input_mut().events.push(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(0.0, -2000.0),
        modifiers: egui::Modifiers::NONE,
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
    });
    harness.run();
    let vendor = vendor(&harness).expect("the wheel brings the last line into view");
    assert!(vendor.bottom() <= scan.top(), "above the buttons: {vendor:?} {scan:?}");
    let mut harness = open(view(), 800.0);
    let before = harness.get_by_label("Show All types").rect();
    harness.get_by_label("Show Instruments").click();
    harness.run();
    assert_eq!(harness.get_by_label("Show All types").rect(), before, "nothing below moves");
    assert!(harness.query_by_label("Show Failed (0)").is_some());
    assert!(harness.query_by_label("Show Other processor (0)").is_some());
    let clean = open(PluginsView { failed: Vec::new(), incompatible: Vec::new(), ..view() }, 800.0);
    assert!(clean.query_by_label("Show Failed (0)").is_none(), "no such file: no line");
}

/// A row's menu chooses how the plug-ins' instances share host processes (`plugin.setHosting`):
/// the choice every picked one has is ticked; an ARA plug-in cannot have a process of its own.
#[test]
fn the_process_choice_ticks_what_every_picked_plug_in_has() {
    let mut plugins = view();
    plugins.found[2].ara = true;
    plugins.found[1].hosting = "instance".into();
    let spec = |i: usize| plugins.found[i].spec.clone();
    let (specs, choices) = hosting_choices(&[spec(0)], &plugins);
    assert_eq!(specs, [spec(0)]);
    assert_eq!(choices, [("binary", true, true), ("vendor", false, true), ("instance", false, true)]);
    // Two that differ: none ticked.
    let (_, choices) = hosting_choices(&[spec(0), spec(1)], &plugins);
    assert!(choices.iter().all(|c| !c.1));
    // An ARA plug-in among them: no process of its own.
    let (_, choices) = hosting_choices(&[spec(0), spec(2)], &plugins);
    assert_eq!(choices[2], ("instance", false, false));
    // A file row, no plug-in: no choice.
    assert!(hosting_choices(&["file:/vst3/Broken.vst3".into()], &plugins).0.is_empty());
    assert_eq!(hosting_label("instance"), "A process of its own for each");
}

#[test]
fn the_audio_unit_format_filter_keeps_only_audio_units() {
    let mut plugins = view();
    plugins.found.push(plugin("Lowpass", "Apple", "effect", "au", true));
    let mut state = ManagerState { sort: (1, false), ..ManagerState::default() };
    state.formats = vec!["au".into()];
    assert_eq!(names(&plugins, &state), ["Lowpass"]);
    state.formats.push("clap".into());
    assert_eq!(names(&plugins, &state), ["Keys", "Lowpass"]);
}

#[test]
fn an_audio_units_registered_component_is_not_read_as_a_vst2_file() {
    assert_eq!(file_format("au:aufx/lpas/appl"), "au");
    assert_eq!(file_format("au3:aufx/tsu3/Suhn"), "au");
}

#[test]
fn ara_filter_keeps_disabled_editors_available_to_switch_back_on() {
    let mut plugins = view();
    let mut editor = plugin("Tune", "Pitch", "effect", "vst3", true);
    editor.ara = true;
    plugins.found.push(editor.clone());
    let state = ManagerState { formats: vec!["ara".into()], ..ManagerState::default() };
    assert_eq!(names(&plugins, &state), ["Tune"]);
    editor.ara = false;
    editor.ara_disabled = true;
    *plugins.found.last_mut().unwrap() = editor;
    assert_eq!(names(&plugins, &state), ["Tune"]);
}

#[test]
fn scan_progress_only_shows_a_fraction_for_known_work() {
    let progress = suhina_plugins::scan::ScanProgress::default();
    assert_eq!(scan_label(&progress.snapshot()).1, None);
    progress.begin(0);
    assert_eq!(scan_label(&progress.snapshot()).1, None);
    progress.begin(4);
    progress.finished(std::path::Path::new("delay.clap"), true);
    assert_eq!(scan_label(&progress.snapshot()), ("Scanning  1 / 4 files".into(), Some(0.25)));
}
