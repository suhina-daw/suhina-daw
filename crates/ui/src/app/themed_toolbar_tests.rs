// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use egui_kittest::{Harness, kittest::Queryable};

#[test]
fn responsive_theme_survives_live_reload_and_resize() {
    std::thread::Builder::new()
        .name("native-window-stack".into())
        .stack_size(1024 * 1024)
        .spawn(|| {
            let css = include_str!("../../tests/fixtures/responsive-theme.css");
            let ctx = egui::Context::default();
            let mut app = App::new();
            app.set_session(suhina_session::Session::new(crate::demo::demo_project()), &[]);
            app.open_project(
                suhina_session::Session::new(crate::demo::demo_project()),
                &[],
                crate::app::OpenAs::NewTab,
            );
            app.shown = View::Arrangement;
            app.detail_open = true;
            app.set_browser_open(false);
            let mut theme = theme::Theme::default();
            theme.skin.css = Some(std::sync::Arc::from(css));
            app.set_themes(&ctx, vec![crate::settings::themes::ThemeEntry { id: "responsive".into(), theme }], None);
            app.use_theme(&ctx, "responsive");
            theme::install(&ctx);
            for (browser_index, browser) in [false, true].into_iter().enumerate() {
                app.set_browser_open(browser);
                App::set_animations(&ctx, !browser);
                for (sample, size) in [
                    Vec2::new(1138.0, 1032.0),
                    Vec2::new(1000.0, 1032.0),
                    Vec2::new(820.0, 1032.0),
                    Vec2::new(800.0, 700.0),
                    Vec2::splat(1.0),
                    Vec2::ZERO,
                    Vec2::new(1138.0, 1032.0),
                ]
                .into_iter()
                .cycle()
                .take(35)
                .enumerate()
                {
                    if sample == 0 || sample == 2 {
                        let mut replacement = theme::Theme::default();
                        replacement.skin.css = Some(std::sync::Arc::from(if sample == 0 {
                            "window { background-color:#0A1120; }"
                        } else {
                            css
                        }));
                        app.put_theme(
                            &ctx,
                            crate::settings::themes::ThemeEntry { id: "responsive".into(), theme: replacement },
                        );
                    }
                    ctx.run_ui(
                        egui::RawInput {
                            screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, size)),
                            time: Some((browser_index * 35 + sample) as f64 * 0.025),
                            events: vec![egui::Event::PointerMoved(egui::pos2(
                                if sample % 2 == 0 { 532.0 } else { 560.0 },
                                69.0,
                            ))],
                            ..Default::default()
                        },
                        |ui| app.ui(ui),
                    )
                    .textures_delta
                    .clear();
                }
            }
        })
        .unwrap()
        .join()
        .unwrap();
}

struct Fixture {
    app: App,
    grid: TrackGrid,
    actions: Vec<Action>,
}

fn native_bar() -> Harness<'static, Fixture> {
    let fixture =
        Fixture { app: App::new(), grid: TrackGrid::build(&crate::demo::demo_project(), None), actions: Vec::new() };
    let mut harness = Harness::builder().allow_missing_glyphs().with_size((1920.0, 240.0)).build_ui_state(
        |ui, fixture: &mut Fixture| {
            let skin = fixture.app.themes.get(&fixture.app.settings.theme).map(|t| t.skin.clone()).unwrap_or_default();
            skin::configure(&skin);
            let _frame = crate::kit::native_css::frame(ui);
            let rect = Rect::from_min_size(ui.max_rect().min, Vec2::new(ui.available_width(), 56.0));
            ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
                let bar = crate::kit::element::TOOLBAR.enter();
                let inside = ui.max_rect();
                fixture.app.control_bar(
                    ui,
                    &bar,
                    inside,
                    Some(&fixture.grid),
                    Some(10),
                    Some(1024),
                    &mut fixture.actions,
                );
            });
        },
        fixture,
    );
    theme::install(&harness.ctx);
    harness.run();
    harness
}

