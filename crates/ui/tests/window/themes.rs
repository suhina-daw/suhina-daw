// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Themes: style sheets, skins, layouts and theme packages in the window.

use super::mixer::gain_of;
use super::*;
use egui::Vec2;

#[test]
fn private_background_removes_the_opaque_workspace_backdrop_and_keeps_native_panels() {
    use suhina_ui::settings::themes::ThemeEntry;
    fn covers_workspace(shape: &egui::Shape, ink: egui::Color32) -> bool {
        match shape {
            egui::Shape::Vec(shapes) => shapes.iter().any(|shape| covers_workspace(shape, ink)),
            egui::Shape::Rect(rect) => {
                rect.fill == ink && rect.rect.width() > SIZE.0 * 0.9 && rect.rect.height() > SIZE.1 * 0.5
            }
            _ => false,
        }
    }
    let mut h = window(demo_app());
    let border = live("border");
    // The line between the bars and the views is a line in the gap, never a fill under the views
    // that a translucent one would show (#1233).
    assert!(!h.output().shapes.iter().any(|shape| covers_workspace(&shape.shape, border)));
    assert!(h.output().shapes.iter().any(|shape| matches!(&shape.shape,
        egui::Shape::Rect(rect) if rect.fill == border && rect.rect.width() > SIZE.0 * 0.9 && rect.rect.height() <= 1.0
    )));
    let before = h.state().session().unwrap().project().clone();
    let ctx = h.ctx.clone();
    let mut paper = theme::Theme { name: "Private paper".into(), ..Default::default() };
    paper.colors.insert("window-background".into(), egui::Color32::TRANSPARENT);
    paper.skin.background = Some("data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGNQ6nD5DwADrAHuJHH6EQAAAABJRU5ErkJggg==".into());
    paper.skin.background_opacity = 100;
    h.state_mut().put_theme(&ctx, ThemeEntry { id: "private-paper".into(), theme: paper });
    h.state_mut().use_theme(&ctx, "private-paper");
    for _ in 0..100 {
        h.step();
        if suhina_ui::kit::liquid::background_image(&ctx).is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    let image = suhina_ui::kit::liquid::background_image(&ctx).expect("background worker completed");
    assert!(h.output().shapes.iter().any(|shape| matches!(&shape.shape,
        egui::Shape::Mesh(mesh) if mesh.texture_id == image.id && mesh.calc_bounds().width() > SIZE.0 * 0.9
    )));
    assert!(
        !h.output().shapes.iter().any(|shape| covers_workspace(&shape.shape, border)),
        "separator ink must not conceal the image"
    );
    assert!(
        h.output().shapes.iter().any(|shape| matches!(&shape.shape,
            egui::Shape::Rect(rect) if rect.fill == live("panel-background") && rect.rect.height() > 10.0
        )),
        "native panel surfaces remain opaque"
    );
    assert_eq!(h.state().session().unwrap().project(), &before);
}

/// Every background blends (#1233): in a see-through theme, with the window's clearing host
/// installed, nothing in a settled launcher replaces the window's pixels, so no fill can erase the
/// column artwork under an empty slot.
#[test]
fn no_background_replaces_the_window_pixels_on_native_alpha_surfaces() {
    use std::sync::{Arc, Mutex};
    struct Replacement(Arc<Mutex<Vec<(egui::Rect, egui::Color32)>>>);
    impl suhina_ui::kit::surface::Provider for Replacement {
        fn shape(&self, rect: egui::Rect, radius: egui::CornerRadius, color: egui::Color32) -> egui::Shape {
            if let Ok(mut fills) = self.0.lock() {
                fills.push((rect, color));
            }
            egui::Shape::rect_filled(rect, radius, color)
        }
    }
    let mut h = window(demo_app());
    let ctx = h.ctx.clone();
    h.state_mut().use_theme(&ctx, "suhina-glass");
    let fills = Arc::new(Mutex::new(Vec::new()));
    suhina_ui::kit::surface::install(&ctx, Arc::new(Replacement(fills.clone())));
    for _ in 0..4 {
        fills.lock().unwrap().clear();
        h.step();
    }
    assert!(theme::see_through(), "a see-through theme");
    assert!(fills.lock().unwrap().is_empty(), "nothing replaces pixels: {:?}", fills.lock().unwrap());
    theme::use_colors(&ctx, &theme::Colors::new());
}

#[test]
fn sheet_menu_and_toolbar_paint_their_scoped_backgrounds_without_editing_the_project() {
    let mut h = window(demo_app());
    let before = h.state().session().unwrap().project().clone();
    let ctx = h.ctx.clone();
    h.state_mut().use_theme(&ctx, "suhina-sheet");
    for _ in 0..4 {
        h.step();
    }
    let mut previous_bottom: Option<f32> = None;
    fn find_bar(shape: &egui::Shape, ink: egui::Color32, height: f32) -> Option<egui::Rect> {
        match shape {
            egui::Shape::Vec(shapes) => shapes.iter().find_map(|shape| find_bar(shape, ink, height)),
            egui::Shape::Rect(rect)
                if rect.fill == ink
                    && rect.rect.width() >= SIZE.0 * 0.9
                    && (rect.rect.height() - height).abs() <= 1.0 =>
            {
                Some(rect.rect)
            }
            _ => None,
        }
    }
    for (ink, height) in [(live("accent"), theme::MENU_BAR), (live("panel-background"), theme::CONTROL_BAR)] {
        let bar = h
            .output()
            .shapes
            .iter()
            .find_map(|shape| find_bar(&shape.shape, ink, height))
            .unwrap_or_else(|| panic!("missing scoped bar background {ink:?}"));
        if let Some(bottom) = previous_bottom {
            assert!((bar.top() - bottom).abs() <= 1.0);
        }
        previous_bottom = Some(bar.bottom());
    }
    assert_eq!(h.state().session().unwrap().project(), &before);
}

/// Suhina Glass: the bars of the main window, a menu opened from a view and a dialog are glass at
/// full strength, and the views at half of it.
#[test]
fn glass_clears_the_views_of_the_main_window_half_as_far_as_its_bars_menus_and_dialogs() {
    let mut h = window(demo_app());
    let ctx = h.ctx.clone();
    h.state_mut().use_theme(&ctx, "suhina-glass");
    for _ in 0..4 {
        h.step();
    }
    let glass = live("panel-background");
    assert!(glass.a() < 255);
    fn fills(shape: &egui::Shape, found: &mut Vec<(egui::Rect, egui::Color32)>) {
        match shape {
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|shape| fills(shape, found)),
            egui::Shape::Rect(rect) => found.push((rect.rect, rect.fill)),
            _ => {}
        }
    }
    let shapes = |h: &Harness<'static, App>| {
        let mut found = Vec::new();
        h.output().shapes.iter().for_each(|shape| fills(&shape.shape, &mut found));
        found
    };
    let main = shapes(&h);
    let wide = SIZE.0 * 0.9;
    for (height, bar) in [(theme::CONTROL_BAR, "toolbar"), (theme::STATUS_BAR, "status bar")] {
        assert!(
            main.iter()
                .any(|(rect, fill)| *fill == glass && rect.width() >= wide && (rect.height() - height).abs() <= 1.0),
            "the {bar} is glass"
        );
    }
    // What ends up on top in the views lets through half as much: the browser, the launcher and
    // the empty detail, then the arrangement.
    let half = u8::MAX - (u8::MAX - glass.a()) / 2;
    let views_are_half = |found: &[(egui::Rect, egui::Color32)]| {
        for point in [egui::pos2(100.0, 400.0), egui::pos2(800.0, 300.0), egui::pos2(800.0, 800.0)] {
            let top = found.iter().rev().find(|(rect, fill)| rect.contains(point) && fill.a() > 0);
            assert!(top.is_some_and(|(_, fill)| fill.a().abs_diff(half) <= 1), "{half} at {point:?}: {top:?}");
        }
    };
    views_are_half(&main);
    h.get_by_label("Arrangement view").click();
    h.run_steps(4);
    views_are_half(&shapes(&h));
    h.get_by_label("Launcher view").click();
    h.run_steps(4);

    // A menu opened from a view.
    h.get_by_label("Launch Root on Bass (scene 1)").click_secondary();
    h.run_steps(4);
    let menu = shapes(&h);
    assert!(
        menu.iter()
            .any(|(rect, fill)| *fill == glass && rect.height() > theme::CONTROL_BAR + 2.0 && rect.height() < 800.0),
        "a menu from a view is glass"
    );
    h.key_press(egui::Key::Escape);
    h.run_steps(2);

    // A dialog: Settings.
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Comma);
    h.run_steps(4);
    let dialog = shapes(&h);
    assert!(
        dialog.iter().any(|(rect, fill)| fill.a() == glass.a() && rect.height() > 200.0 && rect.height() < 800.0),
        "a dialog is glass"
    );
    theme::use_colors(&ctx, &theme::Colors::new());
}

#[test]
fn blocks_artwork_covers_slot_columns_and_keeps_native_clip_launches() {
    use suhina_ui::kit::skin;
    let mut h = view();
    let (_, mut blocks) = theme::built_in_themes().into_iter().find(|(id, _)| *id == "suhina-blocks").unwrap();
    skin::configure(&blocks.skin);
    theme::use_colors(&h.ctx, &blocks.colors);
    h.run_steps(3);
    let slot = h.get_by_label("Launch Root on Bass (scene 1)").rect();
    // The artwork is a rectangle or a nine-slice (at most 16 corners), not the fan of a CSS
    // gradient the sheet gives the column.
    let has_body = |h: &Harness<'static, SessionHarness>| {
        h.output().shapes.iter().any(|shape| {
            matches!(&shape.shape,
                egui::Shape::Mesh(mesh) if mesh.vertices.len() <= 16
                    && mesh.calc_bounds().contains(slot.center())
                    && mesh.calc_bounds().height() > slot.height() * 3.0
            )
        })
    };
    assert!(has_body(&h), "color-keyed body artwork spans the slot column");
    assert_eq!(
        clicked(&mut h, "Launch Walk on Bass (scene 2)"),
        [Action::new("clip.launch", json!({"track":2,"scene":1}))]
    );
    let css = blocks.skin.css.as_deref().unwrap_or("").replace("track-artwork: on", "track-artwork: off");
    blocks.skin.css = Some(css.into());
    skin::configure(&blocks.skin);
    h.run_steps(3);
    assert!(!has_body(&h), "opting out restores native column fills");
    skin::configure(&skin::Skin::default());
    theme::use_colors(&h.ctx, &theme::Colors::new());
}

