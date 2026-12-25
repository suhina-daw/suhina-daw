// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The Violin panel: a compact performance page and an expanded editor with every parameter.
//! Every control is a typed SDK widget or a theme-aware drawing.

use suhina_device_sdk::builtin::Layout;
use suhina_device_sdk::ui::{
    CustomControl, DeviceUi, Draw, TextAlign, TextFormat, UiBinding, UiExpression, UiGesture, UiValue, Widget,
};

use crate::PARAMS;

const COMPACT_WIDTH: f32 = 920.0;
const COMPACT_HEIGHT: f32 = 168.0;
const EXPANDED_WIDTH: f32 = 1080.0;
const EXPANDED_HEIGHT: f32 = 330.0;

/// The instrument's layout: the compact panel and the expanded editor.
const SPECTRAL_UNSUPPORTED: [&str; 30] = [
    "bow_force",
    "bow_speed",
    "rosin",
    "finger_pressure",
    "vibrato_rate",
    "damping",
    "body",
    "body_knock",
    "string_prep",
    "quality",
    "play_mode",
    "legato_time",
    "vibrato_delay",
    "attack_sharpness",
    "humanize",
    "auto_bow",
    "expression_min",
    "expression_max",
    "bow_reversal",
    "shift_feathering",
    "string_crossing_dip",
    "legato_threshold",
    "hair_tilt",
    "stroke_variation",
    "bow_engagement",
    "pressure_vibrato",
    "string_resonance",
    "body_air",
    "chord_roll",
    "performance_profile",
];

pub fn layout() -> Layout {
    let mut compact = compact();
    let mut expanded = expanded();
    for ui in [&mut compact, &mut expanded] {
        for control in &mut ui.controls {
            let bound = control
                .x
                .as_ref()
                .into_iter()
                .chain(control.y.as_ref())
                .any(|binding| SPECTRAL_UNSUPPORTED.contains(&binding.parameter.as_str()));
            if bound {
                control.disabled_when = Some(UiValue::parameter("engine", false).equals(1.0));
                control.disabled_tooltip = "Spectral engine does not support this".into();
            }
        }
    }
    Layout { ui: Some(compact), expanded: Some(expanded), ..Layout::default() }
}

fn hidden_parameters() -> Vec<String> {
    PARAMS.iter().map(|p| p.id.to_string()).collect()
}

#[allow(clippy::too_many_arguments)]
fn push(
    ui: &mut DeviceUi,
    id: String,
    name: &str,
    bounds: [f32; 4],
    widget: Option<Widget>,
    gesture: UiGesture,
    x: Option<UiBinding>,
    y: Option<UiBinding>,
    tooltip: &str,
) {
    ui.controls.push(CustomControl {
        id,
        name: name.into(),
        tooltip: tooltip.into(),
        bounds,
        widget,
        gesture,
        x,
        y,
        drawing: vec![],
        visible_when: None,
        disabled_when: None,
        disabled_tooltip: String::new(),
    });
}

fn label(ui: &mut DeviceUi, text: &str, bounds: [f32; 4]) {
    push(
        ui,
        format!("label_{}", ui.controls.len()),
        text,
        bounds,
        Some(Widget::Label { label: text.into() }),
        UiGesture::Drag,
        None,
        None,
        "",
    );
}

fn graphic(ui: &mut DeviceUi, name: &str, bounds: [f32; 4], drawing: Vec<Draw>) {
    push(
        ui,
        format!("graphic_{}", ui.controls.len()),
        name,
        bounds,
        Some(Widget::Graphic { drawing }),
        UiGesture::Drag,
        None,
        None,
        name,
    );
}

fn section_title(ui: &mut DeviceUi, title: &str, bounds: [f32; 4]) {
    graphic(
        ui,
        title,
        bounds,
        vec![Draw::Text {
            position: [0.0.into(), 0.0.into()],
            text: title.into(),
            size: 10.0,
            color: [3, 1, 5, 255],
            parameter: None,
            decimals: 0,
            align: TextAlign::Left,
            format: TextFormat::Number,
        }],
    );
}