/// The control bar over two open projects: the first with D minor as its default scale, the
/// second with F# blues, the second active. The grid follows the active project each frame.
fn scale_bar() -> Harness<'static, (App, Vec<Action>, suhina_session::ProjectId, suhina_session::ProjectId)> {
    scale_bar_with(6, suhina_engine::model::ScaleMode::Blues)
}

fn scale_bar_with(
    root: u8,
    mode: suhina_engine::model::ScaleMode,
) -> Harness<'static, (App, Vec<Action>, suhina_session::ProjectId, suhina_session::ProjectId)> {
    let mut app = App::new();
    let mut first = crate::demo::demo_project();
    first.default_scale = suhina_engine::model::Scale::new(2, suhina_engine::model::ScaleMode::Minor);
    app.set_session(Session::new(first), &[]);
    let first = app.projects().active().expect("the first project is open");
    let mut second = crate::demo::demo_project();
    second.default_scale = suhina_engine::model::Scale::new(root, mode);
    let second =
        app.open_project(Session::new(second), &[], crate::app::OpenAs::NewTab).expect("the second project opens");
    let mut harness = Harness::builder().allow_missing_glyphs().with_size((1920.0, 240.0)).build_ui_state(
        |ui, (app, actions, _, _): &mut (App, Vec<Action>, suhina_session::ProjectId, suhina_session::ProjectId)| {
            let skin = app.themes.get(&app.settings.theme).map(|t| t.skin.clone()).unwrap_or_default();
            skin::configure(&skin);
            let _frame = crate::kit::native_css::frame(ui);
            let rect = Rect::from_min_size(ui.max_rect().min, Vec2::new(ui.available_width(), 56.0));
            ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
                let bar = crate::kit::element::TOOLBAR.enter();
                let inside = ui.max_rect();
                let grid = app.session().map(|s| TrackGrid::build(s.project(), None));
                app.control_bar(ui, &bar, inside, grid.as_ref(), None, None, actions);
            });
        },
        (app, Vec::new(), first, second),
    );
    theme::install(&harness.ctx);
    harness.run();
    harness
}

/// The project scale field reads the active tab's project and sends its own
/// `project.setDefaultScale`, so each tab keeps and sets its own default.
#[test]
fn the_project_scale_field_follows_the_active_tab_and_sets_its_own_default() {
    let mut harness = scale_bar();
    assert!(harness.query_by_label("Project scale: F# blues").is_some(), "the second tab's default");
    // Pick D as the root: the mode, blues, stays.
    harness.get_by_label("Project scale: F# blues").click();
    harness.run();
    harness.get_by_label("Root: F#").click();
    harness.run();
    harness.get_by_label("D").click();
    harness.run();
    let set = harness.state().1.last().cloned().expect("the root pick ran a command");
    assert_eq!(set.id, "project.setDefaultScale");
    assert_eq!(set.params, json!({ "root": "D", "mode": "blues" }));
    // Clear the second tab's default.
    harness.get_by_label("Project scale: F# blues").click();
    harness.run();
    harness.get_by_label("No scale").click();
    harness.run();
    let cleared = harness.state().1.last().cloned().expect("No scale ran a command");
    assert_eq!(cleared.id, "project.setDefaultScale");
    assert_eq!(cleared.params, json!({ "off": true }));
    // The first tab has its own default and is untouched.
    let first = harness.state().2;
    harness.state_mut().0.projects_mut().switch(first).unwrap();
    harness.run();
    assert!(harness.query_by_label("Project scale: D minor").is_some());
    assert!(harness.query_by_label("Project scale: F# blues").is_none());
}

/// The project scale field names a flat root as Settings' Note names says, as its Root submenu
/// does; it must not show the sharp name for the same pitch class.
#[test]
fn the_project_scale_field_names_flat_roots_as_settings_says() {
    use crate::settings::NoteSpelling;
    crate::detail::piano_roll::set_note_spelling(NoteSpelling::Flats);
    let mut harness = scale_bar();
    assert!(harness.query_by_label("Project scale: Gb blues").is_some());
    harness.get_by_label("Project scale: Gb blues").click();
    harness.run();
    assert!(harness.query_by_label("Root: Gb").is_some());
    crate::detail::piano_roll::set_note_spelling(NoteSpelling::Sharps);
}

