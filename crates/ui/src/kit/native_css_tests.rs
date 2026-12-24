// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use crate::kit::element::test_el;
use egui::Vec2;
#[test]
fn native_gradients_publish_every_layer_and_their_end_colors() {
    for (image, layers, first, last) in [
        ("linear-gradient(red,blue)", 1, Color32::RED, Color32::BLUE),
        ("linear-gradient(to right, red, transparent)", 1, Color32::RED, Color32::TRANSPARENT),
        ("linear-gradient(to top right, white 0 45%, green 45% 100%)", 1, Color32::WHITE, Color32::from_rgb(0, 128, 0)),
        (
            "repeating-linear-gradient(90deg, transparent 0 21px, #e5ece7 21px 22px)",
            1,
            Color32::TRANSPARENT,
            Color32::from_rgb(0xe5, 0xec, 0xe7),
        ),
        ("linear-gradient(red, green, blue), linear-gradient(90deg, #fff3, #0008)", 2, Color32::RED, Color32::BLUE),
        (
            "radial-gradient(ellipse at 65% 45%, #29424280, transparent 70%)",
            1,
            Color32::from_rgba_unmultiplied(0x29, 0x42, 0x42, 0x80),
            Color32::TRANSPARENT,
        ),
        ("radial-gradient(circle 10px at left top, red, blue)", 1, Color32::RED, Color32::BLUE),
        (
            "conic-gradient(from 90deg at 25% 75%, red, blue 0.25turn, green 50%)",
            1,
            Color32::RED,
            Color32::from_rgb(0, 128, 0),
        ),
        ("repeating-conic-gradient(red 0 10%, blue 10% 20%)", 1, Color32::RED, Color32::BLUE),
    ] {
        let css = format!("button {{color:#34789a; background-image:{image};}}");
        prepare(&css, 800.0);
        let style = scoped(&["button".into()]).unwrap();
        assert_eq!(style.gradients.len(), layers, "{image}");
        let gradient = &style.gradients[0];
        let samples = gradient.pixel_samples(100.0);
        let close = |a: Color32, b: Color32| a.to_array().iter().zip(b.to_array()).all(|(x, y)| x.abs_diff(y) <= 2);
        assert!(close(samples[0], first), "{image}: {:?}", samples[0]);
        if !image.starts_with("repeating") {
            assert!(close(samples[1023], last), "{image}: {:?}", samples[1023]);
        } else {
            assert!(samples.iter().any(|s| close(*s, last)), "{image}");
        }
        let geometry = gradient.geometry_samples(Vec2::new(100.0, 50.0));
        assert!(geometry.iter().all(|v| v.is_finite()), "{image}");
    }
    skin::configure(&skin::Skin::default());
}
#[test]
fn native_paint_values_resolve_variables_currentcolor_em_and_media() {
    let rgba = Color32::from_rgba_unmultiplied;
    prepare_bare(
        "button { color:#123456; background-color:#abcdef80; border-color:currentColor; border-radius:4px; opacity:.7; }",
        800.0,
    );
    let style = scoped(&["toolbar".into(), "button".into()]).unwrap();
    assert_eq!(style.color, Color32::from_rgb(0x12, 0x34, 0x56));
    assert_eq!(style.background, rgba(0xab, 0xcd, 0xef, 0x80));
    assert_eq!(style.border, Color32::from_rgb(0x12, 0x34, 0x56));
    assert_eq!(style.radius, 4.0);
    assert!((style.opacity - 0.7).abs() < 1e-6);
    assert_eq!(
        style.authored,
        Authored {
            color: true,
            background: true,
            border: true,
            font_size: false,
            radius: true,
            accent: false,
            border_width: false,
            box_shadow: false
        }
    );
    prepare_bare(
        ":root { --ink:#2468ac; } toolbar { color:var(--ink); font-size:12px; } button { font-size:1.5em; border-radius:.25em; box-shadow:inset 0 1px 2px -1px #fff4, 1px 2px 3px currentColor; text-shadow:0 1px 1px #000a; }",
        800.0,
    );
    let style = scoped(&["toolbar".into(), "button".into()]).unwrap();
    assert_eq!(style.color, Color32::from_rgb(0x24, 0x68, 0xac));
    assert_eq!(style.font_size, 18.0);
    assert_eq!(style.radius, 4.5);
    assert_eq!(style.shadows.len(), 2);
    assert_eq!(style.text_shadows.len(), 1);
    assert!(style.authored.color && style.authored.font_size);
    for (width, expected) in
        [(800.0, Color32::from_rgb(0x0c, 0x22, 0x38)), (600.0, Color32::from_rgb(0x65, 0x43, 0x21))]
    {
        prepare_bare(
            "toolbar { font-size:12px; color:rgba(12, 34, 56, .5); } @media (max-width:700px) { button { color:#654321; } }",
            width,
        );
        let style = scoped(&["toolbar".into(), "button".into()]).unwrap();
        assert_eq!(style.color.to_srgba_unmultiplied()[..3], expected.to_srgba_unmultiplied()[..3], "{width}");
    }
    skin::configure(&skin::Skin::default());
}

#[test]
fn unsupported_declarations_are_skipped_and_the_rest_of_the_sheet_applies() {
    for css in [
        "button { color:red; background-image:radial-gradient(in oklch, blue, green); }",
        "button { color:red; filter:blur(2px); }",
    ] {
        prepare(css, 800.0);
        let actual = scoped(&["button".into()]).unwrap();
        assert!(actual.authored.color, "{css}");
        assert_eq!(actual.color, Color32::RED, "{css}");
        assert!(!actual.has_gradient(), "{css}");
        assert!(!inspect(css).unwrap().is_empty(), "{css}");
    }
    // A variable that does not make a valid color makes the property unset, as in CSS:
    // the color is inherited, not the earlier declaration's.
    prepare(":root { --ink:color-mix(in lab, red, blue); } button { color:red; color:var(--ink); }", 800.0);
    assert_ne!(scoped(&["button".into()]).unwrap().color, Color32::RED);
    // A sheet that cannot be parsed at all keeps the last working styles.
    prepare("button { color:blue; }", 800.0);
    let _ = scoped(&["button".into()]);
    let deep = format!("button {{ color:red; }} {}", "@media (min-width:1px) {".repeat(20));
    prepare(&deep, 800.0);
    ENGINE.with(|engine| assert!(engine.borrow().native.is_some(), "the previous sheet stays"));
    skin::configure(&skin::Skin::default());
}

#[test]
fn native_states_live_reload_and_compatibility_switch_keep_stable_keys() {
    let nodes = vec![
        StyleNode {
            key: 1,
            parent: None,
            element: crate::kit::element::TOOLBAR,
            id: None,
            state: 0,
            attributes: Vec::new(),
            sheet: 0,
        },
        StyleNode {
            key: 2,
            parent: Some(0),
            element: crate::kit::element::BUTTON,
            id: None,
            state: 0,
            attributes: Vec::new(),
            sheet: 0,
        },
    ];
    prepare_bare(
        "toolbar { color:#112233; } toolbar:hover { color:#445566; } #control-play { box-shadow:0 1px; }",
        800.0,
    );
    ENGINE.with(|engine| engine.borrow_mut().nodes = nodes.clone());
    // Nothing was painted from a style of its own, so no other frame is needed.
    assert_eq!(finish_tree(0.0), (false, false));
    ENGINE.with(|engine| assert_eq!(engine.borrow().values[&2].color, Color32::from_rgb(0x11, 0x22, 0x33)));
    assert_eq!(finish_tree(0.1), (false, false), "unchanged scopes must use the retained result");
    ENGINE.with(|engine| engine.borrow_mut().nodes[1].state = 1);
    assert_eq!(finish_tree(0.2), (false, false));
    ENGINE.with(|engine| {
        let engine = engine.borrow();
        assert_eq!(engine.values[&2].color, Color32::from_rgb(0x44, 0x55, 0x66));
    });
    for source in [
        "button { color:#abcdef; }",
        "button { color:#abcdef; background-image:radial-gradient(in oklch, red, blue); }",
        "button { color:#abcdef; }",
    ] {
        prepare_bare(source, 800.0);
        ENGINE.with(|engine| engine.borrow_mut().nodes = nodes.clone());
        assert_eq!(finish_tree(0.3), (false, false));
        ENGINE.with(|engine| {
            let engine = engine.borrow();
            assert_eq!(engine.values[&2].color, Color32::from_rgb(0xab, 0xcd, 0xef), "{source}");
            assert!(engine.native.is_some());
            assert_eq!(engine.values.len(), 2);
        });
    }
    skin::configure(&skin::Skin::default());
}
/// Styles of the `device-control` scopes named `cutoff` in two device panels, with the
/// first panel given `device` as its own sheet.
fn device_controls(theme: &str, device: &str, user: Option<&str>) -> (Computed, Computed, Computed) {
    prepare(theme, 800.0);
    set_user_sheet(user.map(Arc::from));
    let ctx = egui::Context::default();
    let mut styles = None;
    for _ in 0..3 {
        ctx.run_ui(egui::RawInput::default(), |ui| {
            let _frame = frame(ui);
            let _window = test_el("window").enter();
            let mut found = Vec::new();
            for panel in ["track-1-device-0", "track-1-device-1"] {
                let sheet = panel.ends_with('0').then_some(device);
                let _panel = test_el("device-panel").id(panel).sheet(sheet).enter();
                let control = test_el("device-control").id("cutoff").enter();
                found.push(control.style().unwrap());
            }
            let browser = test_el("browser").enter();
            found.push(browser.style().unwrap());
            if let [a, b, browser] = found.as_slice() {
                styles = Some((a.clone(), b.clone(), browser.clone()));
            }
        })
        .textures_delta
        .clear();
    }
    set_user_sheet(None);
    skin::configure(&skin::Skin::default());
    styles.unwrap()
}

/// A sheet asks for the variant's declared color scheme with `prefers-color-scheme` and
/// `light-dark()`, and its answers change when the scheme does: a device panel picks its artwork.
#[test]
fn a_sheet_follows_the_variants_declared_color_scheme() {
    let device = "@media (prefers-color-scheme: light) { #cutoff { display: none; } } \
                  #cutoff { color: light-dark(#ffffff, #000000); }";
    let ctx = egui::Context::default();
    let mut seen = Vec::new();
    for light in [false, true, false] {
        skin::configure(&skin::Skin { css: Some(Arc::from("")), light, ..Default::default() });
        let mut style = None;
        for _ in 0..3 {
            ctx.run_ui(egui::RawInput::default(), |ui| {
                let _frame = frame(ui);
                let _window = test_el("window").enter();
                let _panel = test_el("device-panel").id("track-1-device-0").sheet(Some(device)).enter();
                style = test_el("device-control").id("cutoff").enter().style();
            })
            .textures_delta
            .clear();
        }
        let style = style.expect("a style");
        seen.push((style.keyword(Property::Display), style.color));
    }
    skin::configure(&skin::Skin::default());
    let (white, black) = (Color32::WHITE, Color32::BLACK);
    assert_eq!(seen, [(None, black), (Some("none"), white), (None, black)]);
}

/// A drop-down's list takes `popup` as the drop-down sees it, so a device panel's sheet frames
/// the lists of its own drop-downs, and another panel's keep the theme's.
#[test]
fn a_device_sheet_frames_its_own_drop_downs_lists() {
    prepare("popup { background-color: #102030; }", 800.0);
    let ctx = egui::Context::default();
    let mut menus = Vec::new();
    for _ in 0..3 {
        menus.clear();
        ctx.run_ui(egui::RawInput::default(), |ui| {
            let _frame = frame(ui);
            let _window = test_el("window").enter();
            for panel in ["track-1-device-0", "track-1-device-1"] {
                let sheet = panel.ends_with('0').then_some("popup { background-color: #ff8000; radius: 6px; }");
                let _panel = test_el("device-panel").id(panel).sheet(sheet).enter();
                let _dropdown = crate::kit::element::DROPDOWN.enter();
                menus.push(crate::kit::style_class::popup_in_scope());
            }
        })
        .textures_delta
        .clear();
    }
    skin::configure(&skin::Skin::default());
    let own = menus[0].clone().expect("the panel's own list");
    assert_eq!((own.background, own.authored.radius), (Color32::from_rgb(0xff, 0x80, 0x00), true));
    let other = menus[1].clone().expect("the theme's list");
    assert_eq!((other.background, other.authored.radius), (Color32::from_rgb(0x10, 0x20, 0x30), false));
    // What egui frames the list with.
    let mut visuals = egui::Visuals::dark();
    crate::kit::style_class::apply_menu(&own, &mut visuals);
    assert_eq!(visuals.window_fill, Color32::from_rgb(0xff, 0x80, 0x00));
    assert_eq!(visuals.menu_corner_radius, egui::CornerRadius::same(6));
}

#[test]
fn a_device_sheet_styles_its_own_panel_by_control_id_and_never_leaks() {
    let (styled, other, browser) = device_controls(
        "device-control { color: #102030; }",
        "#cutoff { color: #ff0000; accent-color: #0000ff; } browser { color: #00ff00; }",
        None,
    );
    assert_eq!(styled.color, Color32::from_rgb(255, 0, 0), "the device sheet wins over the theme");
    assert!(styled.authored.accent);
    assert_eq!(styled.accent, Color32::from_rgb(0, 0, 255));
    assert_eq!(other.color, Color32::from_rgb(0x10, 0x20, 0x30), "another device keeps the theme");
    assert!(!other.authored.accent);
    assert_ne!(browser.color, Color32::from_rgb(0, 255, 0), "a device sheet stays inside its panel");
}