fn section_lines(ui: &mut DeviceUi, width: f32, height: f32, vertical: &[f32]) {
    let color = [3, 1, 4, 120];
    let drawing: Vec<Draw> = vertical
        .iter()
        .map(|&x| Draw::Line { from: [x.into(), 4.0.into()], to: [x.into(), (height - 4.0).into()], color, width: 1.0 })
        .collect();
    if !drawing.is_empty() {
        graphic(ui, "Section dividers", [0.0, 0.0, width, height], drawing);
    }
}

fn toggle(ui: &mut DeviceUi, id: &str, caption: &str, bounds: [f32; 4], tooltip: &str) {
    let x = UiBinding::new(id);
    push(
        ui,
        format!("{id}_toggle"),
        caption,
        bounds,
        Some(Widget::Button { label: caption.into(), off_label: Some("Off".into()), indicator: false }),
        UiGesture::Toggle,
        Some(x),
        None,
        tooltip,
    );
}

fn menu(ui: &mut DeviceUi, id: &str, caption: &str, bounds: [f32; 4], tooltip: &str) {
    let x = UiBinding::new(id);
    push(ui, format!("{id}_menu"), caption, bounds, Some(Widget::Menu), UiGesture::Menu, Some(x), None, tooltip);
}

/// Live readout of the smoothed expression value driving the bow (device readout 0).
fn expression_display(width: f32, height: f32) -> Vec<Draw> {
    let readout = UiValue::Expression(Box::new(UiExpression::Readout { index: 0 }));
    let clamped = UiValue::Expression(Box::new(UiExpression::Max {
        a: UiValue::from(0.0),
        b: UiValue::Expression(Box::new(UiExpression::Min { a: UiValue::from(1.0), b: readout.clone() })),
    }));
    let percent = clamped.clone() * 100.0.into();
    let bar = (width - 8.0).max(0.0);
    let bar_y = (height - 4.0).max(0.0);
    vec![
        Draw::Text {
            position: [4.0.into(), 2.0.into()],
            text: "Expression".into(),
            size: 9.0,
            color: [3, 1, 5, 255],
            parameter: None,
            decimals: 0,
            align: TextAlign::Left,
            format: TextFormat::Number,
        },
        Draw::Value {
            position: [(width - 42.0).max(0.0).into(), 2.0.into()],
            value: percent,
            prefix: String::new(),
            suffix: "%".into(),
            color: [3, 0, 3, 255],
            size: 10.0,
            decimals: 0,
            align: TextAlign::Left,
        },
        Draw::Rect { rect: [4.0.into(), bar_y.into(), bar.into(), 3.0.into()], color: [3, 1, 3, 255], radius: 1.0 },
        Draw::Rect {
            rect: [4.0.into(), bar_y.into(), (clamped * bar.into()), 3.0.into()],
            color: [3, 0, 2, 230],
            radius: 1.0,
        },
    ]
}