#[test]
fn a_session_fader_laid_out_lying_down_drags_across_and_keeps_the_native_command() {
    use suhina_ui::kit::skin;
    let mut harness = view();
    // The fader's row standing as a column, the fader 20 points tall: it lies across the strip.
    let css = "group#mixer-level { flex-direction: column; } #mixer-volume { height: 20px; }";
    skin::configure(&skin::Skin { css: Some(css.into()), ..Default::default() });
    harness.run_steps(3);
    let rect = harness.get_by_label("Drums volume").rect();
    assert!(rect.width() > rect.height());
    let start = rect.center();
    harness.hover_at(start);
    harness.drag_at(start);
    harness.run_steps(1);
    harness.hover_at(start - Vec2::new(24.0, 0.0));
    harness.run_steps(2);
    harness.drop_at(start - Vec2::new(24.0, 0.0));
    harness.run_steps(2);
    let changes: Vec<_> = harness.state().actions.iter().filter(|a| a.id == "track.setVolume").collect();
    assert!(!changes.is_empty());
    assert_eq!(changes.last().unwrap().params["tracks"], json!([1]));
    assert_eq!(changes.last().unwrap().params["db"], json!(-6.0));
    assert!(changes.last().unwrap().params["gesture"].is_string());
    skin::configure(&skin::Skin::default());
}

#[test]
fn a_strip_part_the_sheet_hides_is_neither_drawn_nor_clicked() {
    use suhina_ui::kit::skin;
    let mut harness = view();
    assert!(harness.query_by_label("Bass send to A Reverb").is_some());
    let solo = harness.get_by_label("Solo Bass").rect();
    let cue = harness.get_by_label_contains("Cue Bass").rect();
    skin::configure(&skin::Skin { css: Some("#mixer-sends { display: none; }".into()), ..Default::default() });
    harness.run_steps(3);
    assert!(harness.query_by_label("Bass send to A Reverb").is_none());
    skin::configure(&skin::Skin { css: Some("mixer #control-solo { display: none; }".into()), ..Default::default() });
    harness.run_steps(3);
    // The strip's solo is gone: the track-on switch takes its room, and cue stays where it was.
    assert!(harness.query_by_label("Solo Bass").is_none());
    let moved = harness.get_by_label_contains("Cue Bass").rect();
    assert!((moved.min - cue.min).length() < 0.01 && (moved.max - cue.max).length() < 0.01, "{moved:?} {cue:?}");
    assert!(harness.get_by_label("Turn Bass off").rect().contains(solo.center()));
    skin::configure(&skin::Skin::default());
}

#[test]
fn session_density_keeps_slot_launches_and_clip_drop_targets_on_the_drawn_cells() {
    use suhina_ui::interaction::drop::{DropProbe, DropTarget};
    use suhina_ui::kit::{skin, theme_css};
    let mut harness = view();
    let mut theme = theme::Theme::default();
    assert!(theme_css::apply(&mut theme, "session { track-width: 80px; return-width: 72px; scene-width: 88px; header-height: 24px; slot-height: 18px; }").is_empty());
    let (restored, warnings) = theme::Theme::from_json(&theme.to_json());
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(restored, theme);
    let mut mirrored = theme::Theme::default();
    assert!(theme_css::apply(&mut mirrored, &theme_css::export(&theme)).is_empty());
    assert_eq!(mirrored.skin.session, theme.skin.session);
    skin::configure(&theme.skin);
    harness.run_steps(3);
    let first = harness.get_by_label("Launch Root on Bass (scene 1)").rect();
    let second = harness.get_by_label("Launch Walk on Bass (scene 2)").rect();
    assert!((second.top() - first.top() - 19.0).abs() < 0.01);
    assert!((first.height() - 18.0).abs() < 0.01);
    assert_eq!(
        clicked(&mut harness, "Launch Walk on Bass (scene 2)"),
        [Action::new("clip.launch", json!({"track": 2, "scene": 1}))]
    );
    harness.state_mut().state.drop = Some(DropProbe::for_clip(second.center()));
    harness.run_steps(2);
    let probe = harness.state().state.drop.as_ref().unwrap();
    assert_eq!(probe.target, Some(DropTarget::Slot { track: TrackId(2), scene: 1 }));
    assert_eq!(probe.area.unwrap().top(), second.top());
    skin::configure(&skin::Skin::default());
}

#[test]
fn session_pan_knob_keeps_the_native_drag_command_and_value() {
    use suhina_ui::kit::{skin, theme_css};
    let mut harness = view();
    assert!(!harness.state().state.knobs);
    let mut theme = theme::Theme::default();
    assert!(theme_css::apply(&mut theme, "pan { appearance: knob; }").is_empty());
    skin::configure(&theme.skin);
    harness.run_steps(3);
    let start = harness.get_by_label("Bass pan").rect().center();
    harness.hover_at(start);
    harness.drag_at(start);
    harness.run_steps(1);
    harness.hover_at(start - Vec2::new(0.0, 20.0));
    harness.run_steps(1);
    harness.drop_at(start - Vec2::new(0.0, 20.0));
    harness.run_steps(2);
    assert!(harness.state().actions.iter().any(|action| action.id == "track.setPan"
        && action.params["tracks"] == json!([2])
        && action.params["pan"] == json!(0.2)));
    skin::configure(&skin::Skin::default());
}

#[test]
fn a_variant_swatch_in_settings_uses_that_variant_and_new_variant_makes_one() {
    let mut harness = window(demo_app());
    let sheet = "@property --glow { syntax: \"<number>\"; initial-value: 0.5; label: \"Glow\"; range: 0 1; }\n\
                 :root { --accent: #123456; }";
    let (ink, warnings) = theme::from_folder(theme::ThemeMeta::new("Ink", theme::DEFAULT_SWATCH), sheet);
    assert!(warnings.is_empty(), "{warnings:?}");
    let dim = suhina_ui::kit::theme_vars::Variant {
        light: None,
        id: "dim".into(),
        name: "Dim".into(),
        values: [("--accent".to_string(), "#ABCDEF".to_string())].into(),
    };
    let (ink_dim, warnings) = suhina_ui::kit::theme_vars::with_variant(&ink, Some(&dim));
    assert!(warnings.is_empty(), "{warnings:?}");
    let entries = vec![
        suhina_ui::settings::themes::ThemeEntry { id: "ink".into(), theme: ink },
        suhina_ui::settings::themes::ThemeEntry { id: "ink@dim".into(), theme: ink_dim },
    ];
    let ctx = harness.ctx.clone();
    harness.state_mut().set_themes(&ctx, entries, Some("themes".into()));
    harness.key_press_modifiers(Modifiers::COMMAND, Key::Comma);
    harness.run();
    harness.get_by_label("Settings page: Themes").click();
    harness.run();
    // One card for the theme, with a swatch for its own values and one for the variant.
    assert!(harness.query_by_label("Theme: Ink").is_some());
    harness.get_by_label("Variant: Dim").click();
    harness.run();
    assert_eq!(live("accent"), egui::Color32::from_rgb(0xAB, 0xCD, 0xEF));
    assert_eq!(harness.state_mut().take_changed_settings().map(|s| s.theme), Some("ink@dim".into()));
    // The theme in use shows its swatches on its large card and on its card in the list; both work.
    let own: Vec<_> = harness.get_all_by_label("Variant: Default").collect();
    assert_eq!(own.len(), 2, "the large card's swatch and the list card's");
    own[0].click();
    harness.run();
    assert_eq!(live("accent"), egui::Color32::from_rgb(0x12, 0x34, 0x56));
    // The + after the swatches opens the editor on a new variant from the values in use; Cancel
    // leaves nothing behind, and Save hands it out to be written.
    harness.get_all_by_label("New variant").next().unwrap().click();
    harness.run();
    assert!(harness.state_mut().take_theme_actions().is_empty(), "nothing is written before Save");
    harness.get_by_label("Cancel").click();
    harness.run();
    assert!(harness.query_by_label("Back to themes").is_none(), "Cancel goes back to the themes");
    assert!(harness.state_mut().take_theme_actions().is_empty());
    harness.get_all_by_label("New variant").next().unwrap().click();
    harness.run();
    harness.get_by_label("Save").click();
    harness.run();
    let saved: Vec<_> = harness
        .state_mut()
        .take_theme_actions()
        .into_iter()
        .filter_map(|a| match a {
            FileAction::Save { id, .. } => Some(id),
            _ => None,
        })
        .collect();
    assert_eq!(saved, ["ink@new-variant"]);
    assert_eq!(harness.state().settings().theme, "ink@new-variant");
}

#[test]
fn ctrl_and_the_wheel_over_a_fader_change_the_volume_and_the_wheel_alone_does_not() {
    let mut harness = arrangement_app();
    let at = harness.get_by_label("Drums volume").rect().center();
    harness.hover_at(at);
    harness.run();
    let volume = |h: &Harness<'static, App>| h.state().session().map(|s| s.project().channels[0].volume).unwrap_or(1.0);
    // One line of a wheel turned up, as a wheel reports it (the content moves down).
    let tick = |modifiers: Modifiers| egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Line,
        delta: egui::vec2(0.0, 1.0),
        modifiers,
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
    };
    // The wheel alone scrolls the view: scrolling down the headers never moves a fader.
    harness.input_mut().events.push(tick(Modifiers::NONE));
    harness.run();
    assert!((volume(&harness) - 1.0).abs() < 1e-9, "the wheel alone left it: {}", volume(&harness));
    // Ctrl and the wheel move the fader, and the view stays where it is.
    let scroll = harness.state().arrangement().scroll;
    harness.event(egui::Event::ModifiersChanged(Modifiers::COMMAND));
    harness.input_mut().events.push(tick(Modifiers::COMMAND));
    harness.run();
    harness.event(egui::Event::ModifiersChanged(Modifiers::NONE));
    assert!((volume(&harness) - gain_of(1.0)).abs() < 1e-6, "one tick raised it by 1 dB: {}", volume(&harness));
    assert_eq!(harness.state().arrangement().scroll, scroll, "and the view stayed where it was");
    // Alt now belongs to height zoom, even over the same value control.
    let before = volume(&harness);
    let height = harness.get_by_label("Track Drums").rect().height();
    harness.event(egui::Event::ModifiersChanged(Modifiers::ALT));
    harness.input_mut().events.push(tick(Modifiers::ALT));
    harness.run();
    harness.event(egui::Event::ModifiersChanged(Modifiers::NONE));
    assert_eq!(volume(&harness), before, "Alt+wheel must not change the fader");
    assert!(harness.get_by_label("Track Drums").rect().height() > height, "Alt+wheel still zooms height");
}

#[test]
fn horizontal_wheel_over_track_headers_does_not_scroll_the_timeline() {
    let mut harness = arrangement_app();
    let header = harness.get_by_label("Track Drums").rect();
    harness.hover_at(header.center_top() + egui::vec2(0.0, 6.0));
    harness.run();
    let before = harness.state().arrangement().scroll.x;
    harness.event(egui::Event::ModifiersChanged(Modifiers::SHIFT));
    harness.event(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(-120.0, 0.0),
        modifiers: Modifiers::SHIFT,
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
    });
    harness.run();
    assert_eq!(harness.state().arrangement().scroll.x, before);
}