#[test]
fn the_user_sheet_wins_over_device_and_theme_and_runs_without_a_theme_sheet() {
    let (styled, other, _) = device_controls(
        "device-control { color: #102030; }",
        "#cutoff { color: #ff0000 !important; }",
        Some("#cutoff { color: #abcdef; }"),
    );
    assert_eq!(styled.color, Color32::from_rgb(0xab, 0xcd, 0xef), "user beats even device !important");
    assert_eq!(other.color, Color32::from_rgb(0xab, 0xcd, 0xef));
    // No theme sheet at all: device and user sheets still apply.
    let (styled, other, _) = device_controls("", "#cutoff { color: #ff0000; }", None);
    assert_eq!(styled.color, Color32::from_rgb(255, 0, 0));
    assert!(!other.authored.color, "unstyled parts keep the application theme");
}
#[test]
fn gloss_surfaces_have_opaque_bases_and_sheet_overlays_preserve_native_fills() {
    prepare(include_str!("../../tests/fixtures/dark-gloss.css"), 1138.0);
    for class in ["session", "arrangement", "browser", "detail", "device-panel", "mixer", "button"] {
        let style = scoped(&[class.into()]).unwrap();
        assert!(style.authored.background, "{class} has no explicit base");
        assert_eq!(style.background.a(), 255, "{class} exposes the desktop");
        assert!(style.has_gradient(), "{class} lost its gradient");
    }
    for css in
        [include_str!("../../tests/fixtures/dark-gloss.css"), include_str!("../../themes/suhina-sheet/theme.css")]
    {
        prepare(css, 1138.0);
        for class in ["track-header", "track-name"] {
            let style = scoped(&[class.into()]).unwrap();
            assert!(!style.authored.background, "{class} overlay replaces the native fill");
            assert!(style.has_gradient());
        }
    }
    prepare(include_str!("../../themes/suhina-meadow/theme.css"), 1138.0);
    for class in ["window", "application-bar", "mixer", "track-header", "track-name"] {
        assert_eq!(scoped(&[class.into()]).unwrap().background.a(), 0, "Meadow's deliberate transparency changed");
    }
    skin::configure(&skin::Skin::default());
}
#[test]
fn responsive_workspace_and_toolbar_survive_resize() {
    let css = include_str!("../../tests/fixtures/responsive-theme.css");
    prepare(css, 1138.0);
    let ctx = egui::Context::default();
    for size in
        [Vec2::new(1138.0, 1032.0), Vec2::new(1138.0, 1032.0), Vec2::new(800.0, 700.0), Vec2::new(1138.0, 1032.0)]
    {
        ctx.run_ui(
            egui::RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, size)), ..Default::default() },
            |ui| {
                let _frame = frame(ui);
                let _window = test_el("window").enter();
                {
                    let _toolbar = test_el("toolbar").enter();
                    for name in ["transport", "position", "performance", "mapping"] {
                        let _module = test_el("toolbar-module").id(name).enter();
                        let _button = test_el("button").enter();
                    }
                }
                let items: Vec<_> =
                    [("transport", 100.0), ("position", 100.0), ("performance", 80.0), ("mapping", 60.0)]
                        .into_iter()
                        .map(|(id, width)| row::Item::named("toolbar-module", id).width(width).height(56.0))
                        .collect();
                let laid = row::row(&row::Bar::new("toolbar", Vec2::new(size.x, 56.0)), &items).unwrap();
                assert_eq!(laid.items[2].is_some(), size.x > 1000.0);
                assert_eq!(laid.items[3].is_some(), size.x > 820.0);
                let mut input = full_window(Vec2::new(size.x, size.y));
                input.browser = None;
                input.regions[Region::Browser as usize] = None;
                let layout = window(&input).unwrap();
                assert!(layout.rect(Region::Browser).is_none());
                assert_eq!(layout.rect(Region::Detail).unwrap().height(), if size.y <= 760.0 { 150.0 } else { 200.0 });
                {
                    let _main = test_el("workspace-panel").id("panel-main").enter();
                    let _view = test_el("arrangement").enter();
                }
                {
                    let _detail = test_el("workspace-panel").id("panel-detail").enter();
                    let _editor = test_el("clip-editor").enter();
                }
            },
        )
        .textures_delta
        .clear();
    }
    skin::configure(&skin::Skin::default());
}
#[test]
fn color_and_resize_restyle_retained_tree_and_preserve_author_colors() {
    prepare(
        "button { background-color:currentColor; } browser { color:#123456; } @media (max-width:600px) { browser { color:#654321; } }",
        800.0,
    );
    let ctx = egui::Context::default();
    for (pass, width) in [(0, 800.0), (1, 800.0), (2, 500.0)] {
        let text_primary = Color32::from_rgba_unmultiplied(24, 48, 72, 80 + pass * 40);
        set_colors(&[("text-primary".to_owned(), text_primary)].into());
        ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(width, 600.0))),
                ..Default::default()
            },
            |ui| {
                let _frame = frame(ui);
                if pass > 0 {
                    ENGINE.with(|engine| {
                        let engine = engine.borrow();
                        assert!(engine.native.is_some(), "live edit discarded the native style engine");
                        assert!(!engine.values.is_empty(), "live edit forced per-control fallback documents");
                    });
                }
                let _window = test_el("window").enter();
                {
                    let _button = test_el("button").enter();
                }
                {
                    let _browser = test_el("browser").enter();
                }
            },
        )
        .textures_delta
        .clear();
        ENGINE.with(|engine| {
            let engine = engine.borrow();
            let button = engine.nodes.iter().find(|node| node.element.name() == "button").unwrap();
            assert_eq!(engine.values[&button.key].background, text_primary);
            let browser = engine.nodes.iter().find(|node| node.element.name() == "browser").unwrap();
            let expected =
                if width > 600.0 { Color32::from_rgb(0x12, 0x34, 0x56) } else { Color32::from_rgb(0x65, 0x43, 0x21) };
            assert_eq!(engine.values[&browser.key].color, expected);
            assert!(!engine.styles_changed);
        });
    }
    set_colors(&theme::Colors::new());
    skin::configure(&skin::Skin::default());
}
#[test]
#[ignore = "manual timing comparison for live color edits"]
fn measure_primary_color_edits() {
    let css = include_str!("../../themes/suhina-sheet/theme.css");
    prepare(css, 800.0);
    let ctx = egui::Context::default();
    let mut samples = Vec::new();
    for sample in 0..62 {
        let text_primary = Color32::from_rgba_unmultiplied(40, 60, 50, 100 + sample);
        set_colors(&[("text-primary".to_owned(), text_primary)].into());
        let start = std::time::Instant::now();
        ctx.run_ui(egui::RawInput::default(), |ui| {
            let _frame = frame(ui);
            let _window = test_el("window").enter();
            for class in ["toolbar", "browser", "session", "mixer", "settings"] {
                let _scope = test_el(class).enter();
                for _ in 0..8 {
                    let _button = test_el("button").enter();
                }
            }
        })
        .textures_delta
        .clear();
        if sample > 1 {
            samples.push(start.elapsed().as_secs_f64() * 1000.0);
        }
    }
    samples.sort_by(f64::total_cmp);
    eprintln!("primary color edit: median {:.3} ms, max {:.3} ms", samples[30], samples[59]);
    set_colors(&theme::Colors::new());
    skin::configure(&skin::Skin::default());
}
/// A color of the theme's color map reaches the sheet's `var()` and the root's variables from
/// the next frame, through the base tier. Every edit resets the styles: the base sheet reads the
/// colors, and the root's variables and the scopes' must follow them (#1448).
#[test]
fn a_color_map_edit_reaches_the_sheet_and_the_root() {
    prepare("browser { color: var(--accent); background-color: white; }", 800.0);
    let stack = ["browser".into()];
    assert_eq!(scoped(&stack).unwrap().color, crate::kit::theme::studio("accent"));
    let accent = Color32::from_rgb(10, 30, 70);
    set_colors(&[("accent".to_owned(), accent)].into());
    prepare("browser { color: var(--accent); background-color: white; }", 800.0);
    assert_eq!(scoped(&stack).unwrap().color, accent);
    assert_eq!(root_color("--accent"), Some(accent));
    // The theme's own `:root` beats its color map.
    prepare(":root { --accent: #102030; } browser { color: var(--accent); }", 800.0);
    assert_eq!(scoped(&stack).unwrap().color, Color32::from_rgb(0x10, 0x20, 0x30));
    assert_eq!(root_color("--accent"), Some(Color32::from_rgb(0x10, 0x20, 0x30)));
    set_colors(&theme::Colors::new());
    skin::configure(&skin::Skin::default());
}
fn prepare(css: &str, width: f32) {
    prepare_with(css, width, true);
}

/// [`prepare`] with no base sheet under the theme's: for a test of what a rule alone does, such as
/// an element inheriting a color its region's rule gives.
fn prepare_bare(css: &str, width: f32) {
    prepare_with(css, width, false);
}

fn prepare_with(css: &str, width: f32, base: bool) {
    let ctx = egui::Context::default();
    let s = skin::Skin { css: Some(Arc::from(css)), base, ..Default::default() };
    skin::configure(&s);
    ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(width, 600.0))),
            ..Default::default()
        },
        |ui| begin_frame(ui),
    )
    .textures_delta
    .clear();
}
#[test]
fn a_user_sheet_or_variant_that_does_not_parse_resets_the_styles_once() {
    let broken: Arc<str> = Arc::from("button { content: \"open\n }");
    assert!(Sheet::parse(&broken).is_err());
    let ctx = egui::Context::default();
    let frame = |user: Option<Arc<str>>, variant: Option<Arc<str>>| {
        skin::configure(&skin::Skin {
            css: Some(Arc::from("button { color: #123456; }")),
            variant,
            ..Default::default()
        });
        set_user_sheet(user);
        ctx.run_ui(Default::default(), |ui| begin_frame(ui)).textures_delta.clear();
        style_epoch()
    };
    frame(None, None);
    for (user, variant) in [(Some(Arc::clone(&broken)), None), (None, Some(Arc::clone(&broken)))] {
        let first = frame(user.clone(), variant.clone());
        assert_eq!(frame(user.clone(), variant.clone()), first, "the same broken text is not taken again");
        assert_eq!(frame(user, variant), first);
        frame(None, None);
    }
    // The working user sheet stays when a broken one follows it.
    let working: Arc<str> = Arc::from("button { color: #abcdef; }");
    frame(Some(working), None);
    frame(Some(Arc::clone(&broken)), None);
    assert_eq!(scoped(&["button".into()]).unwrap().color, Color32::from_rgb(0xab, 0xcd, 0xef));
    set_user_sheet(None);
    skin::configure(&skin::Skin::default());
}

#[test]
fn a_variant_s_values_paint_over_the_theme_s_own_and_registered_defaults_apply() {
    let css = "@property --ink { syntax: \"<color>\"; initial-value: #010203; }\n\
               :root { --edge: #445566; } browser { color: var(--ink); border-color: var(--edge); }";
    let ctx = egui::Context::default();
    let run = |variant: Option<&str>| {
        skin::configure(&skin::Skin {
            css: Some(Arc::from(css)),
            variant: variant.map(Arc::from),
            ..Default::default()
        });
        ctx.run_ui(Default::default(), |ui| begin_frame(ui)).textures_delta.clear();
        scoped(&["window".into(), "browser".into()]).unwrap()
    };
    let own = run(None);
    assert_eq!(own.color, Color32::from_rgb(1, 2, 3), "the registered initial value");
    assert_eq!(own.border, Color32::from_rgb(0x44, 0x55, 0x66));
    let chosen = run(Some(":root { --ink: #ABCDEF; --edge: #102030; }"));
    assert_eq!(chosen.color, Color32::from_rgb(0xAB, 0xCD, 0xEF));
    assert_eq!(chosen.border, Color32::from_rgb(0x10, 0x20, 0x30), "the variant wins over the theme's :root");
    skin::configure(&skin::Skin::default());
}