/// The project scale field is as wide as the widest scale label, so no mode is cut even for
/// the widest sharp root.
#[test]
fn the_project_scale_field_fits_its_widest_scale() {
    let harness = scale_bar_with(1, suhina_engine::model::ScaleMode::MinorPentatonic);
    let field = harness.get_by_label("Project scale: C# minor pentatonic").rect();
    let galley = harness
        .output()
        .shapes
        .iter()
        .find_map(|shape| match &shape.shape {
            egui::Shape::Text(text) if field.contains(text.visual_bounding_rect().center()) => Some(&text.galley),
            _ => None,
        })
        .expect("the field draws its scale");
    assert_eq!(galley.text(), "C# minor pentatonic");
    assert!(!galley.elided, "the widest scale's mode must not be cut");
}

fn start_edit(harness: &mut Harness<'static, Fixture>) {
    let skin =
        harness.state().app.themes.get(&harness.state().app.settings.theme).map(|t| t.skin.clone()).unwrap_or_default();
    let theme_id = harness.state().app.settings.theme.clone();
    harness.ctx.data_mut(|d| d.insert_temp(edit_id(), EditDraft { theme_id, original: skin.clone(), skin }));
    harness.run();
}

#[test]
fn native_toolbar_css_styles_modules_and_buttons_without_reflow_or_sibling_leaks() {
    let mut harness = native_bar();
    let play = harness.get_by_label("Play").rect();
    let tempo = harness.get_by_label("Tempo").rect();
    harness.state_mut().app.use_test_skin(skin::Skin {
            css:Some(std::sync::Arc::from("#tempo {color:rgb(12 34 56);font-size:18px;} #transport > #control-play {image:none;color:rgb(120 40 180);background:linear-gradient(90deg,red,blue);border-radius:7px;}")),
            ..Default::default()
        });
    harness.run();
    assert_eq!(harness.get_by_label("Play").rect(), play);
    assert_eq!(harness.get_by_label("Tempo").rect(), tempo);
    let tempo_text = format!("{:.3}", harness.state().grid.tempo_bpm);
    let position_text = harness.state().grid.position();
    let text = |label: &str| {
        harness
            .output()
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.text() == label => Some(&text.galley.job.sections[0].format),
                _ => None,
            })
            .unwrap()
    };
    assert_eq!(text(&tempo_text).color, egui::Color32::from_rgb(12, 34, 56));
    assert_eq!(text(&tempo_text).font_id.size, 18.0);
    assert_eq!(text(&position_text).font_id.size, theme::TEXT, "font must not leak into the next module");
    // `image: none` and `background`, which sets the color too (transparent): the gradient is the
    // button's only fill, with no artwork under it.
    assert!(!harness.output().shapes.iter().any(|shape| matches!(&shape.shape,
            egui::Shape::Rect(rect) if rect.rect == play && rect.brush.is_some())));
    // On whole pixels, as egui puts the button's border.
    let face = egui::emath::GuiRounding::round_to_pixels(play, harness.ctx.pixels_per_point());
    assert!(
        harness.output().shapes.iter().any(|shape| matches!(&shape.shape,
            egui::Shape::Mesh(mesh) if mesh.calc_bounds() == face && mesh.vertices.len() > 4)),
        "gradient must remain visible above the button's surface"
    );
    harness.get_by_label("Play").click();
    harness.run();
    assert!(harness.state().actions.iter().any(|action| action.id == "transport.play"));
    skin::configure(&skin::Skin::default());
}

#[test]
fn dark_gloss_example_keeps_native_layout_and_transport_commands() {
    assert!(crate::kit::native_css::inspect(include_str!("../../tests/fixtures/dark-gloss.css")).unwrap().is_empty());
    let mut harness = native_bar();
    let play = harness.get_by_label("Play").rect();
    let tempo = harness.get_by_label("Tempo").rect();
    harness.state_mut().app.use_test_skin(skin::Skin {
        css: Some(std::sync::Arc::from(include_str!("../../tests/fixtures/dark-gloss.css"))),
        ..Default::default()
    });
    harness.run();
    assert_eq!(play, harness.get_by_label("Play").rect());
    assert_eq!(tempo, harness.get_by_label("Tempo").rect());
    harness.get_by_label("Play").click();
    harness.run();
    assert!(harness.state().actions.iter().any(|action| action.id == "transport.play"));
    skin::configure(&skin::Skin::default());
}