#[test]
fn shift_wheel_over_clip_gain_scrolls_timeline_without_editing_gain() {
    let mut harness = window(audio_app());
    harness.get_by_label("Arrangement view").click();
    harness.run();
    let before = harness.state().session().unwrap().project().clone();
    let field = harness.get_by_label("Gain of Loop on Loop").rect().center();
    harness.hover_at(field);
    harness.run();
    let scroll = harness.state().arrangement().scroll.x;
    harness.event(egui::Event::ModifiersChanged(Modifiers::SHIFT));
    harness.event(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(-120.0, 0.0),
        modifiers: Modifiers::SHIFT,
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
    });
    harness.run();
    assert!(harness.state().arrangement().scroll.x > scroll);
    assert_eq!(harness.state().session().unwrap().project(), &before);
}

#[test]
fn waveform_color_changes_live_in_settings_without_changing_the_project() {
    use suhina_ui::settings::view_settings::WaveformColor;
    let mut h = window(audio_app());
    h.get_by_label("Arrangement view").click();
    h.run();
    let custom = egui::Color32::from_rgb(123, 210, 57);
    let mut settings = h.state().settings().clone();
    settings.view.waveform.custom = custom;
    let ctx = h.ctx.clone();
    h.state_mut().set_settings(&ctx, settings);
    h.key_press_modifiers(Modifiers::COMMAND, Key::Comma);
    h.run();
    h.get_by_label("Search settings").focus();
    h.run();
    h.get_by_label("Search settings").type_text("waveform color");
    h.run();
    fn has_ink(shape: &egui::Shape, clip: egui::Rect, ink: egui::Color32) -> bool {
        match shape {
            egui::Shape::Vec(shapes) => shapes.iter().any(|s| has_ink(s, clip, ink)),
            egui::Shape::Mesh(mesh) => mesh.vertices.iter().any(|v| clip.contains(v.pos) && v.color == ink),
            egui::Shape::Rect(rect) => rect.fill == ink && clip.contains(rect.rect.center()),
            _ => false,
        }
    }
    for (name, mode, color) in [
        ("Light", WaveformColor::Light, egui::Color32::from_rgb(240, 237, 232)),
        ("Dark", WaveformColor::Dark, egui::Color32::from_rgb(32, 31, 29)),
        ("Custom", WaveformColor::Custom, custom),
    ] {
        h.get_by_label(&format!("Waveform and note color: {name}")).click();
        h.run();
        assert_eq!(h.state().settings().view.waveform.mode, mode);
        let clip = h.get_by_label("Clip Loop on Loop at bar 1").rect();
        assert!(
            h.output().shapes.iter().any(|s| has_ink(&s.shape, clip, color)),
            "{name} applies while Settings is open"
        );
        let midi = h.get_by_label("Clip Beat A on Drums at bar 1").rect();
        assert!(h.output().shapes.iter().any(|s| has_ink(&s.shape, midi, color)), "{name} also applies to MIDI notes");
    }
    assert!(h.query_by_label("Custom waveform color").is_some());
    h.get_by_label("Waveform and note color: Auto").click();
    h.run();
    assert!(h.query_by_label("Custom waveform color").is_none());
    assert!(!h.state().session().unwrap().can_undo());
}

#[test]
fn ara_note_overlays_use_the_same_content_color_as_midi_and_waveforms() {
    use suhina_ui::settings::view_settings::WaveformColor;
    let (project, waveforms) = project_with_audio();
    let mut timeline = Timeline::build(&project, None);
    timeline.waveforms = std::sync::Arc::new(waveforms);
    let clip = timeline.lanes.iter().find(|lane| lane.track == TrackId(30)).unwrap().clips[0].id;
    timeline.ara_notes.insert(
        clip,
        suhina_session::ClipNotes {
            notes: vec![suhina_plugins::protocol::AraNote { start: 0.5, length: 1.0, pitch: 60, volume: 1.0 }].into(),
            low: 60,
            high: 60,
        },
    );
    let mut h = Harness::builder().allow_missing_glyphs().with_size(SIZE).build_ui_state(
        |ui, state: &mut (Timeline, ArrangementViewState, Vec<Action>)| {
            arrangement_view::show(ui, &state.0, &mut state.1, &mut state.2)
        },
        (timeline, ArrangementViewState::default(), Vec::new()),
    );
    theme::install(&h.ctx);
    for (mode, color) in [
        (WaveformColor::Dark, egui::Color32::from_rgb(32, 31, 29)),
        (WaveformColor::Custom, egui::Color32::from_rgb(212, 88, 50)),
    ] {
        h.state_mut().1.waveform_appearance.mode = mode;
        h.state_mut().1.waveform_appearance.custom = color;
        h.run();
        let area = h.get_by_label("Clip Loop on Loop at bar 1").rect();
        fn note(shape: &egui::Shape, area: egui::Rect, color: egui::Color32) -> bool {
            match shape {
                egui::Shape::Vec(shapes) => shapes.iter().any(|s| note(s, area, color)),
                egui::Shape::Rect(r) => r.fill == color && r.rect.height() <= 6.0 && area.contains(r.rect.center()),
                _ => false,
            }
        }
        assert!(h.output().shapes.iter().any(|s| note(&s.shape, area, color)), "ARA notes follow {mode:?}");
    }
}

#[test]
fn notes_lost_on_a_dark_clip_are_redrawn_readable_unless_the_user_chose_their_color() {
    use suhina_ui::settings::view_settings::WaveformColor;
    let (project, waveforms) = project_with_audio();
    let mut timeline = Timeline::build(&project, None);
    timeline.waveforms = std::sync::Arc::new(waveforms);
    // An imported clip's own color can be as dark as the Dark notes drawn on it.
    for clip in timeline.lanes.iter_mut().flat_map(|lane| lane.clips.iter_mut()).filter(|c| !c.audio) {
        clip.color = suhina_engine::model::Rgb(14, 14, 14);
    }
    let mut h = Harness::builder().allow_missing_glyphs().with_size(SIZE).build_ui_state(
        |ui, state: &mut (Timeline, ArrangementViewState, Vec<Action>)| {
            arrangement_view::show(ui, &state.0, &mut state.1, &mut state.2)
        },
        (timeline, ArrangementViewState::default(), Vec::new()),
    );
    theme::install(&h.ctx);
    let dark = egui::Color32::from_rgb(32, 31, 29);
    fn has_ink(shape: &egui::Shape, area: egui::Rect, ink: egui::Color32) -> bool {
        match shape {
            egui::Shape::Vec(shapes) => shapes.iter().any(|s| has_ink(s, area, ink)),
            egui::Shape::Mesh(mesh) => mesh.vertices.iter().any(|v| area.contains(v.pos) && v.color == ink),
            egui::Shape::Rect(r) => r.fill == ink && area.contains(r.rect.center()),
            _ => false,
        }
    }
    // Theme draws notes Dark where the sheet gives no `clip-notes` color, as the built-in one does.
    for (mode, kept) in [(WaveformColor::Dark, true), (WaveformColor::Theme, false)] {
        h.state_mut().1.waveform_appearance.mode = mode;
        h.run();
        let area = h.get_by_label("Clip Beat A on Drums at bar 1").rect();
        let drawn = h.output().shapes.iter().any(|s| has_ink(&s.shape, area, dark));
        assert_eq!(drawn, kept, "{mode:?}: Dark notes on a dark clip are kept only when chosen in Settings");
    }
}

#[test]
fn audio_and_header_color_strengths_apply_live_and_match_at_equal_strength() {
    let mut h = window(audio_app());
    h.get_by_label("Arrangement view").click();
    h.run();
    fn surface(h: &Harness<'static, App>, label: &str) -> egui::Color32 {
        let area = h.get_by_label(label).rect();
        fn find(shape: &egui::Shape, area: egui::Rect) -> Option<egui::Color32> {
            match shape {
                egui::Shape::Vec(shapes) => shapes.iter().find_map(|s| find(s, area)),
                egui::Shape::Rect(r)
                    if (r.rect.width() - area.width()).abs() < 3.0
                        && (r.rect.height() - area.height()).abs() < 3.0
                        && r.rect.center().distance(area.center()) < 2.0
                        && r.fill.a() > 0 =>
                {
                    Some(r.fill)
                }
                _ => None,
            }
        }
        h.output().shapes.iter().find_map(|s| find(&s.shape, area)).expect("painted surface")
    }
    let clip = "Clip Loop on Loop at bar 1";
    let original = surface(&h, clip);
    let original_header = surface(&h, "Track Loop");
    assert_ne!(original_header, original, "headers start more subdued than audio clips");
    let mut settings = h.state().settings().clone();
    settings.view.audio_color_strength = 25;
    let ctx = h.ctx.clone();
    h.state_mut().set_settings(&ctx, settings.clone());
    h.run();
    let softer = surface(&h, clip);
    assert_ne!(softer, original);
    assert_eq!(surface(&h, "Track Loop"), original_header, "audio tuning leaves the header's chosen strength alone");
    settings.view.header_color_strength = 25;
    h.state_mut().set_settings(&ctx, settings);
    h.run();
    assert_eq!(surface(&h, "Track Loop"), softer, "matched strengths keep the source color consistent");
    assert!(!h.state().session().unwrap().can_undo());
}

#[test]
fn paste_uses_an_empty_lane_click_and_can_replace_a_selected_clip() {
    let mut harness = arrangement_app();
    let ctx = harness.ctx.clone();
    let mut settings = harness.state().settings().clone();
    settings.view.replace_clip = true;
    harness.state_mut().set_settings(&ctx, settings);
    harness.get_by_label("Clip Fill on Drums at bar 29").click();
    harness.run();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::C);
    harness.run();
    harness.get_by_label("Clip Beat A on Drums at bar 1").click();
    harness.run();
    let destination = harness.state().selected_clip().unwrap().1;
    harness.key_press_modifiers(Modifiers::COMMAND, Key::V);
    harness.run();
    let clips = &harness.state().session().unwrap().project().arrangement.lanes[0].clips;
    assert!(clips.iter().all(|clip| clip.id != destination));
    assert!(clips.iter().any(|clip| clip.start == 0.0 && clip.length == 16.0));
    // There is now empty space between the pasted short clip and Beat B.
    let lane = harness.get_by_label("Lane Drums").rect();
    let start = harness.get_by_label("Clip Fill on Drums at bar 1").rect().right();
    let at = egui::pos2(start + 20.0, lane.center().y);
    harness.hover_at(at);
    harness.event(egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: Modifiers::NONE,
    });
    harness.step();
    harness.event(egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    });
    harness.run();
    let (track, beat) = harness.state().arrangement().insert.unwrap();
    harness.key_press_modifiers(Modifiers::COMMAND, Key::V);
    harness.run();
    assert!(
        harness
            .state()
            .session()
            .unwrap()
            .project()
            .arrangement
            .lanes
            .iter()
            .filter(|lane| lane.track == Some(track))
            .flat_map(|lane| &lane.clips)
            .any(|clip| (clip.start - beat).abs() < 1e-6)
    );
}