fn add_controls(ui: &mut DeviceUi, y: f32, dial_height: f32) {
    let dial_w = 36.0;
    let step = 40.0;
    let row1 = y;
    let row2 = row1 + 16.0 + dial_height + 8.0;
    let controls_y = row2 + 16.0 + dial_height + 6.0;

    // Row 1: Bow, Fingers, Strings & Body, Output / Finish.
    let bow_x = 4.0;
    section_title(ui, "BOW", [bow_x + 2.0, row1, 80.0, 14.0]);
    let bow = [
        ("bow_force", "Force", TextFormat::Number, 2, "Normal force of the bow on the string, in newtons"),
        ("bow_speed", "Speed", TextFormat::Number, 2, "Bow travel speed, in metres per second"),
        (
            "bridge_distance",
            "Point",
            TextFormat::Number,
            0,
            "Sounding point distance from the bridge in millimetres: near is sul ponticello, far is sul tasto",
        ),
        ("rosin", "Rosin", TextFormat::Percent, 0, "Rosin friction, from slippery to grippy"),
        (
            "hair_tilt",
            "Tilt",
            TextFormat::Percent,
            0,
            "Hair tilt / contact character: edge versus full-hair contact changes bite, brightness and noise",
        ),
        (
            "bow_engagement",
            "Engage",
            TextFormat::Percent,
            0,
            "Bow engagement: lifted/airy versus planted contact force",
        ),
        ("bow_noise", "Noise", TextFormat::Percent, 0, "Seeded bow-hair unevenness during sliding"),
        (
            "attack_sharpness",
            "Attack",
            TextFormat::Percent,
            0,
            "Attack sharpness: soft entry through fast accented martele bite",
        ),
    ];
    for (i, (id, caption, format, decimals, tip)) in bow.iter().enumerate() {
        dial_size(
            ui,
            id,
            caption,
            [bow_x + i as f32 * step, row1 + 16.0, dial_w, dial_height],
            *format,
            *decimals,
            tip,
        );
    }

    let fingers_x = 330.0;
    section_title(ui, "FINGERS", [fingers_x + 2.0, row1, 90.0, 14.0]);
    let fingers = [
        (
            "finger_pressure",
            "Press",
            TextFormat::Percent,
            0,
            "Finger-pad pressure; light is harmonic or buzzing, firm stops the pitch",
        ),
        ("vibrato_depth", "Depth", TextFormat::Number, 0, "Vibrato depth in cents"),
        ("vibrato_rate", "Rate", TextFormat::Frequency, 1, "Vibrato rate in hertz"),
        ("vibrato_delay", "Delay", TextFormat::Seconds, 2, "Delay before vibrato fades in on a held note"),
        (
            "pressure_vibrato",
            "P.Vib",
            TextFormat::Percent,
            0,
            "Pressure-coupled vibrato: firmer finger pressure develops width before rate and calms on release",
        ),
    ];
    for (i, (id, caption, format, decimals, tip)) in fingers.iter().enumerate() {
        dial_size(
            ui,
            id,
            caption,
            [fingers_x + i as f32 * step, row1 + 16.0, dial_w, dial_height],
            *format,
            *decimals,
            tip,
        );
    }

    let strings_x = 536.0;
    section_title(ui, "STRINGS & BODY", [strings_x + 2.0, row1, 140.0, 14.0]);
    let strings = [
        ("damping", "Damp", TextFormat::Percent, 0, "String damping: decay time and high-frequency loss"),
        (
            "release",
            "Bow Lift",
            TextFormat::Seconds,
            2,
            "Bow lift and decay time after note-off: ramps bow energy down naturally",
        ),
        ("body", "Body", TextFormat::Percent, 0, "Body resonance coupling"),
        (
            "body_air",
            "Air",
            TextFormat::Percent,
            0,
            "Body / air balance: adds high-passed bridge-presence air above the modal body",
        ),
        ("string_resonance", "Reso", TextFormat::Percent, 0, "Shared open/unplayed string sympathetic resonance mix"),
        ("body_knock", "Knock", TextFormat::Percent, 0, "Body Knock / Prep: tap or excite the body modes"),
        ("string_prep", "Prep", TextFormat::Percent, 0, "Body Knock / Prep: prepared-string damping and buzz"),
    ];
    for (i, (id, caption, format, decimals, tip)) in strings.iter().enumerate() {
        dial_size(
            ui,
            id,
            caption,
            [strings_x + i as f32 * step, row1 + 16.0, dial_w, dial_height],
            *format,
            *decimals,
            tip,
        );
    }

    let output_x = 826.0;
    section_title(ui, "OUTPUT & FINISH", [output_x + 2.0, row1, 140.0, 14.0]);
    let output = [
        ("volume", "Volume", TextFormat::Decibels, 1, "Output volume in decibels"),
        ("pan", "Pan", TextFormat::Balance, 2, "Stereo balance"),
        (
            "mic_blend",
            "Mic",
            TextFormat::Percent,
            0,
            "Near / far microphone blend: far darkens and softens the direct sound",
        ),
        ("room", "Room", TextFormat::Percent, 0, "Early-reflection room tail level"),
        ("finish", "Finish", TextFormat::Percent, 0, "Output finish tone tilt: dark below 50%, bright above"),
    ];
    for (i, (id, caption, format, decimals, tip)) in output.iter().enumerate() {
        dial_size(
            ui,
            id,
            caption,
            [output_x + i as f32 * step, row1 + 16.0, dial_w, dial_height],
            *format,
            *decimals,
            tip,
        );
    }

    // Row 2: Performance, Articulation and Profile menus.
    let performance_x = 4.0;
    section_title(ui, "PERFORMANCE", [performance_x + 2.0, row2, 110.0, 14.0]);
    let performance = [
        ("legato_time", "Glide", TextFormat::Seconds, 2, "Transition / glide time, scaled by interval and velocity"),
        (
            "humanize",
            "Human",
            TextFormat::Percent,
            0,
            "Seeded stroke humanization: bow asymmetry, rosin/attack jitter, intonation drift",
        ),
        ("stroke_variation", "Stroke", TextFormat::Percent, 0, "Extra seeded variation between bow strokes"),
        (
            "expression_min",
            "Exp Min",
            TextFormat::Percent,
            0,
            "Lowest physical bow-energy used at 0% expression; stays above the safe 30% floor",
        ),
        ("expression_max", "Exp Max", TextFormat::Percent, 0, "Highest physical bow-energy used at 100% expression"),
        (
            "bow_reversal",
            "Rev Win",
            TextFormat::Seconds,
            3,
            "Micro bow-reversal window before a separated new bow stroke",
        ),
        (
            "shift_feathering",
            "Feather",
            TextFormat::Percent,
            0,
            "Brief finger-pad pressure feathering during wide pitch shifts",
        ),
        (
            "string_crossing_dip",
            "X Dip",
            TextFormat::Percent,
            0,
            "Subtle bow-force/bridge dip when shifting to another string",
        ),
        (
            "legato_threshold",
            "Legato",
            TextFormat::Number,
            0,
            "Gap in milliseconds below which the next note is treated as legato",
        ),
        (
            "chord_roll",
            "Roll",
            TextFormat::Seconds,
            2,
            "Rolled chord attack delay between simultaneous notes; 0 starts them together",
        ),
    ];
    for (i, (id, caption, format, decimals, tip)) in performance.iter().enumerate() {
        dial_size(
            ui,
            id,
            caption,
            [performance_x + i as f32 * step, row2 + 16.0, dial_w, dial_height],
            *format,
            *decimals,
            tip,
        );
    }

    section_title(ui, "ARTICULATION & PROFILE", [414.0, row2, 260.0, 14.0]);
    menu(
        ui,
        "articulation",
        "Articulation",
        [414.0, row2 + 16.0, 170.0, 20.0],
        "Detache, Martele, Spiccato, Tremolo or Retake stroke style",
    );
    menu(
        ui,
        "harmonic",
        "Harmonic",
        [592.0, row2 + 16.0, 200.0, 20.0],
        "Natural or artificial harmonic node state (octave, twelfth or fifteenth)",
    );
    menu(
        ui,
        "performance_profile",
        "Profile",
        [800.0, row2 + 16.0, 240.0, 20.0],
        "Performance profile tuning smoothing, vibrato coupling, noise floor and resonance",
    );
    menu(
        ui,
        "engine",
        "Engine",
        [414.0, row2 + 44.0, 160.0, 20.0],
        "Spectral: the vendored FFT bowed-string model (default); Waveguide: the physical strings-core model",
    );

    // Control strip: switches and choice menus.
    toggle(ui, "mute", "Mute", [4.0, controls_y, 104.0, 20.0], "Practice mute: darkens and damps the string and body");
    toggle(
        ui,
        "pizzicato",
        "Pizzicato",
        [116.0, controls_y, 104.0, 20.0],
        "Pluck notes started while on instead of bowing them",
    );
    menu(
        ui,
        "quality",
        "Quality",
        [228.0, controls_y, 112.0, 20.0],
        "Low / Balanced / High: body modal count, sympathetic coupling and solver-rate oversampling",
    );
    menu(
        ui,
        "play_mode",
        "Play Mode",
        [348.0, controls_y, 124.0, 20.0],
        "Expression with the performance layer, LegatoMono, or RawPhysics bypass",
    );
    menu(
        ui,
        "expression_cc",
        "Expression CC",
        [480.0, controls_y, 128.0, 20.0],
        "Continuous energy source: CC11 Expression, CC1 Mod Wheel, or Aftertouch",
    );
    toggle(
        ui,
        "auto_bow",
        "Auto Bow",
        [616.0, controls_y, 112.0, 20.0],
        "Alternate down/up bow direction on new strokes; resets to down after a phrase gap",
    );
    toggle(
        ui,
        "post_on",
        "Room / Finish",
        [736.0, controls_y, 124.0, 20.0],
        "Enable the optional post-body room, near/far mic blend and finish tone stage",
    );
    graphic(ui, "Expression value", [880.0, controls_y, 188.0, 20.0], expression_display(188.0, 20.0));
}