#[test]
fn editing_keeps_real_controls_and_done_without_changes_preserves_native_layout() {
    let mut harness = native_bar();
    let play = harness.get_by_label("Play").rect();
    let tempo = harness.get_by_label("Tempo").rect();
    let theme_id = harness.state().app.settings.theme.clone();
    start_edit(&mut harness);
    assert_eq!(play, harness.get_by_label("Play").rect());
    assert_eq!(tempo, harness.get_by_label("Tempo").rect());
    harness.get_by_label("Move toolbar transport").click();
    harness.run();
    assert!(harness.state().actions.is_empty(), "editing must not play audio");
    harness.get_by_label("Done").click();
    harness.run();
    assert_eq!(harness.state().app.settings.theme, theme_id);
    assert_eq!(play, harness.get_by_label("Play").rect());
    assert_eq!(tempo, harness.get_by_label("Tempo").rect());
    assert!(harness.state().app.themes.get(&theme_id).unwrap().skin.toolbar.is_none());
    skin::configure(&skin::Skin::default());
}

#[test]
fn edit_overlay_preserves_css_grid_geometry_without_writing_a_layout() {
    let mut harness = native_bar();
    harness.state_mut().app.use_test_skin(skin::Skin {
            css: Some(std::sync::Arc::from("toolbar {display:grid;grid-template-columns:100px 120px 90px;gap:8px;} #tempo {grid-column:1;grid-row:1;} #transport {grid-column:2;grid-row:1;} #position {grid-column:3;grid-row:1;} #browser,#signature,#grid,#count-in,#metronome,#mapping,#performance,#views,#agents {display:none;}")),
            ..Default::default()
        });
    harness.run();
    let play = harness.get_by_label("Play").rect();
    let tempo = harness.get_by_label("Tempo").rect();
    let theme_id = harness.state().app.settings.theme.clone();
    start_edit(&mut harness);
    assert_eq!(play, harness.get_by_label("Play").rect());
    assert_eq!(tempo, harness.get_by_label("Tempo").rect());
    harness.get_by_label("Done").click();
    harness.run();
    assert_eq!(play, harness.get_by_label("Play").rect());
    assert_eq!(harness.state().app.settings.theme, theme_id);
    assert!(harness.state().app.themes.get(&theme_id).unwrap().skin.toolbar.is_none());
    skin::configure(&skin::Skin::default());
}

#[test]
fn dragging_real_transport_snaps_and_saves_only_on_done_and_cancel_discards() {
    let mut harness = native_bar();
    let original = harness.get_by_label("Play").rect();
    start_edit(&mut harness);
    let from = harness.get_by_label("Move toolbar transport").rect().center();
    harness.hover_at(from);
    harness.step();
    harness.drag_at(from);
    harness.step();
    let to = from + Vec2::new(53.0, 0.0);
    harness.hover_at(to);
    harness.step();
    harness.drop_at(to);
    harness.run();
    let moved = harness.get_by_label("Play").rect();
    let bar_left = 8.0; // egui-kittest's default central-panel margin.
    assert!((moved.left() - original.left()).abs() > 40.0);
    assert!(((moved.left() - bar_left) / 8.0).fract().abs() < 0.001);
    assert!(harness.state().actions.is_empty());
    harness.get_by_label("Done").click();
    harness.run();
    assert_eq!(harness.get_by_label("Play").rect(), moved);
    let saved = harness.state().app.themes.get(&harness.state().app.settings.theme).unwrap().skin.clone();
    assert!(saved.toolbar.is_none(), "moving native modules must preserve native layout");
    assert!(saved.toolbar_offsets.contains_key("transport"));
    harness.set_size(Vec2::new(1600.0, 240.0));
    harness.run();
    assert!(
        (harness.get_by_label("Play").rect().left() - (moved.left() - 160.0)).abs() < 0.01,
        "transport keeps its center anchor when the window narrows"
    );
    harness.set_size(Vec2::new(1920.0, 240.0));
    harness.run();
    start_edit(&mut harness);
    harness.get_by_label("Reset positions").click();
    harness.run();
    assert_eq!(harness.get_by_label("Play").rect(), original);
    harness.get_by_label("Cancel").click();
    harness.run();
    assert_eq!(harness.get_by_label("Play").rect(), moved);
    harness.get_by_label("Play").click();
    harness.run();
    assert!(harness.state().actions.iter().any(|a| a.id == "transport.play"));
    skin::configure(&skin::Skin::default());
}