#[test]
fn loop_boundaries_appear_while_extending_the_clip_before_release() {
    for (looped, period) in [(true, 4.0), (false, 4.0), (true, 1.0), (true, 8.0)] {
        let mut project = demo_project();
        let clips = &mut project.arrangement.lanes[0].clips;
        clips.retain(|c| (c.start - 64.0).abs() < 1e-6);
        clips[0].length = 4.0;
        clips[0].offset = 0.0;
        clips[0].loop_range = looped.then_some(suhina_engine::model::LoopRange { start: 0.0, end: period });
        let mut app = App::new();
        app.set_session(Session::new(project), &[]);
        let mut h = window(app);
        h.get_by_label("Arrangement view").click();
        h.run();
        let clip = h.get_by_label("Clip Beat B on Drums at bar 17").rect();
        let edge = h.get_by_label("Right edge of Beat B on Drums").rect().center();
        h.hover_at(edge);
        h.run();
        h.drag_at(edge);
        h.run();
        for dx in [16.0, 32.0, 64.0] {
            h.hover_at(edge + egui::vec2(dx, 0.0));
            h.run();
        }
        fn notch_at(shape: &egui::Shape, x: f32, y: f32) -> bool {
            match shape {
                egui::Shape::Vec(shapes) => shapes.iter().any(|s| notch_at(s, x, y)),
                egui::Shape::Circle(circle) => {
                    (circle.center.x - x).abs() < 1.0
                        && (circle.center.y + circle.radius * 0.5 - y).abs() < 0.5
                        && circle.radius > 0.0
                        && circle.radius <= 2.5
                }
                _ => false,
            }
        }
        for boundary in
            [1.0, 2.0].into_iter().filter(|n| n * period < 12.0).map(|n| clip.left() + (n * period * 8.0) as f32 + 0.5)
        {
            let drawn = h
                .output()
                .shapes
                .iter()
                .any(|s| notch_at(&s.shape, boundary, clip.top()) && s.clip_rect.top() >= clip.top());
            assert_eq!(
                drawn,
                looped && period * 8.0 >= 64.0,
                "live notch at {boundary}, looped={looped}, period={period}"
            );
            fn boundary_at(shape: &egui::Shape, x: f32, clip: egui::Rect) -> bool {
                match shape {
                    egui::Shape::Vec(shapes) => shapes.iter().any(|s| boundary_at(s, x, clip)),
                    egui::Shape::LineSegment { points, .. } => {
                        points.iter().all(|p| (p.x - x).abs() < 0.5)
                            && (points[0].y - clip.top()).abs() < 0.5
                            && (points[1].y - clip.bottom()).abs() < 0.5
                    }
                    _ => false,
                }
            }
            let line = h.output().shapes.iter().any(|s| boundary_at(&s.shape, boundary, clip));
            assert_eq!(line, looped, "boundary remains visible when distant notches are suppressed");
        }
        assert_eq!(
            h.state().session().unwrap().project().arrangement.lanes[0].clips[0].length,
            4.0,
            "the preview is checked before committing the resize"
        );
        h.drop_at(edge + egui::vec2(64.0, 0.0));
        h.run();
    }
}

#[test]
fn the_arrangement_track_on_toggle_is_control_track_on() {
    fn filled(shape: &egui::Shape, at: egui::Rect, ink: egui::Color32) -> bool {
        match shape {
            egui::Shape::Vec(shapes) => shapes.iter().any(|shape| filled(shape, at, ink)),
            egui::Shape::Rect(rect) => rect.fill == ink && rect.rect.intersects(at),
            _ => false,
        }
    }
    // The toggle is lit only by a rule for its lit state (#1440): `#control-track-on` colors the
    // tracks that are off, `#control-track-on[checked]` the ones that are on.
    let orange = egui::Color32::from_rgb(0xFF, 0x88, 0x00);
    let blue = egui::Color32::from_rgb(0x00, 0x88, 0xFF);
    suhina_ui::kit::native_css::set_user_sheet(Some(
        "button { image: none; } #control-track-on { background-color: #ff8800; } #control-track-on[checked] { background-color: #0088ff; }"
            .into(),
    ));
    let mut h = window(demo_app());
    h.get_by_label("Arrangement view").click();
    h.run();
    h.get_by_label("Turn Keys off").click();
    h.run();
    let on = h.get_by_label("Turn Drums off").rect();
    let off = h.get_by_label("Turn Keys on").rect();
    let shapes = &h.output().shapes;
    assert!(shapes.iter().any(|s| filled(&s.shape, on, blue)), "a track that is on takes #control-track-on[checked]");
    assert!(shapes.iter().any(|s| filled(&s.shape, off, orange)), "a track that is off takes #control-track-on");
    suhina_ui::kit::native_css::set_user_sheet(None);
}

#[test]
fn the_browser_s_places_and_rows_take_their_own_rules() {
    fn filled(shape: &egui::Shape, ink: egui::Color32) -> bool {
        match shape {
            egui::Shape::Vec(shapes) => shapes.iter().any(|shape| filled(shape, ink)),
            egui::Shape::Rect(rect) => rect.fill == ink,
            _ => false,
        }
    }
    let magenta = egui::Color32::from_rgb(0xFF, 0x00, 0xFF);
    suhina_ui::kit::native_css::set_user_sheet(Some("browser-place[checked] { background-color: #ff00ff; }".into()));
    let mut h = window(demo_app());
    if let Some(show) = h.query_by_label("Show browser") {
        show.click();
    }
    h.run();
    let shown = h.output().shapes.iter().any(|s| filled(&s.shape, magenta));
    suhina_ui::kit::native_css::set_user_sheet(None);
    assert!(shown, "the chosen place takes browser-place[checked]");
}

#[test]
fn the_loop_lines_reach_down_past_the_returns_to_main() {
    fn tallest_line(shape: &egui::Shape, ink: egui::Color32) -> f32 {
        match shape {
            egui::Shape::Vec(shapes) => shapes.iter().map(|s| tallest_line(s, ink)).fold(0.0, f32::max),
            egui::Shape::LineSegment { points, stroke } if stroke.color == ink && points[0].x == points[1].x => {
                points[0].y.max(points[1].y)
            }
            _ => 0.0,
        }
    }
    let mut project = demo_project();
    project.transport.loop_range = Some(suhina_engine::model::LoopRange { start: 0.0, end: 4.0 });
    project.transport.loop_enabled = true;
    let mut app = App::new();
    app.set_session(Session::new(project), &[]);
    suhina_ui::kit::native_css::set_user_sheet(Some("loop-line { color: #00ff00; }".into()));
    let mut h = window(app);
    h.get_by_label("Arrangement view").click();
    h.run();
    let green = egui::Color32::from_rgb(0, 0xFF, 0);
    let tallest = h.output().shapes.iter().map(|s| tallest_line(&s.shape, green)).fold(0.0, f32::max);
    let main = h.query_all_by_label_contains("Main").map(|n| n.rect().top()).fold(0.0, f32::max);
    suhina_ui::kit::native_css::set_user_sheet(None);
    assert!(tallest > 0.0, "the line takes loop-line's color");
    assert!(tallest > main, "it reaches down past Main's row: ends at {tallest}, Main at {main}");
}

/// Scrolled so the loop's start lies under the track headers, its line is hidden under them:
/// the loop lines stay in the timeline (#1197).
#[test]
fn a_loop_line_under_the_track_headers_is_not_drawn_over_them() {
    fn lines(shape: &egui::Shape, ink: egui::Color32, out: &mut Vec<f32>) {
        match shape {
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| lines(s, ink, out)),
            egui::Shape::LineSegment { points, stroke } if stroke.color == ink && points[0].x == points[1].x => {
                out.push(points[0].x);
            }
            _ => {}
        }
    }
    let mut project = demo_project();
    project.transport.loop_range = Some(suhina_engine::model::LoopRange { start: 0.0, end: 16.0 });
    project.transport.loop_enabled = true;
    let mut app = App::new();
    app.set_session(Session::new(project), &[]);
    suhina_ui::kit::native_css::set_user_sheet(Some("loop-line { color: #00ff00; }".into()));
    let mut h = window(app);
    h.get_by_label("Arrangement view").click();
    h.run();
    // The wheel sideways over the lanes scrolls the timeline a little to the right.
    let lane = h.get_by_label("Clip Beat B on Drums at bar 17").rect().center();
    h.hover_at(lane);
    h.step();
    h.input_mut().events.push(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: egui::vec2(-60.0, 0.0),
        modifiers: egui::Modifiers::NONE,
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
    });
    h.run();
    let state = h.state().arrangement();
    let (scroll, beat_width, header_width, left) =
        (state.scroll.x, state.beat_width, state.header_width, state.headers_left);
    let timeline = h.get_by_label("Ruler").rect().x_range();
    let green = egui::Color32::from_rgb(0, 0xFF, 0);
    let mut drawn = Vec::new();
    h.output().shapes.iter().for_each(|s| lines(&s.shape, green, &mut drawn));
    suhina_ui::kit::native_css::set_user_sheet(None);
    assert!(left, "the headers are on the left by default");
    let start = timeline.min - scroll;
    assert!(
        start < timeline.min - 1.0 && start > timeline.min - 1.0 - header_width,
        "the loop's start lies under the headers: {start}, timeline from {}",
        timeline.min
    );
    assert!(
        drawn.iter().all(|x| timeline.contains(*x)),
        "a loop line over the headers: {drawn:?}, timeline {timeline:?}"
    );
    let end = start + 16.0 * beat_width;
    if timeline.contains(end) {
        assert!(drawn.iter().any(|x| (x - end).abs() <= 1.0), "the end's line is drawn: {drawn:?}, at {end}");
    }
}

#[test]
fn choosing_another_themes_folder_asks_before_its_themes_move() {
    use suhina_ui::interaction::pick::PickField;
    let mut h = window(demo_app());
    let chosen = std::env::temp_dir().join("suhina-themes-elsewhere");
    h.state_mut().set_picked(PickField::ThemesFolder, chosen.clone());
    h.run();
    assert!(h.state().settings().themes_folder.is_empty(), "nothing changes before the answer");
    h.get_by_label("Leave them where they are").click();
    h.run();
    assert!(h.query_by_label("Move your themes").is_none());
    assert!(h.state().settings().themes_folder.is_empty() && h.state_mut().take_theme_move().is_none());
    h.state_mut().set_picked(PickField::ThemesFolder, chosen.clone());
    h.run();
    h.get_by_label("Move your themes").click();
    h.run();
    assert_eq!(h.state().settings().themes_folder, chosen.display().to_string());
    assert!(h.state_mut().take_theme_move().is_some_and(|(_, to)| to == chosen));
}