#[allow(clippy::too_many_arguments)]
fn dial_size(
    ui: &mut DeviceUi,
    id: &str,
    caption: &str,
    bounds: [f32; 4],
    format: TextFormat,
    decimals: usize,
    tooltip: &str,
) {
    let y = UiBinding { parameter: id.into(), logarithmic: false, drag_scale: 1.0 };
    push(
        ui,
        format!("{id}_dial"),
        caption,
        bounds,
        Some(Widget::Dial { label: caption.into(), decimals, format, image: None, readout: None }),
        UiGesture::Drag,
        None,
        Some(y),
        tooltip,
    );
}

fn compact() -> DeviceUi {
    let mut ui = DeviceUi {
        size: [COMPACT_WIDTH, COMPACT_HEIGHT],
        viewport_size: Some([COMPACT_WIDTH, COMPACT_HEIGHT]),
        hidden_parameters: hidden_parameters(),
        accent_on: true,
        ..DeviceUi::default()
    };
    let dial_w = 36.0;
    let step = 40.0;
    let top = 2.0;
    let dial_y = top + 16.0;
    let dial_height = 106.0;
    let controls_y = dial_y + dial_height + 6.0;
    section_lines(&mut ui, COMPACT_WIDTH, 158.0, &[286.0, 494.0, 662.0]);

    section_title(&mut ui, "BOW", [6.0, top, 80.0, 14.0]);
    let bow = [
        ("bow_force", "Force", TextFormat::Number, 2, "Normal force of the bow on the string, in newtons"),
        ("bow_speed", "Speed", TextFormat::Number, 2, "Bow travel speed, in metres per second"),
        (
            "bridge_distance",
            "Point",
            TextFormat::Number,
            0,
            "Sounding point distance from the bridge in millimetres: near is sul ponticello, far is sul tasto",
        ),
        ("rosin", "Rosin", TextFormat::Percent, 0, "Rosin friction, from slippery to grippy"),
        (
            "hair_tilt",
            "Tilt",
            TextFormat::Percent,
            0,
            "Hair tilt / contact character: edge versus full-hair contact changes bite, brightness and noise",
        ),
        (
            "bow_engagement",
            "Engage",
            TextFormat::Percent,
            0,
            "Bow engagement: lifted/airy versus planted contact force",
        ),
        (
            "attack_sharpness",
            "Attack",
            TextFormat::Percent,
            0,
            "Attack sharpness: soft entry through fast accented martele bite",
        ),
    ];
    for (i, (id, caption, format, decimals, tip)) in bow.iter().enumerate() {
        dial_size(&mut ui, id, caption, [4.0 + i as f32 * step, dial_y, dial_w, dial_height], *format, *decimals, tip);
    }

    section_title(&mut ui, "FINGERS", [294.0, top, 90.0, 14.0]);
    let fingers = [
        (
            "finger_pressure",
            "Press",
            TextFormat::Percent,
            0,
            "Finger-pad pressure; light is harmonic or buzzing, firm stops the pitch",
        ),
        ("vibrato_depth", "Depth", TextFormat::Number, 0, "Vibrato depth in cents"),
        ("vibrato_rate", "Rate", TextFormat::Frequency, 1, "Vibrato rate in hertz"),
        ("vibrato_delay", "Delay", TextFormat::Seconds, 2, "Delay before vibrato fades in on a held note"),
        (
            "pressure_vibrato",
            "P.Vib",
            TextFormat::Percent,
            0,
            "Pressure-coupled vibrato: firmer finger pressure develops width before rate and calms on release",
        ),
    ];
    for (i, (id, caption, format, decimals, tip)) in fingers.iter().enumerate() {
        dial_size(
            &mut ui,
            id,
            caption,
            [292.0 + i as f32 * step, dial_y, dial_w, dial_height],
            *format,
            *decimals,
            tip,
        );
    }

    section_title(&mut ui, "STRINGS & BODY", [502.0, top, 140.0, 14.0]);
    let strings = [
        ("damping", "Damp", TextFormat::Percent, 0, "String damping: decay time and high-frequency loss"),
        (
            "release",
            "Bow Lift",
            TextFormat::Seconds,
            2,
            "Bow lift and decay time after note-off: ramps bow energy down naturally",
        ),
        ("body", "Body", TextFormat::Percent, 0, "Body resonance coupling"),
        ("string_resonance", "Reso", TextFormat::Percent, 0, "Shared open/unplayed string sympathetic resonance mix"),
    ];
    for (i, (id, caption, format, decimals, tip)) in strings.iter().enumerate() {
        dial_size(
            &mut ui,
            id,
            caption,
            [500.0 + i as f32 * step, dial_y, dial_w, dial_height],
            *format,
            *decimals,
            tip,
        );
    }

    section_title(&mut ui, "OUTPUT", [670.0, top, 70.0, 14.0]);
    let output = [
        ("volume", "Volume", TextFormat::Decibels, 1, "Output volume in decibels"),
        ("pan", "Pan", TextFormat::Balance, 2, "Stereo balance"),
    ];
    for (i, (id, caption, format, decimals, tip)) in output.iter().enumerate() {
        dial_size(
            &mut ui,
            id,
            caption,
            [668.0 + i as f32 * step, dial_y, dial_w, dial_height],
            *format,
            *decimals,
            tip,
        );
    }
    section_title(&mut ui, "EXPRESSION", [752.0, top, 90.0, 14.0]);
    graphic(&mut ui, "Expression value", [752.0, 48.0, 160.0, 28.0], expression_display(160.0, 28.0));

    toggle(
        &mut ui,
        "mute",
        "Mute",
        [4.0, controls_y, 88.0, 20.0],
        "Practice mute: darkens and damps the string and body",
    );
    toggle(
        &mut ui,
        "pizzicato",
        "Pizzicato",
        [96.0, controls_y, 88.0, 20.0],
        "Pluck notes started while on instead of bowing them",
    );
    menu(
        &mut ui,
        "quality",
        "Quality",
        [188.0, controls_y, 92.0, 20.0],
        "Low / Balanced / High: body modal count, sympathetic coupling and solver-rate oversampling",
    );
    menu(
        &mut ui,
        "play_mode",
        "Play Mode",
        [284.0, controls_y, 104.0, 20.0],
        "Expression with the performance layer, LegatoMono, or RawPhysics bypass",
    );
    menu(
        &mut ui,
        "engine",
        "Engine",
        [392.0, controls_y, 88.0, 20.0],
        "Spectral: the vendored FFT bowed-string model (default); Waveguide: the physical strings-core model",
    );
    menu(
        &mut ui,
        "articulation",
        "Articulation",
        [484.0, controls_y, 104.0, 20.0],
        "Detache, Martele, Spiccato, Tremolo or Retake stroke style",
    );
    menu(
        &mut ui,
        "performance_profile",
        "Profile",
        [592.0, controls_y, 100.0, 20.0],
        "Performance profile tuning smoothing, vibrato coupling, noise floor and resonance",
    );
    toggle(
        &mut ui,
        "auto_bow",
        "Auto Bow",
        [696.0, controls_y, 84.0, 20.0],
        "Alternate down/up bow direction on new strokes; resets to down after a phrase gap",
    );
    toggle(
        &mut ui,
        "post_on",
        "Room / Finish",
        [784.0, controls_y, 88.0, 20.0],
        "Enable the optional post-body room, near/far mic blend and finish tone stage",
    );
    ui
}

fn expanded() -> DeviceUi {
    let mut ui = DeviceUi {
        size: [EXPANDED_WIDTH, EXPANDED_HEIGHT],
        viewport_size: Some([EXPANDED_WIDTH, EXPANDED_HEIGHT]),
        hidden_parameters: hidden_parameters(),
        accent_on: true,
        ..DeviceUi::default()
    };
    section_lines(&mut ui, EXPANDED_WIDTH, 300.0, &[326.0, 532.0, 818.0]);
    add_controls(&mut ui, 2.0, 118.0);
    label(
        &mut ui,
        "Profile-driven bowed strings · thermal bow friction · stroke/harmonic states · shared resonance · finish",
        [4.0, 310.0, 620.0, 14.0],
    );
    ui
}