#[test]
fn css_toolbar_targets_keep_native_commands_with_svg_artwork() {
    let mut app = App::new();
    let layout = skin::Toolbar {
        hidden: skin::MODULES
            .iter()
            .filter(|id| !["tempo", "transport", "mapping"].contains(id))
            .map(|id| (*id).into())
            .collect(),
        ..Default::default()
    };
    app.use_test_skin(skin::Skin { assets:skin::example_assets(),toolbar:Some(layout),css:Some(std::sync::Arc::from("toolbar { display:grid; grid-template-columns:80px 120px; gap:8px; } #tempo { grid-column:1; grid-row:1; width:auto; } #transport { grid-column:2; width:auto; } #mapping { display:none; }")),..Default::default() });
    let fixture = Fixture { app, grid: TrackGrid::build(&crate::demo::demo_project(), None), actions: Vec::new() };
    let mut harness = Harness::builder().allow_missing_glyphs().with_size((640.0, 56.0)).build_ui_state(
        |ui, fixture: &mut Fixture| {
            let skin =
                fixture.app.themes.get(&fixture.app.settings.theme).map(|theme| theme.skin.clone()).unwrap_or_default();
            skin::configure(&skin);
            let _frame = crate::kit::native_css::frame(ui);
            let bar = crate::kit::element::TOOLBAR.enter();
            let inside = ui.max_rect();
            fixture.app.control_bar(ui, &bar, inside, Some(&fixture.grid), None, None, &mut fixture.actions);
        },
        fixture,
    );
    theme::install(&harness.ctx);
    harness.run();
    let tempo = harness.get_by_label("Tempo").rect();
    let play = harness.get_by_label("Play").rect();
    assert!(play.left() > tempo.right());
    assert!(harness.query_by_label("Map keys to slots and scenes").is_none());
    harness.get_by_label("Play").click();
    harness.run();
    assert!(harness.state().actions.contains(&Action::new("transport.play", json!({}))));
    harness.state_mut().actions.clear();
    harness.get_by_label("Stop").click();
    harness.run();
    assert!(harness.state().actions.iter().any(|action| action.id == "transport.stop"));
    skin::configure(&skin::Skin::default());
}

#[test]
fn toolbar_module_backgrounds_follow_the_sheet() {
    let mut harness = native_bar();
    let tempo = harness.get_by_label("Tempo").rect();
    harness.state_mut().app.use_test_skin(skin::Skin {
        css: Some(std::sync::Arc::from(":root { --well: #102030; } #tempo, #position { background-color: var(--well); } #performance { background-color: transparent; }")),
        ..Default::default()
    });
    harness.run();
    let fills: Vec<_> = harness
        .output()
        .shapes
        .iter()
        .filter_map(|shape| match &shape.shape {
            egui::Shape::Rect(rect) if rect.rect.intersects(tempo) => Some((rect.rect, rect.fill)),
            _ => None,
        })
        .collect();
    skin::configure(&skin::Skin::default());
    assert!(fills.iter().any(|(_, fill)| *fill == egui::Color32::from_rgb(0x10, 0x20, 0x30)), "{fills:?}");
}