/// The settings folder moved with its themes: a setting that names their old folder follows them to
/// the new default, and one that names another folder stays.
#[test]
fn a_themes_folder_setting_follows_the_settings_folder() {
    let base = std::env::temp_dir();
    let (old, new) = (base.join("suhina-old/themes"), base.join("suhina-new/themes"));
    let mut app = demo_app();
    app.set_default_themes_folder(new.clone());
    for (named, expected) in [(old.clone(), new), (base.join("elsewhere"), base.join("elsewhere"))] {
        let mut settings = app.settings().clone();
        settings.themes_folder = named.display().to_string();
        app.set_settings(&egui::Context::default(), settings);
        app.themes_folder_moved(&old);
        assert_eq!(app.themes_folder(), expected);
    }
}

/// Themes that could not move are read where they are, and the setting is saved so.
#[test]
fn a_themes_folder_that_could_not_move_goes_back() {
    let base = std::env::temp_dir();
    let (default, own) = (base.join("suhina-default/themes"), base.join("own-themes"));
    let mut app = demo_app();
    app.set_default_themes_folder(default.clone());
    let _start = app.take_changed_settings();
    for (folder, setting) in [(default, String::new()), (own.clone(), own.display().to_string())] {
        let mut settings = app.settings().clone();
        settings.themes_folder = base.join("refused").display().to_string();
        app.set_settings(&egui::Context::default(), settings);
        app.revert_themes_folder(&folder);
        assert_eq!(app.themes_folder(), folder);
        assert_eq!(app.take_changed_settings().map(|s| s.themes_folder), Some(setting));
    }
}

#[test]
fn a_theme_with_a_background_image_lets_the_window_rest() {
    // Its window style changes the window's colors; the background once set them again each
    // frame to undo them, and the window never stopped repainting.
    let mut h = window(demo_app());
    let ctx = h.ctx.clone();
    h.state_mut().use_theme(&ctx, "suhina-meadow");
    // The first frame starts loading the image; the next one, after the load, shows it.
    h.step();
    h.state_mut().wait_for_background();
    h.step();
    assert!(suhina_ui::kit::liquid::background_image(&ctx).is_some(), "the background image loaded");
    assert!(h.try_run().is_ok(), "the window settles within a second of frames: {:?}", ctx.repaint_causes());
}

/// The frame a theme's backdrop image first shows in paints the window faded to the theme's
/// opacity already, never one opaque frame over the image (#1448).
#[test]
fn the_first_frame_with_a_backdrop_paints_the_window_faded() {
    use suhina_ui::settings::themes::ThemeEntry;
    fn fills(shape: &egui::Shape, out: &mut Vec<egui::Color32>) {
        match shape {
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| fills(s, out)),
            egui::Shape::Rect(rect) if rect.rect.width() > SIZE.0 * 0.9 && rect.rect.height() > SIZE.1 * 0.9 => {
                out.push(rect.fill);
            }
            _ => {}
        }
    }
    let mut h = window(demo_app());
    let ctx = h.ctx.clone();
    let base = egui::Color32::from_rgb(0x10, 0x20, 0x30);
    let mut paper = theme::Theme { name: "Private paper".into(), ..Default::default() };
    paper.colors.insert("window-background".into(), base);
    paper.skin.background = Some("data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGNQ6nD5DwADrAHuJHH6EQAAAABJRU5ErkJggg==".into());
    paper.skin.background_opacity = 50;
    h.state_mut().put_theme(&ctx, ThemeEntry { id: "private-paper".into(), theme: paper });
    h.state_mut().use_theme(&ctx, "private-paper");
    // The first frame starts loading the image; the next one, after the load, shows it.
    h.step();
    h.state_mut().wait_for_background();
    h.step();
    assert!(suhina_ui::kit::liquid::background_image(&ctx).is_some(), "the background image shows");
    let mut seen = Vec::new();
    h.output().shapes.iter().for_each(|s| fills(&s.shape, &mut seen));
    // Over the image (drawn on its opaque window color), the window's own fill is faded.
    assert_eq!(seen.last(), Some(&base.gamma_multiply(0.5)), "the window over the image: {seen:?}");
}

/// Main's volume field in the Arrangement view is an element of its own, `#main-volume`: it does
/// not paint `arrangement`'s style as its own, and a `#main-volume` rule reaches it (#1237).
#[test]
fn mains_volume_field_has_an_element_of_its_own() {
    fn fills(shape: &egui::Shape, inside: egui::Rect, out: &mut Vec<egui::Color32>) {
        match shape {
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| fills(s, inside, out)),
            egui::Shape::Rect(rect) if inside.contains_rect(rect.rect) => out.push(rect.fill),
            _ => {}
        }
    }
    let mut app = App::new();
    app.set_session(Session::new(demo_project()), &[]);
    suhina_ui::kit::native_css::set_user_sheet(Some(
        "arrangement { background-color: #ff0000; } #main-volume { background-color: #00ff00; }".into(),
    ));
    let mut h = window(app);
    h.get_by_label("Arrangement view").click();
    h.run();
    let field = h.get_by_label("Main volume").rect();
    let mut seen = Vec::new();
    h.output().shapes.iter().for_each(|s| fills(&s.shape, field.expand(0.5), &mut seen));
    suhina_ui::kit::native_css::set_user_sheet(None);
    assert!(!seen.contains(&egui::Color32::RED), "the panel's background stays off the field: {seen:?}");
    assert!(seen.contains(&egui::Color32::from_rgb(0, 0xFF, 0)), "#main-volume reaches it: {seen:?}");
}

/// A clip in a slot takes the pointer's hover: `clip:hover { background-color }` replaces the
/// lighter mix under the pointer (#1241).
#[test]
fn a_hovered_clip_takes_the_themes_hover_background() {
    fn fills(shape: &egui::Shape, around: egui::Rect, out: &mut Vec<egui::Color32>) {
        match shape {
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| fills(s, around, out)),
            egui::Shape::Rect(rect) if rect.rect.contains_rect(around) => out.push(rect.fill),
            _ => {}
        }
    }
    let mut app = App::new();
    app.set_session(Session::new(demo_project()), &[]);
    suhina_ui::kit::native_css::set_user_sheet(Some("clip:hover { background-color: #00ff00; }".into()));
    let mut h = window(app);
    h.get_by_label("Launcher view").click();
    h.run();
    let launch = h.get_by_label("Launch Walk on Bass (scene 2)").rect();
    let painted = |h: &mut Harness<'static, App>| {
        let mut seen = Vec::new();
        h.output().shapes.iter().for_each(|s| fills(&s.shape, launch, &mut seen));
        seen
    };
    let green = egui::Color32::from_rgb(0, 0xFF, 0);
    assert!(!painted(&mut h).contains(&green), "not before the pointer comes");
    h.hover_at(launch.center());
    h.run();
    let hovered = painted(&mut h);
    h.hover_at(egui::pos2(1.0, 1.0));
    h.run();
    let left = painted(&mut h);
    suhina_ui::kit::native_css::set_user_sheet(None);
    assert!(hovered.contains(&green), "the hovered clip takes the rule's background: {hovered:?}");
    assert!(!left.contains(&green), "and gives it back once the pointer has gone");
}

/// A clip's own background rule is not a hover's: `clip { background-color }` alone leaves a
/// hovered clip its lighter mix, as its color fills it at rest (#1252).
#[test]
fn a_clips_background_rule_alone_does_not_fill_it_when_hovered() {
    fn fills(shape: &egui::Shape, around: egui::Rect, out: &mut Vec<egui::Color32>) {
        match shape {
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| fills(s, around, out)),
            egui::Shape::Rect(rect) if rect.rect.contains_rect(around) => out.push(rect.fill),
            _ => {}
        }
    }
    let mut app = App::new();
    app.set_session(Session::new(demo_project()), &[]);
    suhina_ui::kit::native_css::set_user_sheet(Some("clip { background-color: #222222; }".into()));
    let mut h = window(app);
    h.get_by_label("Launcher view").click();
    h.run();
    let launch = h.get_by_label("Launch Walk on Bass (scene 2)").rect();
    let painted = |h: &mut Harness<'static, App>| {
        let mut seen = Vec::new();
        h.output().shapes.iter().for_each(|s| fills(&s.shape, launch, &mut seen));
        seen
    };
    let rest = painted(&mut h);
    h.hover_at(launch.center());
    h.run();
    let hovered = painted(&mut h);
    suhina_ui::kit::native_css::set_user_sheet(None);
    let dark = egui::Color32::from_rgb(0x22, 0x22, 0x22);
    assert!(!rest.contains(&dark), "the clip's color fills it at rest: {rest:?}");
    assert!(!hovered.contains(&dark), "and the lighter mix when it is hovered: {hovered:?}");
    assert_ne!(rest, hovered, "the hover shows");
}

fn press(h: &mut Harness<'static, App>, pos: egui::Pos2, pressed: bool) {
    let (button, modifiers) = (egui::PointerButton::Primary, egui::Modifiers::NONE);
    h.input_mut().events.push(egui::Event::PointerButton { pos, button, pressed, modifiers });
    h.step();
}

/// Drags the control labelled `label` by `by` in six steps; where it is afterwards, if it is.
fn drag(h: &mut Harness<'static, App>, label: &str, by: Vec2) -> Option<egui::Rect> {
    let from = h.query_by_label(label)?.rect().center();
    h.hover_at(from);
    h.step();
    press(h, from, true);
    for step in 1..=6 {
        h.hover_at(from + by * (step as f32 / 6.0));
        h.step();
    }
    press(h, from + by, false);
    h.run();
    h.query_by_label(label).map(|n| n.rect())
}

/// The demo project with the browser open, the sheet `css`, and a clip's editor in the detail
/// area (its size is the splitter's; a track's devices open at one height), stacked beside the
/// view or in a row under it.
fn open_with_clip(css: &str, stacked: bool) -> Harness<'static, App> {
    let mut app = App::new();
    app.set_browser_open(true);
    app.set_session(Session::new(demo_project()), &[]);
    suhina_ui::kit::native_css::set_user_sheet(Some(css.into()));
    let mut h = window(app);
    if stacked {
        let mut settings = h.state().settings().clone();
        settings.device_layout = suhina_ui::settings::DeviceLayout::Stack;
        let ctx = h.ctx.clone();
        h.state_mut().set_settings(&ctx, settings);
        h.run();
    }
    h.get_by_label("Launcher view").click();
    h.run();
    // A double-click on the slot opens its clip; one click only selects it.
    open_clip(&mut h, "Select Beat B on Drums (scene 3)");
    h
}