#[test]
fn native_engine_resolves_variables_layers_calc_and_media() {
    prepare(
        "@layer base,custom; @layer base { browser { color:red; }} @layer custom { :root { --ink:rgb(10 20 30); } browser { color:var(--ink); font-size:calc(10px + 2px); }} @media (max-width:500px) { browser { color:rgb(30 40 50); }}",
        800.0,
    );
    let values = scoped(&["window".into(), "browser".into()]).unwrap();
    assert_eq!(values.color, Color32::from_rgb(10, 20, 30));
    assert!((values.font_size - 12.0).abs() < 0.1);
    prepare("@media (max-width:500px) { browser { color:rgb(30 40 50); }}", 400.0);
    assert_eq!(scoped(&["browser".into()]).unwrap().color, Color32::from_rgb(30, 40, 50));
    skin::configure(&skin::Skin::default());
}
#[test]
fn taffy_grid_changes_real_module_rectangles_and_hidden_modules() {
    prepare(
        "toolbar { display:grid; grid-template-columns:80px 120px; gap:10px; } #tempo { width:auto; } #transport { width:auto; } #mapping { display:none; }",
        800.0,
    );
    let items: Vec<_> = [("tempo", 62.0), ("transport", 86.0), ("mapping", 64.0)]
        .into_iter()
        .map(|(id, width)| row::Item::named("toolbar-module", id).width(width).height(32.0))
        .collect();
    let laid = row::row(&row::Bar::new("toolbar", Vec2::new(400.0, 32.0)), &items).unwrap();
    assert!(laid.items[2].is_none(), "hidden");
    let [tempo, transport] = [laid.items[0].unwrap(), laid.items[1].unwrap()];
    // The toolbar's padding of the user-agent sheet, then the theme's grid.
    assert!((tempo.width() - 80.0).abs() < 0.1, "{tempo:?}");
    assert!((transport.left() - tempo.right() - 10.0).abs() < 0.1, "{transport:?}");
    skin::configure(&skin::Skin::default());
}
#[test]
fn retained_scopes_match_siblings_and_keep_named_track_identity() {
    prepare(
        "mixer[data-object=track-2] { color:rgb(10 20 30); } mixer + mixer { background-color:rgb(40 50 60); }",
        800.0,
    );
    let ctx = egui::Context::default();
    for pass in 0..4 {
        let order = if pass < 2 { [1, 2] } else { [2, 1] };
        ctx.run_ui(egui::RawInput::default(), |ui| {
            let _frame = frame(ui);
            let _window = test_el("window").enter();
            let _session = test_el("session").enter();
            for (index, track) in order.iter().enumerate() {
                let entered = test_el("mixer").id(&format!("track-{track}")).enter();
                if pass > 0 && *track == 2 {
                    assert_eq!(entered.color(), Color32::from_rgb(10, 20, 30));
                }
                if (pass == 1 || pass == 3) && index == 1 {
                    let own = super::super::style_class::surface_or(Color32::TRANSPARENT);
                    assert_eq!(own, Color32::from_rgb(40, 50, 60));
                }
            }
        })
        .textures_delta
        .clear();
    }
    skin::configure(&skin::Skin::default());
}
#[test]
fn disabled_state_uses_the_native_response_without_changing_its_id() {
    prepare("button:disabled { background-color:rgb(50 60 70); }", 800.0);
    let ctx = egui::Context::default();
    let mut previous_id = None;
    for pass in 0..2 {
        ctx.run_ui(egui::RawInput::default(), |ui| {
            let _frame = frame(ui);
            let _window = test_el("window").enter();
            let response = ui.add_enabled(false, egui::Button::new("Disabled"));
            let button = test_el("button").response(&response).enter();
            if let Some(id) = previous_id {
                assert_eq!(response.id, id);
            }
            previous_id = Some(response.id);
            assert!(!response.enabled());
            if pass == 1 {
                assert_eq!(button.background(), Color32::from_rgb(50, 60, 70));
            }
        })
        .textures_delta
        .clear();
    }
    skin::configure(&skin::Skin::default());
}
#[test]
fn computed_linear_gradients_publish_their_real_rgba_pixels_and_reuse_textures() {
    prepare("browser { background-image:linear-gradient(90deg in srgb, rgb(255 0 0 / 0), blue); }", 800.0);
    let style = scoped(&["browser".into()]).unwrap();
    ENGINE.with(|engine| assert!(engine.borrow().native.is_some()));
    assert_eq!(style.gradients.len(), 1);
    let ctx = egui::Context::default();
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
        let rect = Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(200.0, 40.0));
        assert!(background_with(ui.painter(), rect, &style));
        assert!(background_with(ui.painter(), rect, &style));
    });
    let ramps: Vec<_> = output
        .textures_delta
        .set
        .values()
        .flat_map(|deltas| deltas.iter())
        .filter(|delta| delta.image.resolution() == [1024, 1])
        .collect();
    assert_eq!(ramps.len(), 1);
    let egui::ImageData::Color(image) = &ramps[0].image;
    let midpoint = image.pixels()[512].to_srgba_unmultiplied();
    assert_eq!(midpoint[0], 0, "CSS alpha interpolation is premultiplied");
    assert!(midpoint[2] > 250);
    assert!((127..=129).contains(&midpoint[3]));
    assert_eq!(image.pixels()[1023], Color32::BLUE);
    output.textures_delta.clear();
    skin::configure(&skin::Skin::default());
}
#[test]
fn radial_and_conic_gradients_publish_spatial_pixels_at_the_authored_origin() {
    for (css, red, blue) in [
        (
            "browser { background-image:radial-gradient(circle 20px at 25% 75%, red 0 99%, blue 100%); }",
            (64, 191),
            (255, 0),
        ),
        (
            "browser { background-image:conic-gradient(from 90deg at 50% 50%, red 0deg 90deg, blue 90deg 360deg); }",
            (224, 160),
            (128, 0),
        ),
        (
            "browser { background-image:repeating-radial-gradient(circle 20px at 50% 50%, red 0 50%, blue 50% 100%); }",
            (128, 128),
            (147, 128),
        ),
    ] {
        prepare(css, 800.0);
        let style = scoped(&["browser".into()]).unwrap();
        assert_eq!(style.gradients.len(), 1);
        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let rect = Rect::from_min_size(egui::Pos2::ZERO, Vec2::splat(256.0));
            assert!(background_with(ui.painter(), rect, &style));
            assert!(background_with(ui.painter(), rect, &style));
        });
        let images: Vec<_> = output
            .textures_delta
            .set
            .values()
            .flat_map(|d| d.iter())
            .filter(|d| d.image.resolution() == [256, 256])
            .collect();
        assert_eq!(images.len(), 1, "spatial textures are cached");
        let egui::ImageData::Color(image) = &images[0].image;
        assert_eq!(image.pixels()[red.1 * 256 + red.0], Color32::RED, "{css}");
        assert_eq!(image.pixels()[blue.1 * 256 + blue.0], Color32::BLUE, "{css}");
        output.textures_delta.clear();
    }
    skin::configure(&skin::Skin::default());
}
#[test]
fn keyframes_advance_with_the_clock_and_the_motion_setting_suppresses_them() {
    let css = "browser { color:red; animation:ink 1s linear forwards; } @keyframes ink { from {color:red;} to {color:blue;} }";
    for motion in [true, false] {
        prepare(css, 800.0);
        let ctx = egui::Context::default();
        let mut colors = Vec::new();
        for time in [0.0, 0.5, 1.1] {
            ctx.run_ui(
                egui::RawInput {
                    time: Some(time),
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(800.0, 600.0))),
                    ..Default::default()
                },
                |ui| {
                    let _frame = frame_with_motion(ui, motion);
                    let _browser = test_el("browser").enter();
                },
            )
            .textures_delta
            .clear();
            colors.push(ENGINE.with(|engine| {
                let engine = engine.borrow();
                let key = engine.nodes.iter().find(|n| n.element.name() == "browser").unwrap().key;
                engine.values[&key].color
            }));
        }
        if motion {
            assert!(colors[1].to_array()[0] > 20 && colors[1].to_array()[2] > 20, "{colors:?}");
            assert_eq!(colors[2], Color32::BLUE);
        } else {
            assert_eq!(colors, [Color32::RED; 3]);
            assert!(ENGINE.with(|engine| engine.borrow().motions.values().all(|m| m.running.is_empty())));
        }
    }
    skin::configure(&skin::Skin::default());
}
#[test]
fn native_state_change_starts_a_transition() {
    prepare(
        "button { background-color:red; transition:background-color 1s linear; } button:disabled { background-color:blue; }",
        800.0,
    );
    let ctx = egui::Context::default();
    let mut colors = Vec::new();
    for (index, time) in [0.0, 0.1, 0.6, 1.2].into_iter().enumerate() {
        ctx.run_ui(
            egui::RawInput {
                time: Some(time),
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(800.0, 600.0))),
                ..Default::default()
            },
            |ui| {
                let _frame = frame(ui);
                let response = ui.add_enabled(index == 0, egui::Button::new("Native state"));
                let _scope = test_el("button").response(&response).enter();
            },
        )
        .textures_delta
        .clear();
        colors.push(ENGINE.with(|engine| {
            let engine = engine.borrow();
            let key = engine.nodes.iter().find(|n| n.element.name() == "button").unwrap().key;
            engine.values[&key].background
        }));
    }
    assert_eq!(colors[0], Color32::RED);
    assert!(colors[2].to_array()[0] > 20 && colors[2].to_array()[2] > 20, "{colors:?}");
    assert_eq!(colors[3], Color32::BLUE);
    skin::configure(&skin::Skin::default());
}
#[test]
fn computed_inset_shadow_uses_current_color_and_reuses_its_texture() {
    prepare("browser { color:rgb(120 30 180); box-shadow:inset 8px 0 0 0 currentColor; }", 800.0);
    let style = scoped(&["browser".into()]).unwrap();
    assert_eq!(style.shadows.len(), 1);
    let ctx = egui::Context::default();
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
        let rect = Rect::from_min_size(egui::Pos2::ZERO, Vec2::splat(40.0));
        assert!(background_with(ui.painter(), rect, &style));
        assert!(background_with(ui.painter(), rect, &style));
    });
    let images: Vec<_> = output
        .textures_delta
        .set
        .iter()
        .filter(|(id, _)| **id != egui::TextureId::default())
        .flat_map(|(_, deltas)| deltas.iter())
        .map(|d| d.image.clone())
        .collect();
    output.textures_delta.clear();
    assert_eq!(images.len(), 1);
    let egui::ImageData::Color(image) = &images[0];
    assert_eq!(
        image.pixels()[(image.height() / 2) * image.width() + image.width() / 16],
        Color32::from_rgb(120, 30, 180)
    );
    assert_eq!(image.pixels()[(image.height() / 2) * image.width() + image.width() / 2].a(), 0);
    output.textures_delta.clear();
    skin::configure(&skin::Skin::default());
}
#[test]
fn keyframe_only_properties_are_applied_without_a_static_declaration() {
    prepare(
        "browser { animation:ink 1s linear forwards; } @keyframes ink { from {color:red;} to {color:blue;} }",
        800.0,
    );
    let ctx = egui::Context::default();
    for time in [0.0, 1.1] {
        ctx.run_ui(
            egui::RawInput {
                time: Some(time),
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(800.0, 600.0))),
                ..Default::default()
            },
            |ui| {
                let _frame = frame(ui);
                let _scope = test_el("browser").enter();
            },
        )
        .textures_delta
        .clear();
    }
    ENGINE.with(|engine| {
        let engine = engine.borrow();
        let key = engine.nodes.iter().find(|n| n.element.name() == "browser").unwrap().key;
        assert!(engine.values[&key].authored.color);
        assert_eq!(engine.values[&key].color, Color32::BLUE);
    });
    skin::configure(&skin::Skin::default());
}
/// A splitter drag changes a panel's content size every frame: the window is laid out once for
/// each, not probed again for which panels follow their splitters.
#[test]
fn dragging_a_splitter_lays_the_window_out_once_a_frame() {
    prepare("#panel-browser { width: 248px; }", 800.0);
    let lays = || super::window::LAYS.with(std::cell::Cell::get);
    let mut input = full_window(Vec2::new(800.0, 600.0));
    let before = lays();
    let first = window(&input).unwrap();
    assert_eq!(lays() - before, 4, "the layout, the shape's and a probe for each panel");
    for (step, height) in [130.0, 140.0, 150.0].into_iter().enumerate() {
        input.set(Region::Detail, [None, Some(height)]);
        let before = lays();
        let laid = window(&input).unwrap();
        assert_eq!(lays() - before, 1, "frame {step} of the drag");
        assert_eq!((laid.browser_follows, laid.detail_follows), (first.browser_follows, first.detail_follows));
        assert_eq!(laid.rect(Region::Detail).unwrap().height(), height, "the detail area follows the drag");
    }
    // Another window size, or another set of regions, probes again.
    let before = lays();
    input.size = Vec2::new(900.0, 600.0);
    let wider = window(&input).unwrap();
    assert_eq!(lays() - before, 4);
    assert!(!wider.browser_follows && wider.detail_follows, "{wider:?}");
    skin::configure(&skin::Skin::default());
}
#[test]
fn unrelated_css_preserves_native_colors_font_sizes_and_corner_defaults() {
    let mut seen = None;
    painted("browser { color:rgb(10 20 30); }", |_| {
        let mixer = {
            let mixer = test_el("mixer").enter();
            (mixer.color() != Color32::from_rgb(10, 20, 30), mixer.font_size_or(9.0), mixer.radius_or(4.0))
        };
        let browser = test_el("browser").enter().color();
        seen = Some((mixer, browser));
    });
    assert_eq!(seen, Some(((true, 9.0, 4.0), Color32::from_rgb(10, 20, 30))));
}

/// Runs `paint` inside the window for a few frames with `css`, so element ids resolve, and
/// returns the last frame's shapes.
fn painted(css: &str, mut paint: impl FnMut(&mut egui::Ui)) -> Vec<egui::epaint::ClippedShape> {
    prepare(css, 800.0);
    let ctx = egui::Context::default();
    let mut shapes = Vec::new();
    for _ in 0..3 {
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(800.0, 600.0))),
                ..Default::default()
            },
            |ui| {
                let _frame = frame(ui);
                let _window = test_el("window").enter();
                paint(ui);
            },
        );
        output.textures_delta.clear();
        shapes = std::mem::take(&mut output.shapes);
    }
    skin::configure(&skin::Skin::default());
    shapes
}