/// The toolbar's modules lie in one CSS row (#1372): a theme's padding and gap move them, and
/// `display: none` takes a module away with its input.
#[test]
fn a_theme_s_padding_gap_and_display_move_and_hide_the_modules() {
    let mut harness = native_bar();
    let tempo = harness.get_by_label("Tempo").rect();
    let css = |css: &str| skin::Skin { css: Some(std::sync::Arc::from(css)), ..Default::default() };
    harness.state_mut().app.use_test_skin(css("toolbar { padding: 0 20px; }"));
    harness.run();
    assert_eq!(harness.get_by_label("Tempo").rect().left(), tempo.left() + 14.0, "20 points of padding, not 6");
    harness.state_mut().app.use_test_skin(css("toolbar-module[kind=\"browser\"] { margin-right: 10px; }"));
    harness.run();
    assert_eq!(harness.get_by_label("Tempo").rect().left(), tempo.left() + 12.0);
    let play = harness.get_by_label("Play").rect();
    harness.state_mut().app.use_test_skin(css("group[kind=\"toolbar-start\"] { gap: 16px; }"));
    harness.run();
    assert_eq!(harness.get_by_label("Tempo").rect().left(), tempo.left() + 10.0, "the gap was 6 points");
    assert_eq!(harness.get_by_label("Play").rect(), play, "the middle stays in the middle");
    harness.state_mut().app.use_test_skin(css("#tempo { display: none; }"));
    harness.run();
    assert!(harness.query_by_label("Tempo").is_none(), "a hidden module has no input");
    skin::configure(&skin::Skin::default());
}

/// The default toolbar keeps the transport in the middle of the bar, however wide its two sides
/// are, and gives way at its end first as the window narrows.
#[test]
fn the_transport_stays_in_the_middle_and_a_narrow_toolbar_gives_way() {
    let mut harness = native_bar();
    let middle = |harness: &Harness<'static, Fixture>| {
        let play = harness.get_by_label("Play").rect();
        let bar = harness.ctx.content_rect().shrink(8.0);
        (play.left() + TRANSPORT_AND_POSITION / 2.0 - bar.center().x).abs()
    };
    assert!(middle(&harness) < 0.5, "{}", middle(&harness));
    assert!(harness.query_by_label("RAM usage 0 MB").is_some());
    harness.set_size(Vec2::new(1100.0, 240.0));
    harness.run();
    assert!(middle(&harness) < 0.5, "{}", middle(&harness));
    harness.set_size(Vec2::new(480.0, 240.0));
    harness.run();
    assert!(harness.query_by_label("CPU load 1.0%").is_none(), "the CPU gives way");
    assert!(harness.get_by_label("Play").rect().left() > harness.get_by_label("Tempo").rect().right());
    skin::configure(&skin::Skin::default());
}

/// The transport lays out play, stop and record in CSS (#1453): a gap moves stop and record, a
/// hidden stop is neither drawn nor clicked and record closes up.
#[test]
fn the_transport_lays_its_buttons_out_from_the_sheet() {
    let mut harness = native_bar();
    let (play, stop) = (harness.get_by_label("Play").rect(), harness.get_by_label("Stop").rect());
    assert_eq!(stop.left() - play.right(), 1.0, "a point apart");
    let css = |css: &str| skin::Skin { css: Some(std::sync::Arc::from(css)), ..Default::default() };
    harness.state_mut().app.use_test_skin(css("toolbar-module#transport { gap: 5px; }"));
    harness.run();
    let (play, stop) = (harness.get_by_label("Play").rect(), harness.get_by_label("Stop").rect());
    assert_eq!(stop.left() - play.right(), 5.0);
    harness.state_mut().app.use_test_skin(css("#transport > #control-stop { display: none; }"));
    harness.run();
    assert!(harness.query_by_label("Stop").is_none());
    assert!(harness.query_by_label("Play").is_some());
    skin::configure(&skin::Skin::default());
}

/// The transport, a gap and the position: the toolbar's middle.
const TRANSPORT_AND_POSITION: f32 = 28.0 * 3.0 + 2.0 + 6.0 + 64.0;