/// A layout with only gaps holds the detail area's splitter to the sizes the native layout
/// keeps: stacked, the area is open a panel wide or closed, as a track's devices in a row are, so a
/// short drag leaves it where it was and a drag towards the edge closes it; under the view, a drag
/// up leaves the view its least height (#1252).
#[test]
fn a_layout_with_only_gaps_keeps_the_dragged_detail_area_in_bounds() {
    let mut h = open_with_clip("workspace-panel { margin: 4px; }", true);
    // A clip's editor lies along the bottom even with the devices stacked: a track's devices
    // (a double-click on its name shows them) stand beside the view.
    let name = h.get_by_label("Track Drums").rect().center();
    double_click_at(&mut h, name);
    let before = h.get_by_label("Detail area splitter").rect().center().x;
    let nudged = drag(&mut h, "Detail area splitter", Vec2::new(40.0, 0.0)).map(|s| s.center().x);
    assert!(nudged.is_some_and(|x| (x - before).abs() < 1.0), "one width: {before} to {nudged:?}");
    let closed = drag(&mut h, "Detail area splitter", Vec2::new(2000.0, 0.0));
    suhina_ui::kit::native_css::set_user_sheet(None);
    // A drag towards the edge closes the area; closed, it keeps its splitter along the window's
    // right edge, to drag it open again.
    assert!(closed.is_some_and(|s| s.left() > before + 100.0 && s.height() > s.width()), "{before} {closed:?}");

    let mut h = open_with_clip("workspace-panel { margin: 4px; }", false);
    let raised = drag(&mut h, "Detail area splitter", Vec2::new(0.0, -2000.0));
    suhina_ui::kit::native_css::set_user_sheet(None);
    let raised = raised.map(|s| s.top());
    // The view starts under the bars, so its least height (160 px) puts the splitter below that.
    assert!(raised.is_some_and(|top| top > 160.0), "the view keeps its least height above it: {raised:?}");
}

/// A workspace layout with only gaps keeps both splitters, and they still resize their panels; a
/// fixed browser width takes the browser's splitter away (#1240).
#[test]
fn a_layout_with_only_gaps_keeps_the_splitters_and_a_fixed_width_takes_the_browsers() {
    let open = |css: &str| open_with_clip(css, false);
    let mut h = open("workspace-panel { margin: 4px; }");
    let width = h.state().settings().browser_width;
    assert!(drag(&mut h, "Browser splitter", Vec2::new(40.0, 0.0)).is_some(), "the browser's splitter stays");
    let wider = h.state().settings().browser_width;
    let before = h.get_by_label("Detail area splitter").rect();
    let after = drag(&mut h, "Detail area splitter", Vec2::new(0.0, -40.0));
    suhina_ui::kit::native_css::set_user_sheet(None);
    assert!(wider >= width + 30, "dragging it widens the browser: {width} to {wider}");
    assert!(after.is_some_and(|a| a.top() < before.top() - 30.0), "the detail area's grows: {before:?} {after:?}");

    // The setting puts the browser on the right, the sheet's grid on the left: dragging its
    // splitter away from it still widens it.
    let mut h = open("workspace-panel { margin: 4px; } #panel-browser { grid-area: left; }");
    let mut settings = h.state().settings().clone();
    settings.browser_side = suhina_ui::settings::Side::Right;
    let ctx = h.ctx.clone();
    h.state_mut().set_settings(&ctx, settings);
    h.run();
    let width = h.state().settings().browser_width;
    let splitter = drag(&mut h, "Browser splitter", Vec2::new(40.0, 0.0));
    let wider = h.state().settings().browser_width;
    suhina_ui::kit::native_css::set_user_sheet(None);
    assert!(splitter.is_some_and(|s| s.center().x < 600.0), "the sheet's grid has it on the left: {splitter:?}");
    assert!(wider >= width + 30, "dragging right widens the browser on the left: {width} to {wider}");

    let h = open("workspace-panel { margin: 4px; } #panel-browser { width: 260px; }");
    let fixed = h.query_by_label("Browser splitter").is_none();
    let detail = h.query_by_label("Detail area splitter").is_some();
    suhina_ui::kit::native_css::set_user_sheet(None);
    assert!(fixed, "the sheet's width owns the browser's size");
    assert!(detail, "the detail area's height is still the splitter's");
}

/// The fills of plain rectangles painted inside `inside`, nested shapes too.
fn fills_inside(h: &Harness<'static, App>, inside: egui::Rect) -> Vec<egui::Color32> {
    fn fills(shape: &egui::Shape, inside: egui::Rect, out: &mut Vec<egui::Color32>) {
        match shape {
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| fills(s, inside, out)),
            egui::Shape::Rect(rect) if inside.contains_rect(rect.rect) => out.push(rect.fill),
            _ => {}
        }
    }
    let mut seen = Vec::new();
    h.output().shapes.iter().for_each(|s| fills(&s.shape, inside.expand(0.5), &mut seen));
    seen
}

/// The browser's search field draws each side of its border at its own width: an underline is a
/// line under the field, not a box round it of its widest side (#1336).
#[test]
fn the_browser_search_field_draws_an_underline() {
    fn rects(shape: &egui::Shape, out: &mut Vec<egui::epaint::RectShape>) {
        match shape {
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| rects(s, out)),
            egui::Shape::Rect(rect) => out.push(rect.clone()),
            _ => {}
        }
    }
    let magenta = egui::Color32::from_rgb(0xFF, 0, 0xFF);
    let h = open_with_clip("browser text-input { border-width: 0 0 2px; border-color: #FF00FF; }", false);
    let mut seen = Vec::new();
    h.output().shapes.iter().for_each(|s| rects(&s.shape, &mut seen));
    suhina_ui::kit::native_css::set_user_sheet(None);
    let lines: Vec<_> = seen.iter().filter(|r| r.fill == magenta).map(|r| r.rect).collect();
    assert!(lines.len() == 1 && lines[0].height() == 2.0, "one line along the bottom: {lines:?}");
    assert!(!seen.iter().any(|r| r.stroke.color == magenta && r.stroke.width > 0.0), "no box round it");
}

/// A browser whose panel's padding leaves less room than its fixed layout needs takes the pointer
/// only inside its panel: what runs past it does not take clicks over the main view (#1336).
#[test]
fn a_padded_browser_takes_the_pointer_only_inside_its_panel() {
    // The panel is 300 points wide; its content box 50, narrower than the browser's sidebar. The
    // sheet sets its width, so it has no splitter: the main view starts past its 4-point margin.
    let h = open_with_clip("#panel-browser { width: 300px; padding-left: 250px; }", false);
    // The test window's room starts 8 points in.
    let edge = 308.0;
    let splitter = egui::Rect::from_x_y_ranges(edge..=edge + 4.0, 0.0..=10_000.0);
    // The toolbar runs across the window over the browser; its modules are not the browser's.
    let below_toolbar = h.get_by_label("Tempo").rect().bottom();
    let (crossing, past) = h.ctx.viewport(|v| {
        // What the browser lays out in its content box, from there to the panel's edge.
        let browser: Vec<_> = v
            .prev_pass
            .widgets
            .layers()
            .flat_map(|(_, rects)| rects.iter())
            .filter(|w| w.rect.left() > edge - 60.0 && w.rect.left() < edge)
            .filter(|w| w.rect.top() >= below_toolbar && w.rect.bottom() <= splitter.bottom())
            .collect();
        // Past the splitter is the main view.
        let crossing = browser.iter().filter(|w| w.rect.right() > splitter.right()).count();
        let past: Vec<_> =
            browser.iter().filter(|w| w.interact_rect.right() > splitter.right()).map(|w| w.interact_rect).collect();
        (crossing, past)
    });
    suhina_ui::kit::native_css::set_user_sheet(None);
    assert!(crossing > 0, "the browser runs past its panel");
    assert!(past.is_empty(), "nothing takes the pointer past the panel's edge {splitter:?}: {past:?}");
}

/// The workspace's splitters are elements a theme styles: `#detail-splitter` (its strip's
/// `background-color`, its grip's `color`, with `:hover`) and `#browser-splitter`, in a layout
/// with only gaps as in the native one; a sheet without them leaves the native colors (#1252).
#[test]
fn a_theme_styles_the_workspace_splitters() {
    let (magenta, cyan, green, blue) = (
        egui::Color32::from_rgb(0xFF, 0, 0xFF),
        egui::Color32::from_rgb(0, 0xFF, 0xFF),
        egui::Color32::from_rgb(0, 0xFF, 0),
        egui::Color32::from_rgb(0, 0, 0xFF),
    );
    let rules = "#detail-splitter { background-color: #ff00ff; color: #00ffff; } \
                 #detail-splitter:hover { background-color: #00ff00; } \
                 #browser-splitter { background-color: #0000ff; }";
    for layout in ["", "workspace-panel { margin: 4px; } "] {
        let mut h = open_with_clip(&format!("{layout}{rules}"), false);
        let detail = h.get_by_label("Detail area splitter").rect();
        let browser = h.get_by_label("Browser splitter").rect();
        let rest = fills_inside(&h, detail);
        let browser_fills = fills_inside(&h, browser);
        h.hover_at(detail.center());
        h.run();
        let hovered = fills_inside(&h, detail);
        suhina_ui::kit::native_css::set_user_sheet(None);
        assert!(rest.contains(&magenta) && rest.contains(&cyan), "{layout}strip and grip take the rules: {rest:?}");
        assert!(hovered.contains(&green) && !hovered.contains(&magenta), "{layout}and :hover: {hovered:?}");
        assert!(browser_fills.contains(&blue), "{layout}the browser's splitter takes its rule: {browser_fills:?}");
    }

    // A transparent strip leaves the gap to what is under it; without a rule the strip keeps the
    // native fill.
    let h = open_with_clip("workspace-panel { margin: 4px; }", false);
    let detail = h.get_by_label("Detail area splitter").rect();
    let native = fills_inside(&h, detail);
    drop(h);
    suhina_ui::kit::native_css::set_user_sheet(None);
    let h =
        open_with_clip("workspace-panel { margin: 4px; } #detail-splitter { background-color: transparent; }", false);
    let clear = fills_inside(&h, h.get_by_label("Detail area splitter").rect());
    suhina_ui::kit::native_css::set_user_sheet(None);
    assert!(native.contains(&live("control-background")), "the native strip: {native:?}");
    assert!(!clear.contains(&live("control-background")), "a transparent strip paints no fill: {clear:?}");
}