fn rects(shapes: &[egui::epaint::ClippedShape]) -> Vec<egui::epaint::RectShape> {
    shapes
        .iter()
        .filter_map(|shape| match &shape.shape {
            egui::Shape::Rect(rect) => Some(rect.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn a_level_bar_takes_its_shape_and_thickness_from_the_sheet() {
    let field = Rect::from_min_size(egui::pos2(10.0, 10.0), Vec2::new(200.0, 20.0));
    let draw = |ui: &mut egui::Ui| {
        let value = test_el("value").id("arrangement-volume").enter();
        crate::kit::mixer_controls::level_bar(
            ui.painter(),
            field,
            &value,
            "volume",
            (0.0, 0.5),
            0.0,
            "0.0",
            egui::Align2::RIGHT_CENTER,
        );
    };
    // Natively a capsule as tall as the field.
    let native = rects(&painted("", draw));
    assert!(native.iter().any(|r| r.rect == field && r.corner_radius.nw == 10), "{native:?}");
    let css = "#arrangement-volume { height: 4px; border-radius: 0; background-color: #202020; \
               border-width: 1px; border-color: #FFFFFF; } \
               #arrangement-volume value-fill { background-color: #FF0000; height: 4px; }";
    let shaped = rects(&painted(css, draw));
    let track = Rect::from_center_size(field.center(), Vec2::new(200.0, 4.0));
    assert!(
        shaped
            .iter()
            .any(|r| r.rect == track && r.fill == egui::Color32::from_rgb(0x20, 0x20, 0x20) && r.corner_radius.nw == 0),
        "{shaped:?}"
    );
    assert!(shaped.iter().any(|r| r.rect == track && r.stroke.width == 1.0), "the border: {shaped:?}");
    assert!(
        shaped.iter().any(|r| r.fill == egui::Color32::from_rgb(0xFF, 0, 0) && r.rect.height() == 4.0),
        "{shaped:?}"
    );
}

#[test]
fn a_transparent_control_background_paints_nothing() {
    let field = Rect::from_min_size(egui::pos2(10.0, 10.0), Vec2::new(60.0, 20.0));
    let shapes = painted("#tempo { background-color: transparent; }", |ui| {
        let _toolbar = test_el("toolbar").enter();
        let module = test_el("toolbar-module").id("tempo").enter();
        surface_now(ui.painter(), field, 0.0, crate::kit::theme::studio("window-background"), &module);
    });
    assert!(!rects(&shapes).iter().any(|r| r.rect == field), "{shapes:?}");
}

#[test]
fn a_view_background_leaves_the_controls_on_it_their_own_fill() {
    let (control, window_token) =
        (crate::kit::theme::studio("control-background"), crate::kit::theme::studio("window-background"));
    let mut seen = None;
    painted("arrangement { background-color: #102030; }", |_| {
        let _view = test_el("arrangement").enter();
        let own = super::super::style_class::surface_or(egui::Color32::TRANSPARENT);
        seen = Some((
            own,
            crate::kit::theme::studio("window-background"),
            crate::kit::theme::studio("control-background"),
        ));
    });
    let (own, window, inside) = seen.unwrap();
    assert_eq!(own, egui::Color32::from_rgb(0x10, 0x20, 0x30), "what is drawn in the view knows its color");
    assert_eq!(window, window_token, "the view's background writes no token (#1233)");
    assert_eq!(inside, control, "the add-track buttons keep the theme's control fill");
}

#[test]
fn a_level_bar_or_surface_squeezed_below_a_point_draws_nothing_and_never_panics() {
    let css = "#arrangement-volume { height: 4px; border-radius: 3px; box-shadow: 0 1px 2px #000; }";
    for field in [
        Rect::from_min_size(egui::pos2(10.0, 10.0), Vec2::new(200.0, 0.968)),
        Rect::from_min_size(egui::pos2(10.0, 10.0), Vec2::new(0.5, 20.0)),
        Rect::from_min_size(egui::pos2(10.0, 10.0), Vec2::new(200.0, -3.0)),
        Rect::from_min_size(egui::pos2(10.0, 10.0), Vec2::new(200.0, f32::NAN)),
    ] {
        painted(css, |ui| {
            let value = test_el("value").id("arrangement-volume").enter();
            crate::kit::mixer_controls::level_bar(
                ui.painter(),
                field,
                &value,
                "volume",
                (0.0, 0.5),
                0.0,
                "0.0",
                egui::Align2::RIGHT_CENTER,
            );
            surface_now(ui.painter(), field, 4.0, crate::kit::theme::studio("control-background"), &value);
        });
    }
}

#[test]
fn checked_and_selected_states_reach_the_sheet() {
    let css = "#control-solo { image: none; } #control-solo[checked] { background-color: #FF8800; } \
               track-header[selected] { background-color: #102030; }";
    let field = Rect::from_min_size(egui::pos2(10.0, 10.0), Vec2::new(20.0, 16.0));
    for on in [false, true] {
        let mut header = None;
        let shapes = painted(css, |ui| {
            let response = ui.interact(field, egui::Id::unique("solo-test"), egui::Sense::click());
            {
                let solo =
                    test_el("button").id("solo").response(&response).attr(crate::kit::element::Checked, on).enter();
                crate::kit::widgets::button_surface(
                    ui.painter(),
                    field,
                    &solo,
                    &response,
                    on,
                    crate::kit::theme::studio("control-background"),
                    0.0,
                );
            }
            let el = test_el("track-header").id("track-1").attr(crate::kit::element::Selected, on).enter();
            header = Some(el.background_or(egui::Color32::TRANSPARENT));
        });
        let orange = rects(&shapes).iter().any(|r| r.rect == field && r.fill == egui::Color32::from_rgb(0xFF, 0x88, 0));
        assert_eq!(orange, on, "the solo button is orange only when on");
        assert_eq!(
            header == Some(egui::Color32::from_rgb(0x10, 0x20, 0x30)),
            on,
            "the header's fill only when selected"
        );
    }
}

#[test]
fn a_menu_opened_from_a_light_text_bar_reads_on_its_own_background() {
    let mut seen = None;
    painted("menu-bar { background-color: #217346; color: #ffffff; }", |_| {
        let _bar = test_el("menu-bar").enter();
        let menu = test_el("menu").enter();
        seen = Some((menu.color(), menu.readable_on(egui::Color32::WHITE)));
    });
    let (inherited, ink) = seen.unwrap();
    assert!(theme::contrast(inherited, egui::Color32::WHITE) < 3.0, "the menu inherits the bar's white text");
    let ink = ink.expect("the bar's white text is replaced in the menu");
    assert!(theme::contrast(ink, egui::Color32::WHITE) >= 3.0, "{ink:?}");
}

#[test]
fn a_selected_header_s_background_never_fills_its_buttons() {
    let mut seen = None;
    painted("track-header[selected] { background-color: #304050; }", |_| {
        let header = test_el("track-header").id("track-1").attr(crate::kit::element::Selected, true).enter();
        let shown = header.background_or(egui::Color32::BLACK);
        let _button = test_el("button").enter();
        seen = Some((shown, crate::kit::theme::studio("control-background")));
    });
    let (shown, control) = seen.unwrap();
    assert_eq!(shown, egui::Color32::from_rgb(0x30, 0x40, 0x50), "the header shows the sheet's color");
    assert_ne!(control, shown, "its buttons keep their own fill");
}

#[test]
fn a_track_gives_its_color_to_the_sheet_and_each_view_is_known() {
    let mut seen = None;
    // `attr()` reads the strip's own attribute; the theme hands it to the name in a variable.
    let css = "mixer { --track: attr(color type(<color>)); } mixer track-name { background-color: var(--track); }";
    painted(css, |_| {
        let _session = test_el("session").enter();
        let _strip = test_el("mixer").id("track-1").color(egui::Color32::from_rgb(0xE8, 0x91, 0x3A)).enter();
        let name = test_el("track-name").id("track-1").enter();
        seen = Some((name.background_or(egui::Color32::TRANSPARENT), super::super::style_class::view()));
    });
    let (fill, view) = seen.unwrap();
    assert_eq!(fill, egui::Color32::from_rgb(0xE8, 0x91, 0x3A));
    assert_eq!(view, Some("mixer"), "a strip in the Launcher view is the mixer's");
    assert_eq!(hex(egui::Color32::from_rgba_unmultiplied(255, 0, 0, 128)), "#ff000080");
}

#[test]
fn tracks_and_clips_carry_their_color_as_an_attribute() {
    let mut seen = None;
    // The attribute holds the final RGB, in lowercase, so a selector for one color takes `i`.
    let css = "track-header { background-color: color-mix(in oklab, attr(color type(<color>)), black 50%); } \
               clip[color=\"#E8913A\" i] { background-color: #010203; } \
               clip { color: contrast-color(attr(color type(<color>))); }";
    painted(css, |_| {
        let header = test_el("track-header").id("track-1").color(egui::Color32::from_rgb(0xFF, 0x00, 0x00)).enter();
        let shown = header.background_or(egui::Color32::TRANSPARENT);
        drop(header);
        let clip = test_el("clip").color(egui::Color32::from_rgb(0xE8, 0x91, 0x3A)).enter();
        seen = Some((shown, clip.background_or(egui::Color32::TRANSPARENT), clip.color_or(egui::Color32::RED)));
    });
    let (header, clip, ink) = seen.unwrap();
    let [red, green, _, _] = header.to_srgba_unmultiplied();
    assert!(red > 0x40 && red < 0xC0 && green == 0, "half the red: {header:?}");
    assert_eq!(clip, egui::Color32::from_rgb(1, 2, 3));
    assert_eq!(ink, egui::Color32::BLACK, "a light clip takes dark text");
}

#[test]
fn a_knob_s_value_goes_where_the_sheet_puts_it() {
    let field = Rect::from_min_size(egui::pos2(10.0, 10.0), Vec2::new(60.0, 60.0));
    // The position is a host rule, read from the theme's sheet as the app reads it.
    let text_top = |css: &str| {
        let (theme, _) = super::super::theme::from_css(css);
        let shapes = painted("", |ui| {
            skin::configure(&theme.skin);
            let pan = test_el("pan").enter();
            crate::kit::widgets::knob_with_value(
                ui.painter(),
                field,
                &pan,
                0.5,
                egui::Color32::WHITE,
                None,
                "C",
                crate::kit::theme::studio("text-secondary"),
                crate::kit::widgets::ValuePosition::Right,
                theme::TEXT_SMALL,
            );
        });
        shapes.iter().find_map(|shape| match &shape.shape {
            egui::Shape::Text(text) => Some(text.pos.y),
            _ => None,
        })
    };
    let beside = text_top("").unwrap();
    assert!(beside > field.top() + 10.0, "beside the knob, in the middle of the field");
    let above = text_top("pan { value-position: top; }").unwrap();
    assert!(above < field.top() + 4.0, "over the knob: {above}");
    assert_eq!(text_top("pan { value-position: none; }"), None);
    skin::configure(&skin::Skin::default());
}

#[test]
fn a_level_bar_s_value_may_sit_left_and_its_lit_part_take_its_own_ink() {
    let field = Rect::from_min_size(egui::pos2(10.0, 10.0), Vec2::new(200.0, 20.0));
    let css = "#arrangement-volume { text-align: left; } #arrangement-volume value-fill { color: #00FF00; }";
    let shapes = painted(css, |ui| {
        let value = test_el("value").id("arrangement-volume").enter();
        crate::kit::mixer_controls::level_bar(
            ui.painter(),
            field,
            &value,
            "volume",
            (0.0, 0.9),
            0.0,
            "0.0",
            egui::Align2::RIGHT_CENTER,
        );
    });
    let green = shapes.iter().find_map(|shape| match &shape.shape {
        egui::Shape::Text(text)
            if text.galley.job.sections.iter().any(|s| s.format.color == egui::Color32::from_rgb(0, 0xFF, 0)) =>
        {
            Some(text.pos.x)
        }
        _ => None,
    });
    let x = green.expect("the lit part's text is green");
    assert!(x < field.center().x, "the value sits at the left: {x}");
}

#[test]
fn a_sheet_s_border_is_the_ordinary_widgets_outline() {
    let mut strokes = Vec::new();
    for css in [
        "dropdown { border-width: 0px; }",
        "dropdown { border-width: 2px; border-color: #FF0000; }",
        "dropdown { border-width: 0 0 2px; border-color: #FF0000; }",
    ] {
        let mut seen = None;
        painted(css, |ui| {
            let menu = test_el("dropdown").enter();
            let mut child = ui.new_child(egui::UiBuilder::new());
            let styled = menu.ui(&mut child);
            seen = Some(styled.visuals().widgets.inactive.bg_stroke);
        });
        strokes.push(seen.unwrap());
    }
    assert_eq!(strokes[0].width, 0.0);
    assert_eq!(strokes[1], egui::Stroke::new(2.0, egui::Color32::from_rgb(0xFF, 0, 0)));
    // A line along one side is the element's own, not a box round each widget in it (#1336).
    assert_ne!(strokes[2], strokes[1], "a one-sided border keeps egui's own outline");
}

#[test]
fn the_fader_cap_and_rail_take_their_size_from_the_sheet() {
    let mut sizes = (Vec2::ZERO, 0.0);
    painted("", |_| sizes = (crate::session::mixer_strip::cap_size(), crate::session::mixer_strip::rail_width()));
    assert_eq!(sizes, (Vec2::new(20.0, 26.0), 5.0));
    painted("fader-cap { width: 30px; height: 12px; } fader-rail { width: 2px; }", |_| {
        sizes = (crate::session::mixer_strip::cap_size(), crate::session::mixer_strip::rail_width());
    });
    assert_eq!(sizes, (Vec2::new(30.0, 12.0), 2.0));
}

/// The buttons that add a track are push buttons, as every view's, each with an id of its own.
#[test]
fn the_add_track_buttons_are_push_buttons_with_ids_of_their_own() {
    let css = "button[kind=\"push\"] { image: none; background-color: #00FF00; } \
               #control-add-return-track { background-color: #FF0000; }";
    let fills: Vec<_> = rects(&painted(css, |ui| {
        let area = Rect::from_min_size(egui::pos2(0.0, 0.0), Vec2::new(300.0, 300.0));
        crate::interaction::empty_space::empty_space(ui, &ui.painter().clone(), area, &mut Vec::new());
    }))
    .into_iter()
    .map(|r| r.fill)
    .collect();
    assert_eq!(fills.iter().filter(|f| **f == egui::Color32::from_rgb(0, 0xFF, 0)).count(), 2, "{fills:?}");
    assert!(fills.contains(&egui::Color32::RED), "{fills:?}");
}

#[test]
fn the_ruler_loop_region_and_playhead_take_their_classes() {
    use crate::arrangement::{arrangement_view, timeline};
    let mut timeline = timeline::Timeline::build(&crate::demo::demo_project(), None);
    timeline.loop_brace = Some(timeline::LoopBrace { start: 0.0, end: 8.0, enabled: true });
    timeline.beat = 2.0;
    let css = "ruler { background-color: #FF0000; } \
               loop-region { background-color: #000080; } \
               loop-region[checked] { background-color: #00FF00; height: 6px; } \
               playhead { color: #0000FF; width: 3px; }";
    let mut state = arrangement_view::ArrangementViewState::default();
    let shapes = painted(css, |ui| arrangement_view::show(ui, &timeline, &mut state, &mut Vec::new()));
    let fills: Vec<_> = rects(&shapes);
    assert!(fills.iter().any(|r| r.fill == egui::Color32::RED), "the ruler");
    assert!(fills.iter().any(|r| r.fill == egui::Color32::from_rgb(0, 0xFF, 0) && r.rect.height() == 6.0), "the loop");
    assert!(
        shapes.iter().any(|s| matches!(&s.shape, egui::Shape::LineSegment { stroke, .. }
            if stroke.width == 3.0 && stroke.color == egui::Color32::from_rgb(0, 0, 0xFF))),
        "the playhead"
    );
}

/// The lines under the ruler and the loop bar run across the time area, where those rows are,
/// and not through the header column's corner beside them (#1487 B10).
#[test]
fn the_ruler_and_loop_bar_lines_stay_in_the_time_area() {
    use crate::arrangement::{arrangement_view, timeline};
    let timeline = timeline::Timeline::build(&crate::demo::demo_project(), None);
    let css = "ruler { background-color: #FF0000; } separator[kind=\"row\"] { color: #FF00FF; }";
    for headers_left in [true, false] {
        let mut state = arrangement_view::ArrangementViewState::default();
        state.headers_left = headers_left;
        let shapes = painted(css, |ui| arrangement_view::show(ui, &timeline, &mut state, &mut Vec::new()));
        let ruler = rects(&shapes).into_iter().find(|r| r.fill == egui::Color32::RED).expect("the ruler").rect;
        // The two row lines under the ruler and the loop bar, above the first track.
        let lines: Vec<egui::Rangef> = shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::LineSegment { points, stroke }
                    if stroke.color == egui::Color32::from_rgb(0xFF, 0, 0xFF)
                        && points[0].y == points[1].y
                        && points[0].y < ruler.bottom() + 30.0 =>
                {
                    Some(egui::Rangef::new(points[0].x.min(points[1].x), points[0].x.max(points[1].x)))
                }
                _ => None,
            })
            .collect();
        assert_eq!(lines.len(), 2, "headers left: {headers_left}, {lines:?}");
        for line in lines {
            assert!(
                line.min >= ruler.left() - 0.5 && line.max <= ruler.right() + 0.5,
                "headers left: {headers_left}, {line:?} leaves the ruler's {:?}",
                ruler.x_range()
            );
        }
    }
}

/// Zoomed far out over a large project, the clips in view fill the style tree; the playhead, drawn
/// over them last, keeps its color all the same instead of turning transparent.
#[test]
fn the_playhead_keeps_its_color_when_the_clips_fill_the_style_tree() {
    use crate::arrangement::{arrangement_view, timeline};
    let mut project = crate::demo::demo_project();
    // Every track's first clip, again on each beat for 2000 beats: more clips in view than the
    // style tree holds elements (a clip is one element of it, its parts read once per kind).
    for lane in project.arrangement.lanes.iter_mut().filter(|l| !l.clips.is_empty()) {
        let first = lane.clips[0].clone();
        lane.clips = (0..2000)
            .map(|beat| suhina_engine::model::Clip {
                id: suhina_engine::model::ClipId::NONE,
                start: f64::from(beat),
                length: 1.0,
                ..first.clone()
            })
            .collect();
    }
    project.assign_ids().expect("the copies get ids");
    let mut timeline = timeline::Timeline::build(&project, None);
    timeline.running = true;
    timeline.beat = 300.0;
    let mut state = arrangement_view::ArrangementViewState::default();
    // A fifth of a point a beat: the 2000 beats fit in the view.
    state.beat_width = 0.2;
    let css = "playhead { color: #0000FF; }";
    let shapes = painted(css, |ui| arrangement_view::show(ui, &timeline, &mut state, &mut Vec::new()));
    assert!(super::budget().nodes >= super::MAX_NODES, "the clips fill the style tree");
    assert!(
        shapes.iter().any(|s| matches!(&s.shape, egui::Shape::LineSegment { stroke, .. }
            if stroke.color == egui::Color32::from_rgb(0, 0, 0xFF))),
        "the playhead keeps its color"
    );
}

/// The parts of clips alike (one lane, one kind) are styled once a frame, not once for each of
/// the clips drawn (ADR 0031 › A drawn item's style is read once per kind), and read again the
/// next frame.
#[test]
fn clips_alike_share_their_parts_looks_for_the_frame() {
    use crate::arrangement::{arrangement_view, timeline};
    let mut project = crate::demo::demo_project();
    for lane in project.arrangement.lanes.iter_mut().filter(|l| !l.clips.is_empty()) {
        let first = lane.clips[0].clone();
        lane.clips = (0..200)
            .map(|beat| suhina_engine::model::Clip {
                id: suhina_engine::model::ClipId::NONE,
                start: f64::from(beat),
                length: 1.0,
                ..first.clone()
            })
            .collect();
    }
    project.assign_ids().expect("the copies get ids");
    let timeline = timeline::Timeline::build(&project, None);
    let lanes = timeline.lanes.iter().filter(|l| !l.clips.is_empty()).count();
    let mut state = arrangement_view::ArrangementViewState::default();
    state.beat_width = 2.0;
    painted("", |ui| arrangement_view::show(ui, &timeline, &mut state, &mut Vec::new()));
    let kinds = state.clip_parts.borrow().len();
    assert!((1..=lanes).contains(&kinds), "{kinds} looks read for {lanes} lanes of 200 clips alike");
    // A new frame reads them again, from the sheet as it is then.
    let (kind, look) = {
        let parts = state.clip_parts.borrow();
        let (&(_, _, kind), look) = parts.iter().next().expect("a look");
        (kind, look.clone())
    };
    state.clip_parts.borrow_mut().insert((suhina_engine::model::TrackId(u32::MAX), true, kind), look);
    painted("", |ui| arrangement_view::show(ui, &timeline, &mut state, &mut Vec::new()));
    assert_eq!(state.clip_parts.borrow().len(), kinds, "last frame's looks are gone");
}

/// A take piece is drawn outside its track's `track-lane`, so a rule for the lane does not reach
/// it: its parts are kept apart from those of the lane's own clips of the same kind, and each
/// keeps its own color whichever is drawn first in the frame.
#[test]
fn a_take_piece_keeps_its_own_parts_beside_a_lane_clip_of_its_kind() {
    use crate::arrangement::{arrangement_view, timeline};
    let mut project = crate::demo::demo_project();
    let lane = project.arrangement.lanes.iter().find(|l| l.track.is_some() && !l.clips.is_empty()).expect("a lane");
    let (track, clip) = (lane.track.expect("a track"), lane.clips[0].clone());
    project.arrangement.takes = vec![suhina_engine::model::TakeLane {
        track,
        name: "Take 1".into(),
        clips: vec![suhina_engine::model::Clip { id: suhina_engine::model::ClipId::NONE, ..clip }],
        color: None,
    }];
    project.assign_ids().expect("the take gets an id");
    let timeline = timeline::Timeline::build(&project, None);
    let mut state = arrangement_view::ArrangementViewState::default();
    state.selected_tracks = vec![track];
    let css = "clip-name { color: #0000FF; } track-lane[selected] clip-name { color: #FF0000; }";
    painted(css, |ui| arrangement_view::show(ui, &timeline, &mut state, &mut Vec::new()));
    let parts = state.clip_parts.borrow();
    let name = |in_lane: bool| {
        parts.iter().find(|((t, inside, _), _)| *t == track && *inside == in_lane).map(|(_, p)| p.name.color())
    };
    assert_eq!(name(true), Some(egui::Color32::from_rgb(0xFF, 0, 0)), "the lane's clip: the lane's rule");
    assert_eq!(name(false), Some(egui::Color32::from_rgb(0, 0, 0xFF)), "the take piece: its own");
}

#[test]
fn a_clip_under_the_play_position_is_playing() {
    use crate::arrangement::{arrangement_view, timeline};
    let mut timeline = timeline::Timeline::build(&crate::demo::demo_project(), None);
    let first = timeline.lanes.iter().flat_map(|l| &l.clips).next().expect("the demo has clips");
    timeline.beat = first.start + first.length / 2.0;
    let css = "clip[playing] { background-color: #FF0000; }";
    let mut state = arrangement_view::ArrangementViewState::default();
    let stopped = rects(&painted(css, |ui| arrangement_view::show(ui, &timeline, &mut state, &mut Vec::new())));
    assert!(!stopped.iter().any(|r| r.fill == egui::Color32::RED), "stopped, nothing plays");
    timeline.running = true;
    let running = rects(&painted(css, |ui| arrangement_view::show(ui, &timeline, &mut state, &mut Vec::new())));
    assert!(running.iter().any(|r| r.fill == egui::Color32::RED), "the clip under the play position");
}

#[test]
fn a_level_bar_draws_a_handle_where_its_fill_ends() {
    let field = Rect::from_min_size(egui::pos2(10.0, 10.0), Vec2::new(200.0, 20.0));
    let draw = |ui: &mut egui::Ui| {
        let value = test_el("value").id("arrangement-volume").enter();
        crate::kit::mixer_controls::level_bar(
            ui.painter(),
            field,
            &value,
            "volume",
            (0.0, 0.5),
            0.0,
            "0.0",
            egui::Align2::RIGHT_CENTER,
        );
    };
    assert!(!rects(&painted("", draw)).iter().any(|r| r.fill == egui::Color32::RED));
    let shaped = rects(&painted("#arrangement-volume value-handle { width: 6px; background-color: #FF0000; }", draw));
    let handle = shaped.iter().find(|r| r.fill == egui::Color32::RED).expect("the handle");
    assert_eq!(handle.rect.center().x, 110.0);
    assert_eq!(handle.rect.width(), 6.0);
}

#[test]
fn piano_roll_notes_take_the_clip_color_and_their_states() {
    use crate::detail::piano_roll::part_style;
    let css = "piano-roll { --clip: attr(color type(<color>)); } \
               piano-note { background-color: var(--clip); } \
               piano-note[selected] { border-color: #FFFFFF; } \
               piano-key-black { background-color: #000000; }";
    let mut seen = None;
    painted(css, |_| {
        let _roll = test_el("piano-roll").color(egui::Color32::from_rgb(0x12, 0x34, 0x56)).enter();
        seen = Some((
            part_style("piano-note", &[]),
            part_style("piano-note", &[crate::kit::element::Selected]),
            part_style("piano-key-black", &[]),
        ));
    });
    let (note, selected, black) = seen.unwrap();
    assert_eq!(note.background, Some(egui::Color32::from_rgb(0x12, 0x34, 0x56)));
    assert_eq!(note.border, None);
    assert_eq!(selected.border, Some(egui::Color32::WHITE));
    assert_eq!(black.background, Some(egui::Color32::BLACK));
}

#[test]
fn egui_widgets_in_a_scope_take_the_generic_button_and_input_rules() {
    let css = "settings button { background-color: #101010; border-width: 0px; } \
               settings button:hover { background-color: #202020; } \
               settings button:active { background-color: #303030; } \
               settings button[checked] { background-color: #404040; } \
               settings text-input { background-color: #050505; }";
    let mut seen = None;
    painted(css, |ui| {
        let settings = test_el("settings").enter();
        let styled = settings.ui(ui);
        let visuals = styled.style().visuals.clone();
        seen = Some(visuals);
    });
    let visuals = seen.unwrap();
    assert_eq!(visuals.widgets.inactive.bg_fill, egui::Color32::from_rgb(0x10, 0x10, 0x10));
    assert_eq!(visuals.widgets.inactive.bg_stroke.width, 0.0, "egui's own outline can be removed");
    assert_eq!(visuals.widgets.hovered.bg_fill, egui::Color32::from_rgb(0x20, 0x20, 0x20));
    assert_eq!(visuals.widgets.active.bg_fill, egui::Color32::from_rgb(0x30, 0x30, 0x30));
    assert_eq!(visuals.selection.bg_fill, egui::Color32::from_rgb(0x40, 0x40, 0x40));
    assert_eq!(visuals.extreme_bg_color, egui::Color32::from_rgb(5, 5, 5));
}

/// A `button` rule that sets only a border width (no color, no fill) still sets the width of
/// egui's outline: `border-width: 0` removes it (#1336).
#[test]
fn a_button_rule_with_only_a_border_width_sets_egui_s_outline() {
    let mut seen = Vec::new();
    for css in ["settings button { border-width: 3px; }", "settings button { border-width: 0; }"] {
        let mut last = None;
        painted(css, |ui| {
            let settings = test_el("settings").enter();
            let styled = settings.ui(ui);
            last = Some(styled.style().visuals.widgets.inactive.bg_stroke.width);
        });
        seen.extend(last);
    }
    assert_eq!(seen, [3.0, 0.0]);
}

/// egui draws one outline all round its widgets: a `button` rule whose sides differ (an
/// underline) keeps egui's width and takes only its color, not a box of its widest side (#1336).
#[test]
fn a_button_rule_with_uneven_sides_is_not_a_box_round_egui_s_widgets() {
    let mut seen = Vec::new();
    for css in [
        "settings button { background-color: #101010; }",
        "settings button { border-width: 0 0 2px; border-color: #FF0000; }",
        "settings button { border-width: 3px; border-color: #FF0000; }",
    ] {
        let mut last = None;
        painted(css, |ui| {
            let settings = test_el("settings").enter();
            let styled = settings.ui(ui);
            last = Some(styled.style().visuals.widgets.inactive.bg_stroke);
        });
        seen.extend(last);
    }
    let red = egui::Color32::from_rgb(0xFF, 0, 0);
    let [plain, uneven, even] = seen[..] else { panic!("three strokes: {seen:?}") };
    assert_eq!(uneven, egui::Stroke::new(plain.width, red), "egui's own width, the rule's color");
    assert_eq!(even, egui::Stroke::new(3.0, red));
}

#[test]
fn a_built_in_device_s_panel_is_selected_by_its_id() {
    let css = "device { background-color: #00FF00; } #device-compressor { background-color: #FF0000; } \
               #device-compressor device-header { background-color: #0000FF; }";
    let mut seen = Vec::new();
    painted(css, |_| {
        seen.clear();
        for id in ["device-compressor", "device-limiter"] {
            let device = test_el("device").id(id).enter();
            let panel = device.style().map(|c| c.background);
            let header = test_el("device-header").enter();
            seen.push((panel, header.style().filter(|c| c.authored.background).map(|c| c.background)));
        }
    });
    assert_eq!(seen[0], (Some(egui::Color32::RED), Some(egui::Color32::BLUE)));
    assert_eq!(seen[1], (Some(egui::Color32::from_rgb(0, 0xFF, 0)), None));
}

#[test]
fn a_clip_s_radius_reaches_its_name_bar() {
    use crate::arrangement::{arrangement_view, timeline};
    let timeline = timeline::Timeline::build(&crate::demo::demo_project(), None);
    let mut state = arrangement_view::ArrangementViewState::default();
    let css = "clip { border-radius: 10px; } clip-name { background-color: #FF0000; }";
    let shapes = rects(&painted(css, |ui| arrangement_view::show(ui, &timeline, &mut state, &mut Vec::new())));
    let bars: Vec<_> = shapes.iter().filter(|r| r.fill == egui::Color32::RED).collect();
    assert!(!bars.is_empty(), "the name bars");
    assert!(bars.iter().all(|r| r.corner_radius.nw > 0 && r.corner_radius.sw == 0), "{bars:?}");
}

#[test]
fn the_midi_tools_column_takes_its_width_from_the_sheet() {
    let mut widths = (0.0, 0.0);
    painted("", |_| widths.0 = crate::detail::midi_tools::tools_width());
    painted("midi-tools { width: 220px; }", |_| widths.1 = crate::detail::midi_tools::tools_width());
    assert_eq!(widths, (crate::detail::midi_tools::TOOLS_WIDTH, 220.0));
}

#[test]
fn the_midi_tools_part_takes_its_gap_and_button_height_from_the_sheet() {
    use crate::detail::detail_view::{ToolsSpacing, tools_spacing};
    let mut plain = None;
    painted("", |_| plain = Some(tools_spacing()));
    assert_eq!(plain, Some(ToolsSpacing { gap: 6.0, button_gap: 4.0, field: 18.0, toggle: 20.0, knob: None }));
    // `button { height }` inside `midi-tools` sets its fields', buttons', switches' and Apply's height,
    // within 10 to 40 points.
    let mut tall = None;
    painted("midi-tools button { height: 26px; }", |_| tall = Some(tools_spacing()));
    assert_eq!(tall, Some(ToolsSpacing { gap: 6.0, button_gap: 4.0, field: 26.0, toggle: 26.0, knob: None }));
    let mut huge = None;
    painted("midi-tools button { height: 90px; }", |_| huge = Some(tools_spacing()));
    assert_eq!(huge.map(|s| (s.field, s.toggle)), Some((40.0, 40.0)));
    // The gap is a host rule, read from the theme's sheet as the app reads it: the room between
    // the part's rows and between the rows of its buttons.
    let packed = spacing_in_theme("midi-tools { gap: 2px; }");
    assert_eq!((packed.gap, packed.button_gap), (2.0, 2.0));
}

/// `tools_spacing` in a frame of the whole theme of `css`: its host rules and its sheet.
fn spacing_in_theme(css: &str) -> crate::detail::detail_view::ToolsSpacing {
    let (theme, _) = super::super::theme::from_css(css);
    skin::configure(&theme.skin);
    let ctx = egui::Context::default();
    let input = || egui::RawInput {
        screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(800.0, 600.0))),
        ..Default::default()
    };
    ctx.run_ui(input(), |ui| begin_frame(ui)).textures_delta.clear();
    let mut spacing = None;
    for _ in 0..3 {
        ctx.run_ui(input(), |ui| {
            let _frame = frame(ui);
            let _window = test_el("window").enter();
            spacing = Some(crate::detail::detail_view::tools_spacing());
        })
        .textures_delta
        .clear();
    }
    skin::configure(&skin::Skin::default());
    spacing.expect("three frames ran")
}