/// A module's padding moves what it holds: the transport's left padding moves Play, without
/// changing the room the buttons take between them.
#[test]
fn a_module_s_contents_lie_in_its_content_box() {
    let mut harness = native_bar();
    let play = harness.get_by_label("Play").rect();
    let stop = harness.get_by_label("Stop").rect();
    let css = |css: &str| skin::Skin { css: Some(std::sync::Arc::from(css)), ..Default::default() };
    harness.state_mut().app.use_test_skin(css("#transport { padding-left: 20px; }"));
    harness.run();
    let (padded, padded_stop) = (harness.get_by_label("Play").rect(), harness.get_by_label("Stop").rect());
    // The module grows by 20 points and stays centered: its left edge moves 10 back, Play 20 on.
    assert_eq!(padded.left(), play.left() + 10.0);
    assert_eq!(padded_stop.left() - padded.left(), stop.left() - play.left());
    skin::configure(&skin::Skin::default());
}

/// A module that hides its overflow takes no input past its padding box: with `#transport`
/// 28 points wide, only Play remains, and a click where Stop was runs nothing.
#[test]
fn a_module_that_hides_its_overflow_takes_no_input_past_it() {
    let mut harness = native_bar();
    let css = |css: &str| skin::Skin { css: Some(std::sync::Arc::from(css)), ..Default::default() };
    let click_second_button = |harness: &mut Harness<'static, Fixture>| {
        let play = harness.get_by_label("Play").rect();
        harness.state_mut().actions.clear();
        let pos = egui::pos2(play.left() + 29.0 + 14.0, play.center().y);
        harness.hover_at(pos);
        harness.run();
        for pressed in [true, false] {
            harness.event(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
            harness.run();
        }
        harness.state().actions.len()
    };
    harness.state_mut().app.use_test_skin(css("#transport { width: 28px; }"));
    harness.run();
    assert!(click_second_button(&mut harness) > 0, "unclipped, the second button takes the click");
    harness.state_mut().app.use_test_skin(css("#transport { width: 28px; overflow: hidden; }"));
    harness.run();
    assert_eq!(click_second_button(&mut harness), 0);
    skin::configure(&skin::Skin::default());
}

/// A tempo drag whose field is hidden by a rule is dropped once the pointer is up, so the stale
/// preview does not come back when the field does.
#[test]
fn a_tempo_drag_is_dropped_when_its_field_goes_away() {
    let mut harness = native_bar();
    harness.state_mut().app.tempo_drag = Some(133.0);
    harness.state_mut().app.tempo_grab = Some((1.0, 120.0));
    harness.state_mut().app.tempo_sent = Some(1.0);
    let hidden = skin::Skin { css: Some(std::sync::Arc::from("#tempo { display: none; }")), ..Default::default() };
    harness.state_mut().app.use_test_skin(hidden);
    harness.run();
    let app = &harness.state().app;
    assert_eq!((app.tempo_drag, app.tempo_grab, app.tempo_sent), (None, None, None));
    skin::configure(&skin::Skin::default());
}

/// The view switch's underline is painted inside the group that holds the switch: a group that
/// hides its overflow cuts it as it cuts the names.
#[test]
fn the_view_underline_is_cut_with_its_group() {
    let mut harness = native_bar();
    let css = |css: &str| skin::Skin { css: Some(std::sync::Arc::from(css)), ..Default::default() };
    // The clip of the one-point-high line under the shown view's name.
    let clip_of_underline = |harness: &Harness<'static, Fixture>| {
        harness.output().shapes.iter().find_map(|shape| match &shape.shape {
            egui::Shape::Rect(rect) if rect.rect.height() == 1.0 && rect.fill.a() > 0 && rect.rect.width() > 20.0 => {
                Some(shape.clip_rect)
            }
            _ => None,
        })
    };
    let plain = clip_of_underline(&harness).map(|clip| clip.width());
    harness.state_mut().app.use_test_skin(css("#toolbar-end { overflow: hidden; max-width: 40px; }"));
    harness.run();
    let cut = clip_of_underline(&harness).map(|clip| clip.width());
    skin::configure(&skin::Skin::default());
    assert!(plain.is_some_and(|width| width > 200.0), "{plain:?}");
    assert!(cut.is_some_and(|width| width < 60.0), "{cut:?}");
}