/// The Launcher mixer's top line is `divider#mixer-splitter` (#1453): the line it draws while the
/// pointer is over it takes `:hover`, while it is dragged `:active`, and the drag still resizes
/// the mixer.
#[test]
fn the_mixer_splitter_takes_hover_and_active_and_still_drags() {
    let (green, magenta) = (egui::Color32::from_rgb(0, 0xFF, 0), egui::Color32::from_rgb(0xFF, 0, 0xFF));
    suhina_ui::kit::native_css::set_user_sheet(Some(
        "#mixer-splitter:hover { color: #00ff00; } #mixer-splitter:active { color: #ff00ff; }".into(),
    ));
    let mut h = window(demo_app());
    h.get_by_label("Launcher view").click();
    h.run();
    let edge = h.get_by_label("Mixer height").rect().center();
    // The line across the mixer's top, wherever the drag has it.
    let lines = |h: &Harness<'static, App>, color: egui::Color32| {
        h.output().shapes.iter().any(|shape| match &shape.shape {
            egui::Shape::LineSegment { points, stroke } => {
                stroke.color == color && points[0].y == points[1].y && (points[1].x - points[0].x) > 100.0
            }
            _ => false,
        })
    };
    let at_rest = lines(&h, green) || lines(&h, magenta);
    h.hover_at(edge);
    h.run();
    let hovered = lines(&h, green);
    h.drag_at(edge);
    h.run();
    h.hover_at(edge - Vec2::new(0.0, 60.0));
    h.run();
    let active = lines(&h, magenta);
    h.drop_at(edge - Vec2::new(0.0, 60.0));
    h.run();
    let moved = h.get_by_label("Mixer height").rect().center();
    suhina_ui::kit::native_css::set_user_sheet(None);
    assert!(!at_rest, "no line while the pointer is elsewhere");
    assert!(hovered, "the hovered line takes :hover");
    assert!(active, "the dragged line takes :active");
    assert!(moved.y < edge.y - 30.0, "the drag made the mixer taller: {edge:?} to {moved:?}");
}

/// Every bundled theme gives no region a border or padding, so no region's `overflow` clip cuts
/// anything its views paint: a view that paints past its region is a view laid out in the wrong
/// box (#1336). The browser and the detail area show, in both views.
#[test]
fn no_bundled_theme_has_a_view_painting_past_its_region() {
    use suhina_ui::kit::platform::{Platform, with};
    // Windows too: Suhina draws the window's buttons there.
    for system in [Platform::HOST, Platform::Windows] {
        with(system, no_view_paints_past_its_region);
    }
}

#[allow(clippy::expect_used, clippy::unwrap_used)]
fn no_view_paints_past_its_region() {
    let themes = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("themes");
    let mut names: Vec<String> = std::fs::read_dir(&themes)
        .expect("the bundled themes")
        .filter_map(Result::ok)
        .filter(|entry| entry.path().join("theme.css").is_file())
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect();
    names.sort();
    assert!(names.len() > 5, "{names:?}");
    for name in names {
        let mut app = demo_app();
        app.set_browser_open(true);
        let mut h = window(app);
        let ctx = h.ctx.clone();
        h.state_mut().use_theme(&ctx, &name);
        h.run_steps(4);
        for view in [View::Session, View::Arrangement] {
            if h.state().view() != view {
                h.key_press(Key::Tab);
                h.run_steps(2);
            }
            suhina_ui::kit::element::overflow_cuts();
            h.run_steps(2);
            assert_eq!(suhina_ui::kit::element::overflow_cuts(), 0, "{name}, {view:?}");
        }
    }
}

/// The workspace's panels paint their own box as every element does: a border a theme gives
/// `workspace-panel` is drawn round the browser, the main view and the detail area, in the room it
/// takes, and their background under them (#1336).
#[test]
fn the_workspace_panels_draw_their_border_and_background() {
    fn rects(shape: &egui::Shape, out: &mut Vec<egui::epaint::RectShape>) {
        match shape {
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| rects(s, out)),
            egui::Shape::Rect(rect) => out.push(rect.clone()),
            _ => {}
        }
    }
    let red = egui::Color32::from_rgb(0xFF, 0, 0);
    let blue = egui::Color32::from_rgb(0, 0, 0xFF);
    let h = open_with_clip(
        "workspace-panel { border-width: 3px; border-color: #FF0000; } #panel-detail { background-color: #0000FF; }",
        false,
    );
    let mut seen = Vec::new();
    h.output().shapes.iter().for_each(|s| rects(&s.shape, &mut seen));
    let browser = h.get_by_label("Browser splitter").rect();
    let detail = h.get_by_label("Detail area splitter").rect();
    suhina_ui::kit::native_css::set_user_sheet(None);
    let borders: Vec<_> =
        seen.iter().filter(|r| r.stroke.color == red && r.stroke.width == 3.0).map(|r| r.rect).collect();
    assert_eq!(borders.len(), 3, "the browser's, the main view's and the detail area's: {borders:?}");
    assert!(borders.iter().any(|r| r.right() <= browser.left() + 0.5), "the browser's, left of its splitter");
    assert!(borders.iter().any(|r| r.top() >= detail.bottom() - 0.5), "the detail area's, under its splitter");
    assert!(
        borders.iter().any(|r| r.bottom() <= detail.top() + 0.5 && r.left() >= browser.right() - 0.5),
        "the view's"
    );
    let under = borders.iter().find(|r| r.top() >= detail.bottom() - 0.5).copied();
    assert!(seen.iter().any(|r| r.fill == blue && Some(r.rect) == under), "the detail panel's background");
}

/// The detail area's panel carries `kind="detail"`, as the guide documents: a rule on
/// `workspace-panel[kind="detail"]` paints its background (a slip had given it the splitter's kind).
#[test]
fn the_detail_panel_answers_to_its_kind() {
    fn rects(shape: &egui::Shape, out: &mut Vec<egui::epaint::RectShape>) {
        match shape {
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| rects(s, out)),
            egui::Shape::Rect(rect) => out.push(rect.clone()),
            _ => {}
        }
    }
    let blue = egui::Color32::from_rgb(0, 0, 0xFF);
    let h = open_with_clip("workspace-panel[kind=\"detail\"] { background-color: #0000FF; }", false);
    let mut seen = Vec::new();
    h.output().shapes.iter().for_each(|s| rects(&s.shape, &mut seen));
    let detail = h.get_by_label("Detail area splitter").rect();
    suhina_ui::kit::native_css::set_user_sheet(None);
    assert!(seen.iter().any(|r| r.fill == blue && r.rect.top() >= detail.bottom() - 0.5), "the detail panel's fill");
}

/// A theme that pads every region and container, gives it a border and makes it hide its
/// overflow: every view lays its children out in its content box (its box less its border and
/// padding), so no element's clip cuts anything painted in it (#1336). Each screen in turn: the
/// Launcher with a track's devices, a clip and the piano roll, stacked, the Arrangement view, the
/// File menu, the Export dialog and Settings.
#[test]
fn padded_regions_hold_their_views_inside_their_content_box() {
    use suhina_ui::kit::platform::{Platform, with};
    for system in [Platform::HOST, Platform::Windows] {
        with(system, padded_regions_hold_their_views);
    }
}

#[allow(clippy::expect_used, clippy::unwrap_used)]
fn padded_regions_hold_their_views() {
    const BOXES: &str = "application-bar, menu-bar, project-tabs, toolbar, status-bar, workspace-panel, \
        browser, session, arrangement, mixer, detail, clip-editor, piano-roll, sample-map, popup, settings, \
        dialog, start-page, plugin-manager, export, track-column, track-header, midi-tools, clip-info, \
        device-panel, device { padding: 5px; border-width: 2px; border-color: #FF00FF; overflow: hidden; }";
    let (padded, warnings) = theme::from_folder(theme::ThemeMeta::new("Padded", "#123456"), BOXES);
    assert!(warnings.is_empty(), "{warnings:?}");
    let mut app = App::new();
    app.set_session(Session::new(project_with_a_device()), &[]);
    let ctx = egui::Context::default();
    app.set_themes(&ctx, vec![suhina_ui::settings::themes::ThemeEntry { id: "padded".into(), theme: padded }], None);
    let mut h = window(app);
    let ctx = h.ctx.clone();
    h.state_mut().use_theme(&ctx, "padded");
    h.run_steps(4);
    let check = |h: &mut Harness<'static, App>, screen: &str| {
        h.run_steps(2);
        suhina_ui::kit::element::overflow_cuts();
        h.run_steps(2);
        assert_eq!(suhina_ui::kit::element::overflow_cuts(), 0, "{screen}");
    };
    check(&mut h, "the Launcher");
    h.get_by_label("Track Drums").click();
    check(&mut h, "a track's devices");
    assert!(h.query_by_label("Device Utility").is_some(), "the devices show");
    open_clip(&mut h, "Select Walk on Bass (scene 2)");
    check(&mut h, "a clip and its notes");
    let settings = suhina_ui::settings::Settings {
        device_layout: suhina_ui::settings::DeviceLayout::Stack,
        theme: "padded".into(),
        ..Default::default()
    };
    h.state_mut().set_settings(&ctx, settings.clone());
    check(&mut h, "the detail area stacked");
    h.state_mut().set_settings(&ctx, suhina_ui::settings::Settings { device_layout: Default::default(), ..settings });
    h.key_press(Key::Tab);
    check(&mut h, "the Arrangement view");
    h.get_by_label("File").click();
    check(&mut h, "the File menu");
    h.get_by_label("Export…").click();
    check(&mut h, "the Export dialog");
    assert!(h.query_by_label("File to export to").is_some(), "the Export dialog is open");
    h.key_press(Key::Escape);
    h.key_press_modifiers(Modifiers::COMMAND, Key::Comma);
    check(&mut h, "Settings");
    assert!(h.query_by_label("Settings page: Themes").is_some(), "Settings is open");
}

/// A theme that pads the detail area and its device panels: the area opens taller by that
/// padding, so a track's device panel is as tall as without it plus its own padding, whole and
/// not squeezed into a scroll (#1336).
#[test]
fn a_padded_detail_area_still_shows_a_device_panel_whole() {
    fn device_panel(css: Option<&str>) -> (egui::Rect, egui::Rect) {
        let mut app = App::new();
        app.set_session(Session::new(project_with_a_device()), &[]);
        if let Some(css) = css {
            let (padded, warnings) = theme::from_folder(theme::ThemeMeta::new("Padded", "#123456"), css);
            assert!(warnings.is_empty(), "{warnings:?}");
            let ctx = egui::Context::default();
            let entry = suhina_ui::settings::themes::ThemeEntry { id: "padded".into(), theme: padded };
            app.set_themes(&ctx, vec![entry], None);
        }
        let mut h = window(app);
        let ctx = h.ctx.clone();
        h.state_mut().use_theme(&ctx, "padded");
        h.run_steps(2);
        h.get_by_label("Track Drums").click();
        h.run_steps(4);
        let splitter = h.get_by_label("Detail area splitter").rect();
        (h.get_by_label("Device Utility").rect(), splitter)
    }
    let (plain, _) = device_panel(None);
    assert_eq!(plain.height(), suhina_ui::detail::detail_view::device_row_height());
    let css = "#panel-detail, detail { padding: 6px; } device { padding: 4px; border-width: 1px; }";
    let (padded, splitter) = device_panel(Some(css));
    assert_eq!(padded.height(), plain.height() + 10.0, "the panel grows by its own padding and border");
    assert_eq!(padded.bottom(), plain.bottom() - 12.0, "inside the panel's and the area's padding");
    assert!(padded.top() > splitter.top(), "whole under the splitter: {padded:?}, {splitter:?}");
}