#[test]
fn the_midi_tools_part_draws_the_quantise_amount_as_a_knob_where_the_theme_says() {
    assert_eq!(spacing_in_theme("").knob, None);
    // `slider { appearance: knob }` inside `midi-tools`: a knob 32 points tall, or as tall
    // as the slider's `height` (16 to 96).
    assert_eq!(spacing_in_theme("midi-tools slider { appearance: knob; }").knob, Some(32.0));
    let tall = "midi-tools slider { appearance: knob; height: 48px; }";
    assert_eq!(spacing_in_theme(tall).knob, Some(48.0));
    let huge = "midi-tools slider { appearance: knob; height: 200px; }";
    assert_eq!(spacing_in_theme(huge).knob, Some(96.0));
    // A field says the amount stays a field.
    assert_eq!(spacing_in_theme("midi-tools slider { appearance: field; }").knob, None);
}

#[test]
fn device_sliders_take_parts_and_knobs_from_the_sheet_and_a_panel_color_spares_them() {
    use crate::detail::detail_view::{slider_as_knob, themed_slider};
    let mut seen = (true, true);
    painted("", |_| seen = (themed_slider(), slider_as_knob()));
    assert_eq!(seen, (false, false));
    painted("slider-handle { background-color: #FF0000; }", |_| seen = (themed_slider(), slider_as_knob()));
    assert_eq!(seen, (true, false));
    painted("slider { appearance: knob; }", |_| seen.1 = slider_as_knob());
    assert!(seen.1);
    let mut fill = None;
    painted("#device-plugin { background-color: #102030; }", |ui| {
        let device = test_el("device").id("device-plugin").enter();
        let styled = device.ui(ui);
        fill = Some(styled.style().visuals.widgets.inactive.bg_fill);
    });
    assert_ne!(fill, Some(egui::Color32::from_rgb(0x10, 0x20, 0x30)), "the rails keep their own color");
}

/// A button draws the artwork its `image` names (the user agent's `button.svg`) under any
/// background, radius or border the sheet gives it, which tint and round it; only `image: none`
/// draws its CSS shape alone. Which sheet gave the colors never decides (#1696).
#[test]
fn a_button_keeps_its_artwork_unless_the_sheet_says_image_none() {
    let field = Rect::from_min_size(egui::pos2(10.0, 10.0), Vec2::new(40.0, 20.0));
    let draw = |css: &str| {
        painted(css, |ui| {
            let response = ui.interact(field, egui::Id::unique("stop"), egui::Sense::click());
            let stop = test_el("button").id("stop").response(&response).enter();
            crate::kit::widgets::button_surface(ui.painter(), field, &stop, &response, false, egui::Color32::GRAY, 0.0);
        })
    };
    let artwork = |shapes: &[egui::epaint::ClippedShape]| {
        shapes.iter().any(|shape| match &shape.shape {
            egui::Shape::Rect(rect) => rect.brush.is_some(),
            egui::Shape::Mesh(mesh) => mesh.texture_id != egui::TextureId::default(),
            _ => false,
        })
    };
    assert!(artwork(&draw("")), "the user agent's artwork");
    assert!(
        artwork(&draw("#control-stop { background-color: #FF0000; border-radius: 4px; border-width: 1px; }")),
        "a fill, a radius and a border keep it"
    );
    let shape = draw("#control-stop { image: none; background-color: #FF0000; }");
    assert!(!artwork(&shape), "image: none draws no artwork");
    assert!(rects(&shape).iter().any(|r| r.fill == egui::Color32::RED), "its CSS fill instead");
}