/// In the stacked layout too a padded device panel grows by its border and padding, so what it
/// holds keeps its height (#1336).
#[test]
fn a_padded_device_panel_in_the_stack_grows_by_its_padding() {
    fn panel(css: &str) -> egui::Rect {
        let (themed, warnings) = theme::from_folder(theme::ThemeMeta::new("Padded", "#123456"), css);
        assert!(warnings.is_empty(), "{warnings:?}");
        let mut app = App::new();
        app.set_session(Session::new(project_with_a_device()), &[]);
        let ctx = egui::Context::default();
        app.set_themes(
            &ctx,
            vec![suhina_ui::settings::themes::ThemeEntry { id: "padded".into(), theme: themed }],
            None,
        );
        let mut h = window(app);
        let ctx = h.ctx.clone();
        h.state_mut().use_theme(&ctx, "padded");
        let mut settings = h.state().settings().clone();
        settings.device_layout = suhina_ui::settings::DeviceLayout::Stack;
        h.state_mut().set_settings(&ctx, settings);
        h.run_steps(2);
        h.get_by_label("Track Drums").click();
        h.run_steps(4);
        h.get_by_label("Device Utility").rect()
    }
    let plain = panel("device { color: #FFFFFF; }");
    let padded = panel("device { padding: 4px; border-width: 1px; }");
    assert_eq!(padded.height(), plain.height() + 10.0, "{plain:?} then {padded:?}");
}

/// A theme that pads a selected device panel more than the others: the area opens as tall as the
/// panel needs once it is selected, so the panel shows whole under the splitter (#1336).
#[test]
fn a_device_panel_padded_more_when_selected_is_still_shown_whole() {
    let css = "device { padding: 4px; } device[selected] { padding: 14px; }";
    let (themed, warnings) = theme::from_folder(theme::ThemeMeta::new("Padded", "#123456"), css);
    assert!(warnings.is_empty(), "{warnings:?}");
    let mut app = App::new();
    app.set_session(Session::new(project_with_a_device()), &[]);
    let ctx = egui::Context::default();
    app.set_themes(&ctx, vec![suhina_ui::settings::themes::ThemeEntry { id: "padded".into(), theme: themed }], None);
    let mut h = window(app);
    let ctx = h.ctx.clone();
    h.state_mut().use_theme(&ctx, "padded");
    h.run_steps(2);
    // Selecting the track selects its first device with it, so the panel is the selected one.
    h.get_by_label("Track Drums").click();
    h.run_steps(4);
    let splitter = h.get_by_label("Detail area splitter").rect();
    let panel = h.get_by_label("Device Utility").rect();
    let needs = suhina_ui::detail::detail_view::device_row_height() + 28.0;
    assert_eq!(panel.height(), needs, "the panel has the selected state's padding: {panel:?}");
    assert!(panel.top() > splitter.top(), "whole under the splitter: {panel:?}, {splitter:?}");
}

/// The detail area opens taller by the device panels' padding only: a group with many branches,
/// taller than a compact panel, does not raise it, so the height a user set for a clip's view
/// stays what it was when they switch back (#1336).
#[test]
fn a_tall_group_does_not_raise_the_padded_detail_area() {
    use suhina_engine::model::{Branch, Device, DeviceGroup, DeviceKind};
    fn splitter(group: bool) -> egui::Rect {
        let mut project = project_with_a_device();
        if group {
            let branches = (0..16)
                .map(|i| Branch {
                    devices: vec![Device::new("Utility", DeviceKind::Builtin("utility".into()))],
                    ..Branch::new(format!("B{i}"))
                })
                .collect();
            project.channels[0].devices.push(Device::group("G", DeviceGroup::with_branches(branches)));
        }
        let css = "device { padding: 4px; }";
        let (themed, warnings) = theme::from_folder(theme::ThemeMeta::new("Padded", "#123456"), css);
        assert!(warnings.is_empty(), "{warnings:?}");
        let mut app = App::new();
        app.set_session(Session::new(project), &[]);
        let ctx = egui::Context::default();
        app.set_themes(
            &ctx,
            vec![suhina_ui::settings::themes::ThemeEntry { id: "padded".into(), theme: themed }],
            None,
        );
        let mut h = window(app);
        let ctx = h.ctx.clone();
        h.state_mut().use_theme(&ctx, "padded");
        h.run_steps(2);
        h.get_by_label("Track Drums").click();
        h.run_steps(4);
        h.get_by_label("Detail area splitter").rect()
    }
    assert_eq!(splitter(true), splitter(false));
}

/// A toolbar's padding in percent, which the sheet takes on `toolbar`: the bar grows by it and its
/// buttons stay inside it, above its bottom border, as they do with padding in points (#1336).
#[test]
fn toolbar_percent_padding_keeps_the_buttons_in_the_bar() {
    fn bar(css: &str) -> (Option<egui::Rect>, egui::Rect) {
        let (padded, warnings) = theme::from_folder(theme::ThemeMeta::new("Padded", "#123456"), css);
        assert!(warnings.is_empty(), "{warnings:?}");
        let mut app = demo_app();
        let ctx = egui::Context::default();
        app.set_themes(
            &ctx,
            vec![suhina_ui::settings::themes::ThemeEntry { id: "padded".into(), theme: padded }],
            None,
        );
        let mut h = window(app);
        let ctx = h.ctx.clone();
        h.state_mut().use_theme(&ctx, "padded");
        h.run_steps(4);
        let play = h.query_by_label("Play").map(|n| n.rect());
        // The bar's bottom border: the magenta line across the window.
        fn lines(shape: &egui::Shape, found: &mut Vec<egui::Rect>) {
            match shape {
                egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| lines(s, found)),
                egui::Shape::Rect(r) if r.fill == egui::Color32::from_rgb(0xFF, 0, 0xFF) => found.push(r.rect),
                _ => {}
            }
        }
        let mut found = Vec::new();
        h.output().shapes.iter().for_each(|s| lines(&s.shape, &mut found));
        let line = found.into_iter().find(|r| r.width() > SIZE.0 * 0.5).expect("the bar's bottom border");
        (play, line)
    }
    let border = "toolbar { border-width: 0 0 3px; border-color: #FF00FF; }";
    let (_, plain) = bar(border);
    for padding in ["padding-top: 12px", "padding: 0 5%", "padding-top: 1%", "padding-top: 5%"] {
        let (play, line) = bar(&format!("{border} toolbar {{ {padding} }}"));
        let play = play.unwrap_or_else(|| panic!("{padding}: the toolbar has no Play button"));
        assert!(
            play.bottom() <= line.top() + 0.5,
            "{padding}: Play {play:?} reaches past the bar's bottom border {line:?}"
        );
    }
    // 1% of the bar's width (the window's, less its 8-point margins) above what it holds.
    let (_, one) = bar(&format!("{border} toolbar {{ padding-top: 1% }}"));
    assert!((one.top() - plain.top() - (SIZE.0 - 16.0) * 0.01).abs() < 0.5, "the bar grows by it: {plain:?} {one:?}");
}

/// A theme moves the toolbar under the views and the status bar to the top of the window: the
/// toolbar's controls are where the grid puts it and take the pointer only there (#1370).
#[test]
fn a_theme_that_moves_the_toolbar_moves_its_controls_and_their_input() {
    let h = open_with_clip("", false);
    let home = h.get_by_label("Arrangement view").rect();
    drop(h);
    let css = "window { grid-template-rows: auto auto auto auto auto minmax(0, 1fr) auto auto auto; \
               grid-template-areas: 'status status status status' 'menu menu menu menu' 'tabs tabs tabs tabs' \
               'top top top top' 'notice notice notice notice' 'left main side right' 'left detail detail right' \
               'bottom bottom bottom bottom' 'toolbar toolbar toolbar toolbar'; }";
    let mut h = open_with_clip(css, false);
    let moved = h.get_by_label("Arrangement view").rect();
    // A press where the button was does not switch the view.
    h.hover_at(home.center());
    h.step();
    press(&mut h, home.center(), true);
    press(&mut h, home.center(), false);
    h.run();
    let still_launcher = h.query_by_label("Stop Keys (scene 1)").is_some();
    h.get_by_label("Arrangement view").click();
    h.run();
    let switched = h.query_by_label("Stop Keys (scene 1)").is_none();
    suhina_ui::kit::native_css::set_user_sheet(None);
    assert!(moved.top() > home.top() + 400.0, "the toolbar lies under the views: {home:?} -> {moved:?}");
    assert!(still_launcher, "nothing of the toolbar answers where it was");
    assert!(switched, "its button works where it is");
}

#[test]
fn the_ara_tab_can_be_dragged_up_and_back_down_without_an_embedded_editor() {
    use suhina_engine::model::{Device, DeviceKind};
    let mut project = demo_project();
    project.channels[0]
        .devices
        .insert(0, Device { clip_host: true, ..Device::new("Pitch", DeviceKind::Builtin("utility".into())) });
    let mut app = App::new();
    app.set_session(Session::new(project), &[]);
    let mut h = window(app);
    h.get_by_label("Launcher view").click();
    h.run();
    h.get_by_label("Track Drums").click();
    h.run();
    h.get_by_label("ARA tab").click();
    h.run();
    let before = h.get_by_label("Detail area splitter").rect().top();
    let up = drag(&mut h, "Detail area splitter", Vec2::new(0.0, -70.0)).unwrap().top();
    let down = drag(&mut h, "Detail area splitter", Vec2::new(0.0, 40.0)).unwrap().top();
    assert!(up < before - 50.0 && down > up + 30.0, "{before} -> {up} -> {down}");
}

#[test]
fn the_ara_tab_shows_each_clip_hosts_panel_and_clip_count() {
    use suhina_engine::model::{Device, DeviceKind};
    let mut project = demo_project();
    for name in ["Tune", "Pitch"] {
        project.channels[0]
            .devices
            .insert(0, Device { clip_host: true, ..Device::new(name, DeviceKind::Builtin("utility".into())) });
    }
    let mut app = App::new();
    app.set_session(Session::new(project), &[]);
    let mut h = window(app);
    h.get_by_label("Launcher view").click();
    h.run();
    h.get_by_label("Track Drums").click();
    h.run();
    h.get_by_label("ARA tab").click();
    h.run();
    h.run();
    assert!(h.query_by_label("Device Tune").is_some(), "both hosts' panels show");
    assert!(h.query_by_label("Device Pitch").is_some());
    h.get_by_label("Tune: No clips");
    h.get_by_label("Pitch: No clips");
}