#[test]
fn a_round_button_s_shadow_is_round() {
    let field = Rect::from_min_size(egui::pos2(10.0, 10.0), Vec2::new(24.0, 24.0));
    let shapes = painted("#control-stop { image: none; border-radius: 50%; background-color: #FF0000; }", |ui| {
        let response = ui.interact(field, egui::Id::unique("stop"), egui::Sense::click());
        let stop = test_el("button").id("stop").response(&response).enter();
        crate::kit::widgets::button_surface(ui.painter(), field, &stop, &response, false, egui::Color32::GRAY, 0.0);
    });
    let button = rects(&shapes).into_iter().find(|r| r.fill == egui::Color32::RED).expect("the button");
    assert_eq!(button.corner_radius.nw, 12, "50 % is round");
}

#[test]
fn a_theme_sets_how_strongly_the_track_color_tints_its_header() {
    let (theme, _) = super::super::theme::from_css("arrangement { header-tint: 0; }");
    skin::configure(&theme.skin);
    assert_eq!(super::super::style_class::theme_header_tint(), Some(0));
    skin::configure(&skin::Skin::default());
    assert_eq!(super::super::style_class::theme_header_tint(), None);
}

#[test]
fn the_native_toolbar_paints_its_gradient() {
    let bar = Rect::from_min_size(egui::pos2(0.0, 0.0), Vec2::new(400.0, 40.0));
    let mut painted_any = false;
    let shapes = painted("toolbar { background-image: linear-gradient(90deg, #ff0000, #0000ff); }", |ui| {
        let toolbar = test_el("toolbar").enter();
        painted_any = toolbar.paint_background(ui.painter(), bar, 0.0);
    });
    assert!(painted_any, "{shapes:?}");
}

#[test]
fn a_theme_gives_tracks_without_a_height_its_own() {
    let (theme, _) = super::super::theme::from_css("arrangement { track-height: 96px; }");
    skin::configure(&theme.skin);
    assert_eq!(super::super::style_class::theme_track_height(), Some(96.0));
    let (theme, _) = super::super::theme::from_css("arrangement { track-height: 4px; }");
    skin::configure(&theme.skin);
    assert_eq!(super::super::style_class::theme_track_height(), None, "out of range is left out");
    skin::configure(&skin::Skin::default());
}

#[test]
fn a_value_s_number_and_unit_follow_the_sheet() {
    let mut seen = Vec::new();
    painted("pan { value-decimals: 0; value-unit: \" dB\"; }", |_| {
        let pan = test_el("pan").enter();
        seen = ["-3.6", "-inf", "C"].map(|text| crate::kit::widgets::formatted_value(&pan, text)).to_vec();
    });
    assert_eq!(seen, ["-4 dB", "-inf", "C"]);
}

#[test]
fn a_family_class_reaches_every_part_of_its_kind() {
    let field = Rect::from_min_size(egui::pos2(10.0, 10.0), Vec2::new(24.0, 24.0));
    let css = ":is(value, pan, fader, send, knob, slider, device-control, clip-gain) { background-color: #FF0000; } button:is(#control-solo, #control-cue, #control-arm, #control-track-on, #control-monitor, #control-automation) { background-color: #00FF00; }";
    let mut pan = None;
    let shapes = painted(css, |ui| {
        {
            let el = test_el("pan").enter();
            pan = Some(el.background_or(egui::Color32::BLACK));
        }
        let response = ui.interact(field, egui::Id::unique("solo"), egui::Sense::click());
        let solo = test_el("button").id("solo").response(&response).enter();
        surface_now(ui.painter(), field, 0.0, egui::Color32::BLACK, &solo);
    });
    assert_eq!(
        pan,
        Some(egui::Color32::from_rgb(0xFF, 0, 0)),
        ":is(value, pan, fader, send, knob, slider, device-control, clip-gain) reaches pan"
    );
    assert!(
        rects(&shapes).iter().any(|r| r.fill == egui::Color32::from_rgb(0, 0xFF, 0)),
        "button:is(#control-solo, #control-cue, #control-arm, #control-track-on, #control-monitor, #control-automation) reaches #control-solo"
    );
    // Settings take the family too.
    let mut knob = false;
    painted(":is(value, pan, fader, send, knob, slider, device-control, clip-gain) { appearance: knob; }", |_| {
        let send = test_el("send").enter();
        knob = super::super::style_class::knob_preference(&send, false);
    });
    assert!(knob);
}

#[test]
fn a_level_bar_s_fill_can_take_the_track_s_color() {
    let field = Rect::from_min_size(egui::pos2(10.0, 10.0), Vec2::new(200.0, 20.0));
    let css = "track-header { --track: attr(color type(<color>)); } value-fill { background-color: var(--track); }";
    let shapes = painted(css, |ui| {
        let _header = test_el("track-header").id("track-1").color(egui::Color32::from_rgb(0xE8, 0x91, 0x3A)).enter();
        let value = test_el("value").id("arrangement-volume").enter();
        crate::kit::mixer_controls::level_bar(
            ui.painter(),
            field,
            &value,
            "volume",
            (0.0, 0.7),
            0.0,
            "0.0",
            egui::Align2::RIGHT_CENTER,
        );
    });
    let orange = egui::Color32::from_rgb(0xE8, 0x91, 0x3A);
    assert!(rects(&shapes).iter().any(|r| r.fill == orange), "the lit part is the track's color");
}

/// The surface of `el`, as a control painted inside it draws it.
fn surface_now(
    painter: &egui::Painter,
    rect: Rect,
    radius: f32,
    fill: Color32,
    el: &crate::kit::element::Entered,
) -> f32 {
    surface_with(painter, rect, radius, fill, el.style())
}
#[test]
fn a_full_id_table_keeps_the_names_of_the_elements_already_entered_and_starts_again_next_frame() {
    prepare("button { color: red; }", 800.0);
    let ctx = egui::Context::default();
    let mut names = Vec::new();
    for _ in 0..2 {
        ctx.run_ui(egui::RawInput::default(), |ui| {
            let _frame = frame_with_motion(ui, false);
            let first = test_el("button").id("first").enter();
            // Fill what is left of the table, as a frame with thousands of named elements does.
            ENGINE.with(|engine| {
                let mut engine = engine.borrow_mut();
                while engine.ids.len() < MAX_IDS {
                    let name: Arc<str> = Arc::from(format!("filler-{}", engine.ids.len()));
                    let id = u32::try_from(engine.ids.len()).unwrap();
                    engine.ids.push(Arc::clone(&name));
                    engine.id_index.insert(name, id);
                }
            });
            let second = test_el("button").id("second").enter();
            names.push((first.id(), second.id()));
        })
        .textures_delta
        .clear();
    }
    skin::configure(&skin::Skin::default());
    let expected = (Some("first".to_owned()), None);
    assert_eq!(names, [expected.clone(), expected], "an earlier element keeps its name; a new one gets none");
}

/// Every region of the window, at the sizes the app gives them, in a window of `size`.
fn full_window(size: Vec2) -> WindowInput {
    let mut input = WindowInput { size, browser: Some(BrowserSide::Left), menu_bar: true, ..Default::default() };
    for (region, content) in [
        (Region::MenuBar, [None, Some(19.0)]),
        (Region::Tabs, [None, Some(21.0)]),
        (Region::Toolbar, [None, Some(39.0)]),
        (Region::TopLine, [None, Some(1.0)]),
        (Region::Browser, [Some(240.0), None]),
        (Region::Main, [None, None]),
        (Region::Detail, [None, Some(200.0)]),
        (Region::BottomLine, [None, Some(1.0)]),
        (Region::StatusBar, [None, Some(19.0)]),
    ] {
        input.set(region, content);
    }
    input
}
fn r(x: f32, y: f32, right: f32, bottom: f32) -> Rect {
    Rect::from_min_max(egui::pos2(x, y), egui::pos2(right, bottom))
}
/// The user-agent sheet lays the window out as Suhina did before it had a grid: the bars over and
/// under, the 1 px lines, the browser at the left with its handle's 4 points, the detail area under
/// the view with its splitter's 6.
#[test]
fn the_user_agent_grid_places_every_region() {
    for css in ["", "browser { color: red; }"] {
        prepare(css, 1000.0);
        let laid = window(&full_window(Vec2::new(1000.0, 700.0))).unwrap();
        assert_eq!(laid.rect(Region::MenuBar), Some(r(0.0, 0.0, 1000.0, 20.0)), "{css}");
        assert_eq!(laid.rect(Region::Tabs), Some(r(0.0, 20.0, 1000.0, 42.0)));
        assert_eq!(laid.rect(Region::Toolbar), Some(r(0.0, 42.0, 1000.0, 82.0)));
        assert_eq!(laid.rect(Region::TopLine), Some(r(0.0, 82.0, 1000.0, 83.0)));
        assert_eq!(laid.rect(Region::Browser), Some(r(0.0, 83.0, 240.0, 679.0)));
        assert_eq!(laid.rect(Region::Main), Some(r(244.0, 83.0, 1000.0, 473.0)));
        assert_eq!(laid.rect(Region::Detail), Some(r(244.0, 479.0, 1000.0, 679.0)));
        assert_eq!(laid.rect(Region::BottomLine), Some(r(0.0, 679.0, 1000.0, 680.0)));
        assert_eq!(laid.rect(Region::StatusBar), Some(r(0.0, 680.0, 1000.0, 700.0)));
        assert!(laid.browser_follows && laid.detail_follows, "the sheet sizes neither panel");
        // A region that is not there has no element, and its track is empty.
        let mut input = full_window(Vec2::new(1000.0, 700.0));
        input.regions[Region::Tabs as usize] = None;
        input.regions[Region::MenuBar as usize] = None;
        let laid = window(&input).unwrap();
        assert_eq!(laid.rect(Region::Tabs), None);
        assert_eq!(laid.rect(Region::Toolbar), Some(r(0.0, 0.0, 1000.0, 40.0)));
    }
    skin::configure(&skin::Skin::default());
}
/// Each layout setting is an attribute on `window` that changes the grid.
#[test]
fn the_layout_settings_change_the_grid() {
    prepare("", 1000.0);
    let base = full_window(Vec2::new(1000.0, 700.0));
    let full = window(&WindowInput { detail: DetailPlace::FullWidth, ..base.clone() }).unwrap();
    assert_eq!(full.rect(Region::Detail), Some(r(0.0, 479.0, 1000.0, 679.0)), "under the browser too");
    assert_eq!(full.rect(Region::Browser), Some(r(0.0, 83.0, 240.0, 473.0)));
    let mut beside = WindowInput { detail: DetailPlace::Beside, ..base.clone() };
    beside.set(Region::Detail, [Some(300.0), None]);
    let beside = window(&beside).unwrap();
    assert_eq!(beside.rect(Region::Detail), Some(r(700.0, 83.0, 1000.0, 679.0)));
    assert_eq!(beside.rect(Region::Main), Some(r(244.0, 83.0, 694.0, 679.0)));
    let right = window(&WindowInput { browser: Some(BrowserSide::Right), ..base.clone() }).unwrap();
    assert_eq!(right.rect(Region::Browser), Some(r(760.0, 83.0, 1000.0, 679.0)));
    assert_eq!(right.rect(Region::Main), Some(r(0.0, 83.0, 756.0, 473.0)));
    // The menu bar's attribute is there for a theme to read.
    prepare("window:not([menu-bar]) toolbar { height: 60px; }", 1000.0);
    assert_eq!(window(&base).unwrap().rect(Region::Toolbar).unwrap().height(), 40.0);
    let laid = window(&WindowInput { menu_bar: false, ..base }).unwrap();
    assert_eq!(laid.rect(Region::Toolbar).unwrap().height(), 60.0);
    skin::configure(&skin::Skin::default());
}
/// A theme moves the status bar to the top, the toolbar under the views and hides the tabs.
#[test]
fn a_theme_moves_and_hides_the_bars() {
    prepare(
        "window { grid-template-rows: auto auto auto auto minmax(0,1fr) auto auto auto auto; \
           grid-template-areas: 'status status status status' 'menu menu menu menu' 'top top top top' \
           'notice notice notice notice' 'left main side right' 'left detail detail right' \
           'bottom bottom bottom bottom' 'toolbar toolbar toolbar toolbar' 'tabs tabs tabs tabs'; } \
         project-tabs { display: none; }",
        1000.0,
    );
    let laid = window(&full_window(Vec2::new(1000.0, 700.0))).unwrap();
    assert_eq!(laid.rect(Region::StatusBar), Some(r(0.0, 0.0, 1000.0, 20.0)));
    assert_eq!(laid.rect(Region::MenuBar), Some(r(0.0, 20.0, 1000.0, 40.0)));
    assert_eq!(laid.rect(Region::Toolbar), Some(r(0.0, 660.0, 1000.0, 700.0)));
    assert_eq!(laid.rect(Region::Tabs), None);
    // A template without an area hides what stood there, without a track of its own.
    prepare("project-tabs { grid-area: nowhere; }", 1000.0);
    let laid = window(&full_window(Vec2::new(1000.0, 700.0))).unwrap();
    assert_eq!(laid.rect(Region::Tabs), None);
    assert_eq!(laid.rect(Region::Toolbar), Some(r(0.0, 20.0, 1000.0, 60.0)));
    skin::configure(&skin::Skin::default());
}
/// A panel the sheet sizes loses its splitter; one it leaves to its content size keeps it, beside
/// the view or stacked (#1240).
#[test]
fn a_splitter_stays_beside_a_panel_the_sheet_does_not_size() {
    for detail in [DetailPlace::Below, DetailPlace::Beside] {
        let mut input = WindowInput { detail, ..full_window(Vec2::new(1000.0, 700.0)) };
        if detail == DetailPlace::Beside {
            input.set(Region::Detail, [Some(300.0), None]);
        }
        prepare("workspace-panel { margin: 8px; }", 1000.0);
        let laid = window(&input).unwrap();
        assert!(laid.browser_follows && laid.detail_follows, "margins only, {detail:?}: {laid:?}");
        prepare("#panel-browser { width: 260px; } #panel-detail { width: 200px; height: 100px; }", 1000.0);
        let laid = window(&input).unwrap();
        assert!(!laid.browser_follows && !laid.detail_follows, "sized, {detail:?}: {laid:?}");
        assert_eq!(laid.rect(Region::Browser).unwrap().width(), 260.0);
    }
    prepare("", 1000.0);
    let mut input = full_window(Vec2::new(1000.0, 700.0));
    // The closed detail area keeps its place, with the splitter's gap above it.
    input.set(Region::Detail, [None, Some(0.0)]);
    input.detail_closed = true;
    let laid = window(&input).unwrap();
    let (main, detail) = (laid.rect(Region::Main).unwrap(), laid.rect(Region::Detail).unwrap());
    assert_eq!((detail.height(), detail.top() - main.bottom()), (0.0, 6.0));
    assert!(laid.detail_follows);
    assert_eq!(splitter_between(detail, main, 6.0), r(244.0, 673.0, 1000.0, 679.0));
    skin::configure(&skin::Skin::default());
}
/// A theme whose layout fails leaves the window laid out by the user-agent sheet, which is built in
/// and always parses.
#[test]
fn a_failing_theme_layout_falls_back_to_the_user_agent_sheet() {
    let sheet = suhina_style::sheet::Sheet::parse(suhina_theme_package::USER_AGENT_SHEET).unwrap();
    assert!(sheet.notices.is_empty(), "{:?}", sheet.notices);
    prepare("", 1000.0);
    let alone = window(&full_window(Vec2::new(1000.0, 700.0))).unwrap();
    prepare("#panel-main { margin-left: 100000%; }", 1000.0);
    assert_eq!(window(&full_window(Vec2::new(1000.0, 700.0))).unwrap(), alone);
    // Only a window with no room has no layout.
    assert!(window(&full_window(Vec2::new(0.0, 700.0))).is_none());
    assert!(window(&full_window(Vec2::new(f32::NAN, 700.0))).is_none());
    skin::configure(&skin::Skin::default());
}
/// A closed detail area the sheet sizes leaves no empty hole: it is left out of the grid, and has
/// no splitter.
#[test]
fn a_closed_detail_area_the_sheet_sizes_leaves_no_hole() {
    prepare("#panel-detail { height: 200px; }", 1000.0);
    let mut input = full_window(Vec2::new(1000.0, 700.0));
    input.set(Region::Detail, [None, Some(0.0)]);
    input.detail_closed = true;
    let laid = window(&input).unwrap();
    assert_eq!(laid.rect(Region::Detail), None);
    assert_eq!(laid.rect(Region::Main).unwrap().bottom(), 679.0, "the view reaches the line under it");
    assert!(!laid.detail_follows);
    // `grid-area: auto` places nothing and hides nothing.
    prepare("project-tabs { grid-area: auto; grid-row: 9; }", 1000.0);
    let laid = window(&full_window(Vec2::new(1000.0, 700.0))).unwrap();
    assert_eq!(laid.rect(Region::Tabs).map(|r| r.height()), Some(22.0));
    skin::configure(&skin::Skin::default());
}
/// The toolbar's modules lie in the toolbar's own box, wherever the window's grid puts it.
#[test]
fn the_toolbar_s_modules_ignore_the_window_s_padding_and_gaps() {
    let modules = |css: &str| {
        prepare(css, 800.0);
        let item = row::Item::named("toolbar-module", "transport").width(100.0);
        row::row(&row::Bar::new("toolbar", Vec2::new(800.0, 40.0)), &[item]).and_then(|r| r.items[0])
    };
    let plain = modules("toolbar { display: flex; }");
    let padded = modules("toolbar { display: flex; } window { padding: 6px; gap: 10px; }");
    skin::configure(&skin::Skin::default());
    assert!(plain.is_some());
    assert_eq!(plain, padded);
}
/// The toolbar's place in the window's grid (its area, lines, margins, alignment) says nothing
/// about where its modules go: they lie in the toolbar's own box, wherever the grid puts it.
#[test]
fn moving_the_toolbar_in_the_window_leaves_its_modules_where_they_are() {
    let modules = |css: &str| {
        prepare(css, 800.0);
        let items = [row::Item::named("toolbar-module", "transport").width(100.0)];
        row::row(&row::Bar::new("toolbar", Vec2::new(800.0, 40.0)), &items).and_then(|r| r.items[0])
    };
    let plain = modules("toolbar { display: flex; }");
    for css in [
        "toolbar { display: flex; grid-area: status; } status-bar { grid-area: toolbar; }",
        "toolbar { display: flex; grid-row: 9; grid-column: 1 / -1; }",
        "toolbar { display: flex; margin: 4px 0; align-self: end; order: 2; }",
    ] {
        assert_eq!(modules(css), plain, "{css} only moves the toolbar");
    }
    skin::configure(&skin::Skin::default());
}
/// The window is laid out under `body`, as it is painted: a rule through `body` reaches the
/// regions, and the view still fills the room the grid leaves.
#[test]
fn a_rule_through_body_reaches_the_window_s_regions() {
    prepare("body toolbar { height: 60px; }", 1000.0);
    let laid = window(&full_window(Vec2::new(1000.0, 700.0))).unwrap();
    assert_eq!(laid.rect(Region::Toolbar).map(|r| r.height()), Some(60.0));
    assert!(
        laid.rect(Region::StatusBar).is_some_and(|r| (r.bottom() - 700.0).abs() < 0.5),
        "the grid fills the window"
    );
    skin::configure(&skin::Skin::default());
    prepare("", 1000.0);
    let plain = window(&full_window(Vec2::new(1000.0, 700.0))).unwrap();
    assert_ne!(plain.rect(Region::Toolbar).map(|r| r.height()), Some(60.0));
    assert!(
        plain.rect(Region::StatusBar).is_some_and(|r| (r.bottom() - 700.0).abs() < 0.5),
        "the grid fills the window"
    );
    skin::configure(&skin::Skin::default());
}
/// Padding on a closed detail area is not a size the sheet sets: the area keeps its place, a box
/// of its padding, and its splitter, closed and open again.
#[test]
fn a_padded_detail_area_keeps_its_splitter_closed_and_open() {
    prepare("#panel-detail { padding: 8px; }", 1000.0);
    let mut input = full_window(Vec2::new(1000.0, 700.0));
    input.set(Region::Detail, [None, Some(0.0)]);
    input.detail_closed = true;
    let closed = window(&input).unwrap();
    input.set(Region::Detail, [None, Some(200.0)]);
    input.detail_closed = false;
    let open = window(&input).unwrap();
    skin::configure(&skin::Skin::default());
    let (main, detail) = (closed.rect(Region::Main).unwrap(), closed.rect(Region::Detail).unwrap());
    assert_eq!(detail.height(), 16.0, "its padding");
    assert!(closed.detail_follows, "closed, it keeps its splitter");
    assert!(splitter_between(detail, main, 6.0).is_positive());
    assert_eq!(open.rect(Region::Detail).map(|d| d.height()), Some(216.0));
    assert!(open.detail_follows, "open again, too");
}
/// A panel the sheet only caps (`max-height`, `max-width`) still follows its splitter at its
/// maximum and past it, whatever size the window was first laid out at: only a size the sheet
/// fixes takes the splitter away.
#[test]
fn a_capped_panel_keeps_its_splitter_at_its_maximum() {
    prepare("#panel-detail { max-height: 200px; } #panel-browser { max-width: 240px; }", 1000.0);
    let follows = |detail: f32, browser: f32| {
        let mut input = full_window(Vec2::new(1000.0, 700.0));
        input.set(Region::Detail, [None, Some(detail)]);
        input.set(Region::Browser, [Some(browser), None]);
        let laid = window(&input).unwrap();
        (laid.browser_follows, laid.detail_follows)
    };
    // At the maximum first, then under it and past it: the same answer each time.
    let sizes = [(200.0, 240.0), (150.0, 200.0), (250.0, 300.0)];
    let found: Vec<_> = sizes.iter().map(|(detail, browser)| follows(*detail, *browser)).collect();
    prepare("#panel-detail { height: 200px; } #panel-browser { width: 240px; }", 1000.0);
    let fixed = follows(200.0, 240.0);
    skin::configure(&skin::Skin::default());
    assert_eq!(found, vec![(true, true); 3], "capped panels follow their splitters");
    assert_eq!(fixed, (false, false), "a size the sheet sets has no splitter");
}
/// A theme sheet that does not parse keeps the last working styles, the window's grid with them:
/// laid out again, for the same input or a new one, the window keeps the last working theme's
/// layout, as its painting does.
#[test]
fn a_sheet_that_does_not_parse_keeps_the_last_working_grid() {
    let input = full_window(Vec2::new(1000.0, 700.0));
    let wider = full_window(Vec2::new(1200.0, 700.0));
    prepare("project-tabs { display: none; } toolbar { color: #123456; }", 1000.0);
    let working = (window(&input).unwrap(), window(&wider).unwrap());
    // More cascade layers than a sheet may have: the whole sheet does not parse.
    let broken: String = (0..65).map(|layer| format!("@layer l{layer} {{ }} ")).collect();
    let broken = format!("{broken} toolbar {{ display: none; }}");
    prepare(&broken, 1000.0);
    let painted = scoped(&["toolbar".into()]).map(|style| style.color);
    let kept = (window(&input).unwrap(), window(&wider).unwrap());
    // Changed input after the failed parse: the window is laid out anew, with the same sheet.
    let mut taller = full_window(Vec2::new(1000.0, 800.0));
    taller.set(Region::Detail, [None, Some(150.0)]);
    let laid = window(&taller).unwrap();
    skin::configure(&skin::Skin::default());
    assert!(suhina_style::sheet::Sheet::parse(&broken).is_err());
    assert_eq!(working.0.rect(Region::Tabs), None);
    assert_eq!(kept, working);
    assert_eq!(laid.rect(Region::Tabs), None, "the last working sheet still hides the tabs");
    assert!(laid.rect(Region::Toolbar).is_some(), "the broken sheet's rules do not apply");
    assert_eq!(painted, Some(Color32::from_rgb(0x12, 0x34, 0x56)), "painting keeps the same sheet");
}

/// One frame of `ctx` with the window entered, and the style of `window` in it.
fn window_frame(ctx: &egui::Context) -> Computed {
    let mut style = None;
    ctx.run_ui(Default::default(), |ui| {
        let _frame = frame(ui);
        style = test_el("window").enter().style();
    })
    .textures_delta
    .clear();
    style.unwrap()
}

/// The window's opacity over a backdrop fades the window's, the panels' and the lines' colors as
/// the palette did (`gamma_multiply`), byte for byte, and the faded colors are the variables the
/// sheet sees on `window` (#1448).
#[test]
fn an_opacity_change_reaches_the_window_panel_and_border_colors() {
    let ctx = egui::Context::default();
    skin::configure(&skin::Skin::default());
    let studio = crate::kit::theme::studio;
    for percent in [0u8, 37, 80, 100] {
        let opacity = f32::from(percent) / 100.0;
        set_window_opacity(&ctx, opacity);
        let window = window_frame(&ctx);
        assert_eq!(window.background(), studio("window-background").gamma_multiply(opacity), "at {percent} %");
        for name in ["--window-background", "--panel-background", "--border"] {
            let base = studio(&name[2..]);
            let faded = base.gamma_multiply(opacity);
            let sheet = match window.variable(name).map(|v| suhina_style::value::Color::parse(v.trim())) {
                Some(Ok(suhina_style::value::Color::Rgba([r, g, b, a]))) => Color32::from_rgba_unmultiplied(r, g, b, a),
                other => panic!("{name}: {other:?}"),
            };
            assert_eq!(sheet, faded, "the sheet's {name} at {percent} %");
            // The theme's own color, the panels' base under the backdrop, is not faded.
            assert_eq!(root_color(name), Some(base), "{name}");
        }
    }
    set_window_opacity(&ctx, 1.0);
}

/// A translucent theme color fades as `gamma_multiply` fades it, the bytes the palette gave, in
/// the sheet's variable on `window`, at every opacity (#1448).
#[test]
fn a_translucent_color_fades_on_window_as_gamma_multiply_does() {
    let ctx = egui::Context::default();
    skin::configure(&skin::Skin::default());
    let mut colors = theme::Colors::new();
    colors.insert("panel-background".into(), Color32::from_rgba_unmultiplied(0x23, 0x6b, 0xd1, 0x80));
    colors.insert("window-background".into(), Color32::from_rgba_unmultiplied(0xf0, 0x11, 0x47, 0x3c));
    set_colors(&colors);
    let mut off = Vec::new();
    for percent in 0..=100u8 {
        let opacity = f32::from(percent) / 100.0;
        set_window_opacity(&ctx, opacity);
        let window = window_frame(&ctx);
        for name in ["--window-background", "--panel-background"] {
            let sheet = match window.variable(name).map(|v| suhina_style::value::Color::parse(v.trim())) {
                Some(Ok(suhina_style::value::Color::Rgba([r, g, b, a]))) => Color32::from_rgba_unmultiplied(r, g, b, a),
                other => panic!("{name}: {other:?}"),
            };
            let faded = root_color(name).map(|base| base.gamma_multiply(opacity));
            if Some(sheet) != faded {
                off.push(format!("{name} at {percent} %: faded {faded:?}, sheet {sheet:?}"));
            }
        }
    }
    set_window_opacity(&ctx, 1.0);
    set_colors(&theme::Colors::new());
    assert!(off.is_empty(), "{}", off.join("\n"));
}

/// `"base": "none"` leaves the base sheet out: its parts' colors are gone and the user-agent
/// sheet's bare look is left, the variables still resolving. A base rule alone leaves the element
/// unauthored (#1448).
#[test]
fn opting_out_of_the_base_sheet_leaves_the_bare_look() {
    let ctx = egui::Context::default();
    let knob_body = |base: bool| {
        skin::configure(&skin::Skin { css: Some(Arc::from("knob { color: #ffb000; }")), base, ..Default::default() });
        ctx.run_ui(Default::default(), |ui| begin_frame(ui)).textures_delta.clear();
        scoped(&["window".into(), "knob".into(), "knob-body".into()]).unwrap()
    };
    let based = knob_body(true);
    assert_eq!(based.color, crate::kit::theme::studio("control-background"), "the base sheet's knob body");
    assert!(!based.authored.color, "a base rule is not the theme's");
    let bare = knob_body(false);
    assert_eq!(bare.color, Color32::from_rgb(0xff, 0xb0, 0x00), "the knob's own color, inherited");
    assert_eq!(bare.variable("--accent"), Some("#A6A3FF"), "the core variables still apply");
    skin::configure(&skin::Skin::default());
}

/// The user-agent sheet's floor is readable: with `"base": "none"` and nothing of the theme's,
/// the window has plain text on an opaque background, and the menus, pop-ups, tooltips and
/// dialogs over it the same background; with the base sheet, the window takes
/// Suhina Studio's colors as before.
#[test]
fn opting_out_of_the_base_sheet_leaves_readable_text_on_an_opaque_window() {
    let ctx = egui::Context::default();
    let window = |base: bool| {
        skin::configure(&skin::Skin { css: Some(Arc::from("")), base, ..Default::default() });
        ctx.run_ui(Default::default(), |ui| begin_frame(ui)).textures_delta.clear();
        scoped(&["window".into()]).unwrap()
    };
    let bare = window(false);
    assert_eq!(bare.background.a(), 255, "an opaque window: {:?}", bare.background);
    for over in ["menu", "popup", "tooltip", "dialog"] {
        let floating = scoped(&["window".into(), over.into()]).unwrap();
        assert_eq!(floating.background, bare.background, "a {over} over the window takes its background");
    }
    let luminance = |c: Color32| {
        let [r, g, b, _] = c.to_srgba_unmultiplied().map(|v| f32::from(v) / 255.0);
        0.2126 * r + 0.7152 * g + 0.0722 * b
    };
    let (text, ground) = (luminance(bare.color), luminance(bare.background));
    assert_eq!(bare.color.a(), 255, "opaque text: {:?}", bare.color);
    assert!((text - ground).abs() > 0.6, "text {:?} reads on {:?}", bare.color, bare.background);
    let based = window(true);
    assert_eq!(based.background, crate::kit::theme::studio("window-background"));
    assert_eq!(based.color, crate::kit::theme::studio("text-primary"));
    skin::configure(&skin::Skin::default());
}

/// A frame of a window with a toolbar of three buttons, the middle one under the pointer when
/// `hovered`, and a browser of forty rows: how many styles its whole-tree resolve worked out, and
/// how many elements the tree has.
fn bar_and_rows(ctx: &egui::Context, hovered: bool) -> (usize, usize) {
    use crate::kit::element::{BROWSER, BROWSER_ROW, BUTTON, TOOLBAR, WINDOW};
    ctx.run_ui(Default::default(), |ui| {
        let _frame = frame_with_motion(ui, false);
        let _window = WINDOW.enter();
        {
            let _bar = TOOLBAR.enter();
            for button in 0..3 {
                let builder =
                    if hovered && button == 1 { BUTTON.pointer(true, false, false) } else { BUTTON.builder() };
                let _button = builder.enter();
            }
        }
        let _browser = BROWSER.enter();
        for _ in 0..40 {
            let _row = BROWSER_ROW.enter();
        }
    })
    .textures_delta
    .clear();
    (resolved_last(), budget().nodes)
}

#[test]
fn a_resolve_works_out_only_what_changed_in_every_built_in_theme() {
    // #1489: a change to the tree resolves it again, and in a theme whose regions set variables of
    // their own that cost a whole cascade of the window every frame of a drag.
    let themes = [
        ("suhina-studio", include_str!("../../themes/suhina-studio/theme.css")),
        ("suhina-sheet", include_str!("../../themes/suhina-sheet/theme.css")),
        ("suhina-blocks", include_str!("../../themes/suhina-blocks/theme.css")),
        ("suhina-meadow", include_str!("../../themes/suhina-meadow/theme.css")),
        ("suhina-glass", include_str!("../../themes/suhina-glass/theme.css")),
    ];
    for (name, css) in themes {
        prepare(css, 1138.0);
        let ctx = egui::Context::default();
        let (first, nodes) = bar_and_rows(&ctx, false);
        assert!(nodes >= 46, "{name}: the frame entered its elements ({nodes})");
        assert!(
            first > 0 && first < nodes / 2,
            "{name}: identical buttons and rows share their styles ({first} of {nodes})"
        );
        let (hover, _) = bar_and_rows(&ctx, true);
        assert!(
            (1..=3).contains(&hover),
            "{name}: a hovered button works out itself, not the window ({hover} of {nodes})"
        );
        let (back, _) = bar_and_rows(&ctx, false);
        assert_eq!(back, 0, "{name}: a tree seen before takes every style from the cache");
    }
    skin::configure(&skin::Skin::default());
}

/// A dial's rim arc is a sixth of its radius wide, so a small dial's is thin for its size as a
/// large one's (#1487 S4: it was 4 points at every size), unless the sheet gives the dial a
/// `border-width`.
#[test]
fn a_dials_rim_scales_with_it_unless_the_sheet_sets_its_width() {
    let rims = |css: &str| {
        let shapes = painted(css, |ui| {
            for (x, size) in [(40.0, 24.0), (200.0, 96.0)] {
                crate::kit::widgets::dial(ui.painter(), egui::pos2(x, 100.0), size, 0.5, None);
            }
        });
        shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Path(path) if !path.closed => Some(path.stroke.width),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(rims(""), [2.0, 8.0]);
    assert_eq!(rims("knob[kind=\"dial\"] { border-width: 3px; }"), [3.0, 3.0]);
}

/// Settings, docked over the views, blurs them behind it where its rule asks, and is sharp with
/// no rule, as it was (#1487 F4); the sheet takes the property there without a notice.
#[test]
fn settings_blurs_the_window_behind_it_only_where_its_rule_asks() {
    let asks = |css: &str| {
        let asked = std::cell::Cell::new(None);
        painted(css, |_| {
            let settings = crate::kit::element::SETTINGS.enter();
            asked.set(Some(super::super::floating::asks_to_blur(settings.style())));
        });
        asked.get().expect("drawn")
    };
    assert!(!asks(""));
    assert!(asks("settings { backdrop-filter: blur(12px); }"));
    assert!(!asks("settings { backdrop-filter: none; }"));
    let sheet = suhina_style::sheet::Sheet::parse("settings { backdrop-filter: blur(12px); }").unwrap();
    assert!(sheet.notices.is_empty(), "{:?}", sheet.notices);
}

/// A box at a fraction of a pixel paints its gradient face on whole pixels, as egui puts its
/// border: a scaled device panel's buttons showed a light edge past their border, on one side or
/// another as the panel moved or zoomed.
#[test]
fn a_box_at_a_fraction_of_a_pixel_paints_its_gradient_on_whole_pixels() {
    prepare(
        "button { background-image: linear-gradient(180deg, #ffffff 0%, #000000 100%); border-width: 1px; border-color: #ff0000; }",
        800.0,
    );
    let ctx = egui::Context::default();
    let mut shapes = Vec::new();
    for _ in 0..3 {
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let _frame = frame(ui);
            let button = test_el("button").enter();
            let rect = Rect::from_min_size(egui::pos2(10.4, 20.3), Vec2::new(30.5, 15.2));
            button.paint_with(
                ui.painter(),
                rect,
                crate::kit::element::Native { radius: 0.0, fill: Color32::TRANSPARENT },
            );
        });
        output.textures_delta.clear();
        shapes = output.shapes;
    }
    skin::configure(&skin::Skin::default());
    let vertices: Vec<egui::Pos2> = shapes
        .iter()
        .filter_map(|shape| match &shape.shape {
            egui::Shape::Mesh(mesh) => Some(mesh.vertices.iter().map(|v| v.pos).collect::<Vec<_>>()),
            _ => None,
        })
        .flatten()
        .collect();
    assert!(!vertices.is_empty(), "the gradient is a mesh");
    let (left, top) = vertices.iter().fold((f32::MAX, f32::MAX), |(x, y), p| (x.min(p.x), y.min(p.y)));
    assert_eq!((left, top), (10.0, 20.0), "the face starts where the border does");
}

/// The out-of-frame lookups read the window's own cascade (#1585): its size, its color map, its
/// faded colors and its `body`, as an element the window paints does.
#[test]
fn out_of_frame_settings_follow_the_window_s_size() {
    let css = "@media (max-width: 1000px) { arrangement { track-height: 48px; } }";
    prepare(css, 800.0);
    assert_eq!(super::super::style_class::theme_track_height(), Some(48.0));
    prepare(css, 1280.0);
    assert_eq!(super::super::style_class::theme_track_height(), None);
    skin::configure(&skin::Skin::default());
}

#[test]
fn out_of_frame_settings_take_the_theme_s_color_map_and_the_window_s_fade() {
    use super::super::element::TOOLTIP;
    let panel = Color32::from_rgb(0x20, 0x40, 0x80);
    set_colors(&[("panel-background".to_owned(), panel)].into());
    prepare("tooltip { background-color: var(--panel-background); }", 800.0);
    assert_eq!(settings_of(&[TOOLTIP]).map(|style| style.background), Some(panel));
    // Over a backdrop the window's panel color is faded, for a tooltip's frame too.
    let ctx = egui::Context::default();
    set_window_opacity(&ctx, 0.5);
    prepare("tooltip { background-color: var(--panel-background); }", 800.0);
    let faded = settings_of(&[TOOLTIP]).map(|style| style.background);
    set_window_opacity(&ctx, 1.0);
    set_colors(&theme::Colors::new());
    skin::configure(&skin::Skin::default());
    assert_eq!(faded, Some(panel.gamma_multiply(0.5)));
}

#[test]
fn out_of_frame_settings_see_the_window_under_body() {
    use super::super::element::TOOLTIP;
    prepare("body > window tooltip { border-radius: 9px; }", 800.0);
    let radius = settings_of(&[TOOLTIP]).map(|style| style.radius);
    skin::configure(&skin::Skin::default());
    assert_eq!(radius, Some(9.0));
}

#[test]
fn an_out_of_frame_lookup_while_the_engine_is_busy_gives_none() {
    use super::super::element::TOOLTIP;
    prepare("tooltip { border-radius: 9px; }", 800.0);
    let busy = ENGINE.with(|engine| {
        let _held = engine.borrow_mut();
        settings_of(&[TOOLTIP])
    });
    let free = settings_of(&[TOOLTIP]).map(|style| style.radius);
    skin::configure(&skin::Skin::default());
    assert!(busy.is_none());
    assert_eq!(free, Some(9.0));
}

/// A theme on the user-agent sheet alone (`"base": "none"`) frames its pop-ups (context menus,
/// drop-downs) and tooltips in the user-agent's opaque background, over egui's own fill (the
/// window's frame, `widget[kind="window"]`, which that sheet leaves clear), so they never show
/// through.
#[test]
fn without_the_base_sheet_pop_ups_and_tooltips_are_opaque() {
    use crate::kit::element::{POPUP, TOOLTIP};
    use crate::kit::floating::{Frame, frame};
    let ctx = egui::Context::default();
    skin::configure(&skin::Skin { css: Some(Arc::from("")), base: false, ..Default::default() });
    ctx.run_ui(Default::default(), |ui| begin_frame(ui)).textures_delta.clear();
    let floor = scoped(&["window".into()]).unwrap().background;
    assert_eq!(floor.a(), 255);
    let egui_frame = Frame {
        rect: egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(100.0, 60.0)),
        radius: egui::CornerRadius::ZERO,
        // egui's frame, in its window fill: what the window's frame gives, clear here.
        fill: ctx.global_style().visuals.window_fill,
        stroke: egui::Stroke::NONE,
        shadow: Vec::new(),
    };
    for name in [POPUP, TOOLTIP] {
        let painted = frame(&ctx, name, &egui_frame, 1.0).expect("the sheet's frame");
        let fills: Vec<Color32> = painted
            .under
            .iter()
            .filter_map(|shape| match shape {
                egui::Shape::Rect(rect) => Some(rect.fill),
                _ => None,
            })
            .collect();
        assert!(fills.contains(&floor), "{} in {fills:?}", name.name());
    }
    skin::configure(&skin::Skin::default());
}

#[test]
fn parsed_sheet_shares_valid_sheets_across_threads_and_rejects_broken_syntax() {
    let cache = Arc::new(native::SheetCache::default());
    let css = "button { background-color: #224466; border-radius: 3px; }";
    let first = cache.get_or_parse(css).expect("valid sheet");
    let worker_cache = Arc::clone(&cache);
    let second = std::thread::spawn(move || worker_cache.get_or_parse(css).expect("cached sheet")).join().unwrap();
    assert!(Arc::ptr_eq(&first, &second), "threads share the parsed Sheet");
    assert!(cache.get_or_parse("button { content: \"open\n }").is_none());
    assert!(native::parsed_sheet("button { content: \"open\n }").is_none());
}

/// [`full_window`] with the Arrangement view's mixer: `wanted` points of content, 70 at the least,
/// with 160 left for the view.
fn mixer_window(height: f32, wanted: f32) -> WindowInput {
    let mut input = full_window(Vec2::new(1000.0, height));
    input.set(Region::Mixer, [None, Some(wanted)]);
    input.mixer_room = Some((70.0, 160.0));
    input
}
/// Under the view and over the detail area, beside the browser, with its splitter's 6 points; as
/// wide as the view with the detail area below the browser too, or beside the view.
#[test]
fn the_mixer_lies_between_the_view_and_the_detail_area() {
    prepare("", 1000.0);
    for detail in [DetailPlace::Below, DetailPlace::FullWidth, DetailPlace::Beside] {
        let mut input = WindowInput { detail, ..mixer_window(800.0, 180.0) };
        if detail == DetailPlace::Beside {
            input.set(Region::Detail, [Some(300.0), None]);
        }
        let laid = window(&input).unwrap();
        let (main, mixer) = (laid.rect(Region::Main).unwrap(), laid.rect(Region::Mixer).unwrap());
        let area = laid.rect(Region::Detail).unwrap();
        assert_eq!((mixer.height(), mixer.top() - main.bottom()), (180.0, 6.0), "{detail:?}");
        assert_eq!((mixer.left(), mixer.right()), (main.left(), main.right()), "{detail:?}");
        if detail == DetailPlace::Beside {
            assert_eq!((area.top(), area.bottom()), (main.top(), mixer.bottom()));
        } else {
            assert_eq!((area.top() - mixer.bottom(), area.height()), (6.0, 200.0), "{detail:?}");
        }
        assert!(laid.mixer_follows && !laid.mixer_left_out, "{detail:?}");
    }
    skin::configure(&skin::Skin::default());
}
/// With less room the mixer is lower, then not there at all; the detail area keeps its height and
/// the view its least one while the mixer is there. A theme's template from before the mixer has
/// it along the bottom of the view, by the same limits.
#[test]
fn the_mixer_gives_way_to_the_view_and_the_detail_area() {
    let old = "window { grid-template-rows: auto auto auto auto auto minmax(0, 1fr) auto auto auto; \
               grid-template-areas: 'menu menu menu menu' 'tabs tabs tabs tabs' 'toolbar toolbar toolbar toolbar' \
               'top top top top' 'notice notice notice notice' 'left main side right' 'left detail detail right' \
               'bottom bottom bottom bottom' 'status status status status'; }";
    for css in ["", old] {
        prepare(css, 1000.0);
        let (mut lower, mut gone) = (false, false);
        for height in (400..=800).rev().step_by(10) {
            let laid = window(&mixer_window(height as f32, 180.0)).unwrap();
            let main = laid.rect(Region::Main).unwrap();
            assert_eq!(laid.rect(Region::Detail).unwrap().height(), 200.0, "{height}: {css}");
            let Some(mixer) = laid.rect(Region::Mixer) else {
                gone = true;
                assert!(laid.mixer_left_out, "{height}: {css}");
                continue;
            };
            assert!(!gone, "gone, it stays away in a lower window ({height}): {css}");
            assert_eq!(mixer.top() - main.bottom(), 6.0, "{height}: {css}");
            assert!(mixer.height() >= 70.0 && main.height() >= 160.0, "{height}: {mixer:?} {main:?} {css}");
            if mixer.height() < 180.0 {
                lower = true;
                assert_eq!(main.height(), 160.0, "it gives no more than the view needs ({height}): {css}");
            }
            assert!(laid.mixer_follows, "{css}");
        }
        assert!(lower && gone, "lower: {lower}, gone: {gone}: {css}");
    }
    skin::configure(&skin::Skin::default());
}
/// `display: none` hides it, under an older template too, and a height of the sheet's own takes its
/// splitter away.
#[test]
fn a_theme_hides_or_sizes_the_mixer() {
    let old = "window { grid-template-areas: 'menu menu menu menu' 'tabs tabs tabs tabs' \
               'toolbar toolbar toolbar toolbar' 'top top top top' 'notice notice notice notice' \
               'left main side right' 'left detail detail right' 'bottom bottom bottom bottom' \
               'status status status status'; }";
    for css in ["#panel-mixer { display: none; }".to_owned(), format!("{old} #panel-mixer {{ display: none; }}")] {
        prepare(&css, 1000.0);
        let laid = window(&mixer_window(800.0, 180.0)).unwrap();
        assert_eq!(laid.rect(Region::Mixer), None, "{css}");
        assert!(!laid.mixer_left_out, "hidden, not without room: {css}");
    }
    prepare("#panel-mixer { height: 120px; }", 1000.0);
    let laid = window(&mixer_window(800.0, 180.0)).unwrap();
    assert_eq!(laid.rect(Region::Mixer).map(|rect| rect.height()), Some(120.0));
    assert!(!laid.mixer_follows);
    skin::configure(&skin::Skin::default());
}
