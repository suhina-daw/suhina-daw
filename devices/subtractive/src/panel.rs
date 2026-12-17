// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The Subtractive panel: a compact performance row and a larger editor with every parameter.
//! Every interactive control is a typed SDK widget or a theme-aware drawing; nothing depends on
//! a particular theme's colors or artwork.

use suhina_device_sdk::builtin::{COMPACT_HEIGHT, Layout};
use suhina_device_sdk::ui::{
    CustomControl, DeviceUi, Draw, NoiseMixSource, OscillatorMixSource, TextAlign, TextFormat, UiBinding, UiExpression,
    UiGesture, UiValue, Widget,
};

use crate::PARAMS;

const COMPACT_WIDTH: f32 = 1080.0;
const EXPANDED_WIDTH: f32 = 1264.0;
const EXPANDED_HEIGHT: f32 = 560.0;

/// The instrument's layout: the compact row and the expanded editor.
pub fn layout() -> Layout {
    Layout { ui: Some(compact()), expanded: Some(expanded()), ..Layout::default() }
}

fn hidden_parameters() -> Vec<String> {
    PARAMS.iter().map(|p| p.id.to_string()).collect()
}

fn equals(parameter: &str, value: f32) -> UiValue {
    UiValue::Expression(Box::new(UiExpression::Equal { a: UiValue::parameter(parameter, false), b: value.into() }))
}

fn show_last(ui: &mut DeviceUi, when: UiValue) {
    if let Some(control) = ui.controls.last_mut() {
        control.visible_when = Some(when);
    }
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

fn section_lines(ui: &mut DeviceUi, width: f32, height: f32, vertical: &[f32], horizontal: &[f32]) {
    let color = [3, 1, 4, 120];
    let mut drawing = Vec::with_capacity(vertical.len() + horizontal.len());
    for &x in vertical {
        drawing.push(Draw::Line {
            from: [x.into(), 4.0.into()],
            to: [x.into(), (height - 4.0).into()],
            color,
            width: 1.0,
        });
    }
    for &y in horizontal {
        drawing.push(Draw::Line {
            from: [4.0.into(), y.into()],
            to: [(width - 4.0).into(), y.into()],
            color,
            width: 1.0,
        });
    }
    graphic(ui, "Section dividers", [0.0, 0.0, width, height], drawing);
}

#[allow(clippy::too_many_arguments)]
fn envelope_widget(
    ui: &mut DeviceUi,
    id: &str,
    name: &str,
    bounds: [f32; 4],
    attack: &str,
    decay: &str,
    level: &str,
    release: Option<&str>,
    tooltip: &str,
) {
    push(
        ui,
        id.into(),
        name,
        bounds,
        Some(Widget::Envelope {
            attack: attack.into(),
            decay: decay.into(),
            level: level.into(),
            release: release.map(Into::into),
        }),
        UiGesture::Position,
        None,
        None,
        tooltip,
    );
}

fn oscillator_scope(
    ui: &mut DeviceUi,
    id: &str,
    name: &str,
    bounds: [f32; 4],
    wave: &str,
    shape: Option<&str>,
    tooltip: &str,
) {
    push(
        ui,
        id.into(),
        name,
        bounds,
        Some(Widget::OscillatorScope { wave: wave.into(), shape: shape.map(Into::into) }),
        UiGesture::Position,
        None,
        None,
        tooltip,
    );
}

#[allow(clippy::too_many_arguments)]
fn oscillator_mix_scope(
    ui: &mut DeviceUi,
    id: &str,
    name: &str,
    bounds: [f32; 4],
    sources: Vec<OscillatorMixSource>,
    noise: Option<NoiseMixSource>,
    tooltip: &str,
) {
    push(
        ui,
        id.into(),
        name,
        bounds,
        Some(Widget::OscillatorMixScope { sources, noise }),
        UiGesture::Position,
        None,
        None,
        tooltip,
    );
}

fn oscillator_source(prefix: &str) -> OscillatorMixSource {
    OscillatorMixSource {
        wave: format!("{prefix}_wave"),
        shape: (prefix == "osc1").then(|| format!("{prefix}_shape")),
        gain: format!("{prefix}_gain"),
        enabled: Some(format!("{prefix}_on")),
        octave: Some(format!("{prefix}_oct")),
        detune: (prefix == "osc2").then(|| "osc2_detune".into()),
    }
}

fn modulation_scope(
    ui: &mut DeviceUi,
    id: &str,
    name: &str,
    bounds: [f32; 4],
    shape: &str,
    amount: Option<&str>,
    tooltip: &str,
) {
    push(
        ui,
        id.into(),
        name,
        bounds,
        Some(Widget::ModulationScope { shape: shape.into(), amount: amount.map(Into::into) }),
        UiGesture::Position,
        None,
        None,
        tooltip,
    );
}

fn cycling_scope(ui: &mut DeviceUi, id: &str, name: &str, bounds: [f32; 4], tilt: &str, hold: &str, tooltip: &str) {
    push(
        ui,
        id.into(),
        name,
        bounds,
        Some(Widget::CyclingScope { tilt: tilt.into(), hold: hold.into() }),
        UiGesture::Position,
        None,
        None,
        tooltip,
    );
}

#[allow(clippy::too_many_arguments)]
fn filter_scope(
    ui: &mut DeviceUi,
    id: &str,
    name: &str,
    bounds: [f32; 4],
    mode: &str,
    cutoff: &str,
    resonance: Option<&str>,
    tooltip: &str,
) {
    push(
        ui,
        id.into(),
        name,
        bounds,
        Some(Widget::FilterScope { mode: mode.into(), cutoff: cutoff.into(), resonance: resonance.map(Into::into) }),
        UiGesture::Position,
        None,
        None,
        tooltip,
    );
}

#[allow(clippy::too_many_arguments)]
fn dial(
    ui: &mut DeviceUi,
    id: &str,
    caption: &str,
    bounds: [f32; 4],
    format: TextFormat,
    decimals: usize,
    logarithmic: bool,
    tooltip: &str,
) {
    let y = UiBinding { parameter: id.into(), logarithmic, drag_scale: 1.0 };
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

fn menu(ui: &mut DeviceUi, id: &str, bounds: [f32; 4], tooltip: &str) {
    let x = UiBinding::new(id);
    push(ui, format!("{id}_menu"), id, bounds, Some(Widget::Menu), UiGesture::Menu, Some(x), None, tooltip);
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

#[allow(clippy::too_many_arguments)]
fn number(
    ui: &mut DeviceUi,
    id: &str,
    name: &str,
    bounds: [f32; 4],
    decimals: usize,
    format: TextFormat,
    center: bool,
    logarithmic: bool,
    tooltip: &str,
) {
    let y = UiBinding { parameter: id.into(), logarithmic, drag_scale: 1.0 };
    push(
        ui,
        format!("{id}_number"),
        name,
        bounds,
        Some(Widget::Number {
            decimals,
            format,
            color: [3, 1, 1, 255],
            center,
            bordered: true,
            prefix: String::new(),
            suffix: String::new(),
        }),
        UiGesture::Drag,
        None,
        Some(y),
        tooltip,
    );
}

fn flow_graphic(width: f32, height: f32) -> Vec<Draw> {
    let fill = [3, 1, 3, 255];
    let text_color = [3, 1, 1, 220];
    let accent = [3, 0, 2, 255];
    let wire = [3, 1, 1, 140];
    let box_x = 0.0;
    let box_w = 58.0;
    let box_h = 18.0;
    let rows = [4.0, 34.0, 64.0];
    let names = ["OSC 1", "OSC 2", "NOISE"];
    let filter_x = 104.0;
    let amp_x = 212.0;
    let mut out = vec![
        Draw::Rect { rect: [0.0.into(), 0.0.into(), width.into(), height.into()], color: [3, 0, 1, 255], radius: 4.0 },
        Draw::Rect { rect: [filter_x.into(), 20.0.into(), 64.0.into(), 46.0.into()], color: fill, radius: 3.0 },
        Draw::Line {
            from: [filter_x.into(), 20.0.into()],
            to: [UiValue::from(filter_x + 64.0), 20.0.into()],
            color: accent,
            width: 1.5,
        },
        Draw::Text {
            position: [(filter_x + 32.0).into(), 34.0.into()],
            text: "FILTER".into(),
            size: 9.0,
            color: text_color,
            parameter: None,
            decimals: 0,
            align: TextAlign::Center,
            format: TextFormat::Number,
        },
        Draw::Rect { rect: [amp_x.into(), 26.0.into(), 56.0.into(), 34.0.into()], color: fill, radius: 3.0 },
        Draw::Line {
            from: [amp_x.into(), 26.0.into()],
            to: [UiValue::from(amp_x + 56.0), 26.0.into()],
            color: [3, 0, 3, 255],
            width: 1.5,
        },
        Draw::Text {
            position: [(amp_x + 28.0).into(), 38.0.into()],
            text: "AMP".into(),
            size: 9.0,
            color: text_color,
            parameter: None,
            decimals: 0,
            align: TextAlign::Center,
            format: TextFormat::Number,
        },
        Draw::Line {
            from: [(filter_x + 64.0).into(), 43.0.into()],
            to: [amp_x.into(), 43.0.into()],
            color: wire,
            width: 1.0,
        },
        Draw::Line {
            from: [(filter_x + 64.0).into(), 43.0.into()],
            to: [(filter_x + 82.0).into(), 43.0.into()],
            color: accent,
            width: 1.0,
        },
    ];
    for (i, name) in names.iter().enumerate() {
        let y = rows[i];
        out.push(Draw::Rect { rect: [box_x.into(), y.into(), box_w.into(), box_h.into()], color: fill, radius: 3.0 });
        out.push(Draw::Rect {
            rect: [box_x.into(), y.into(), 3.0.into(), box_h.into()],
            color: [3, 0, (2 + i as u8), 255],
            radius: 1.5,
        });
        out.push(Draw::Text {
            position: [(box_x + box_w / 2.0 + 1.0).into(), (y + 4.0).into()],
            text: (*name).into(),
            size: 9.0,
            color: text_color,
            parameter: None,
            decimals: 0,
            align: TextAlign::Center,
            format: TextFormat::Number,
        });
        out.push(Draw::Line {
            from: [(box_x + box_w).into(), (y + box_h / 2.0).into()],
            to: [filter_x.into(), 43.0.into()],
            color: wire,
            width: 1.0,
        });
    }
    out
}

fn peak_meter(width: f32, height: f32) -> Vec<Draw> {
    let readout = |index: u8| UiValue::Expression(Box::new(UiExpression::Readout { index }));
    let fraction = |index: u8| {
        let value = readout(index);
        let clamped = UiValue::Expression(Box::new(UiExpression::Max { a: UiValue::from(0.0), b: value }));
        UiValue::Expression(Box::new(UiExpression::Min { a: UiValue::from(1.0), b: clamped }))
    };
    let bar = width - 4.0;
    vec![
        Draw::Rect { rect: [0.0.into(), 0.0.into(), width.into(), height.into()], color: [3, 0, 1, 255], radius: 2.0 },
        Draw::Rect {
            rect: [2.0.into(), 2.0.into(), fraction(3) * bar.into(), 3.0.into()],
            color: [3, 0, 2, 230],
            radius: 1.0,
        },
        Draw::Rect {
            rect: [2.0.into(), 7.0.into(), fraction(4) * bar.into(), 3.0.into()],
            color: [3, 0, 3, 230],
            radius: 1.0,
        },
    ]
}

fn compact() -> DeviceUi {
    let mut ui = DeviceUi {
        size: [COMPACT_WIDTH, COMPACT_HEIGHT],
        viewport_size: Some([COMPACT_WIDTH, COMPACT_HEIGHT]),
        hidden_parameters: hidden_parameters(),
        accent_on: true,
        ..DeviceUi::default()
    };
    let x = [4.0, 148.0, 292.0, 428.0, 620.0, 808.0, 952.0];
    section_lines(&mut ui, COMPACT_WIDTH, COMPACT_HEIGHT, &[146.0, 290.0, 426.0, 618.0, 806.0, 950.0], &[]);

    // Osc 1.
    let ox = x[0];
    section_title(&mut ui, "OSC 1", [ox + 2.0, 4.0, 62.0, 14.0]);
    toggle(&mut ui, "osc1_on", "On", [ox + 90.0, 4.0, 46.0, 16.0], "Toggle oscillator 1");
    menu(&mut ui, "osc1_wave", [ox + 2.0, 24.0, 136.0, 20.0], "Oscillator 1 waveform");
    dial(
        &mut ui,
        "osc1_oct",
        "Oct",
        [ox + 2.0, 46.0, 66.0, 86.0],
        TextFormat::Number,
        0,
        false,
        "Octave transpose of oscillator 1",
    );
    dial(
        &mut ui,
        "osc1_shape",
        "Shape",
        [ox + 72.0, 46.0, 66.0, 86.0],
        TextFormat::Percent,
        0,
        false,
        "Waveform-specific Shape of oscillator 1",
    );
    oscillator_scope(
        &mut ui,
        "osc1_scope",
        "Oscillator 1 waveform",
        [ox + 2.0, 136.0, 136.0, 24.0],
        "osc1_wave",
        Some("osc1_shape"),
        "Oscillator 1 live waveform",
    );

    // Osc 2.
    let ox = x[1];
    section_title(&mut ui, "OSC 2", [ox + 2.0, 4.0, 62.0, 14.0]);
    toggle(&mut ui, "osc2_on", "On", [ox + 90.0, 4.0, 46.0, 16.0], "Toggle oscillator 2");
    menu(&mut ui, "osc2_wave", [ox + 2.0, 24.0, 136.0, 20.0], "Oscillator 2 waveform");
    dial(
        &mut ui,
        "osc2_oct",
        "Oct",
        [ox + 2.0, 46.0, 66.0, 86.0],
        TextFormat::Number,
        0,
        false,
        "Octave transpose of oscillator 2",
    );
    dial(
        &mut ui,
        "osc2_detune",
        "Detune",
        [ox + 72.0, 46.0, 66.0, 86.0],
        TextFormat::Number,
        2,
        false,
        "Fine detune of oscillator 2 in semitones",
    );
    oscillator_scope(
        &mut ui,
        "osc2_scope",
        "Oscillator 2 waveform",
        [ox + 2.0, 136.0, 136.0, 24.0],
        "osc2_wave",
        None,
        "Oscillator 2 live waveform",
    );

    // Oscillator mix.
    let ox = x[2];
    section_title(&mut ui, "OSC MIX", [ox + 2.0, 4.0, 66.0, 14.0]);
    toggle(&mut ui, "noise_on", "Noise", [ox + 72.0, 4.0, 58.0, 16.0], "Toggle the white-noise generator");
    dial(
        &mut ui,
        "osc1_gain",
        "Osc 1",
        [ox + 2.0, 46.0, 40.0, 86.0],
        TextFormat::Decibels,
        0,
        false,
        "Oscillator 1 level into the filter or mix",
    );
    dial(
        &mut ui,
        "osc2_gain",
        "Osc 2",
        [ox + 45.0, 46.0, 40.0, 86.0],
        TextFormat::Decibels,
        0,
        false,
        "Oscillator 2 level into the filter or mix",
    );
    dial(
        &mut ui,
        "noise_gain",
        "Noise",
        [ox + 88.0, 46.0, 40.0, 86.0],
        TextFormat::Decibels,
        0,
        false,
        "White-noise level into the filter or mix",
    );
    oscillator_mix_scope(
        &mut ui,
        "osc_mix_scope",
        "Oscillator mix waveform",
        [ox + 2.0, 136.0, 128.0, 24.0],
        vec![oscillator_source("osc1"), oscillator_source("osc2")],
        Some(NoiseMixSource { gain: "noise_gain".into(), enabled: Some("noise_on".into()) }),
        "Live mix of the active oscillators and noise",
    );

    // Filter.
    let ox = x[3];
    section_title(&mut ui, "FILTER", [ox + 2.0, 4.0, 62.0, 14.0]);
    menu(&mut ui, "filter_type", [ox + 86.0, 3.0, 100.0, 20.0], "Filter mode: low-pass, high-pass, band-pass or notch");
    for (i, (id, caption, format, log, hint)) in [
        ("filter_freq", "Freq", TextFormat::Frequency, true, "Filter cutoff frequency"),
        ("filter_res", "Res", TextFormat::Percent, false, "Filter resonance; high values self-oscillate"),
        ("filter_key", "Key", TextFormat::Percent, false, "Filter keyboard tracking around middle C"),
        ("filter_hp", "HP", TextFormat::Frequency, true, "Series high-pass cutoff frequency"),
    ]
    .iter()
    .enumerate()
    {
        dial(&mut ui, id, caption, [ox + 2.0 + i as f32 * 46.0, 34.0, 44.0, 96.0], *format, 0, *log, hint);
    }
    filter_scope(
        &mut ui,
        "filter_scope",
        "Filter response",
        [ox + 2.0, 132.0, 184.0, 28.0],
        "filter_type",
        "filter_freq",
        Some("filter_res"),
        "Response of the selected filter mode",
    );

    // Env 1: its four knobs stay, with the reusable interactive ADSR graph below them.
    let ox = x[4];
    section_title(&mut ui, "ENV 1", [ox + 2.0, 4.0, 60.0, 14.0]);
    for (i, (id, caption, format, log, hint)) in [
        ("env1_attack", "A", TextFormat::Seconds, true, "Envelope 1 attack time"),
        ("env1_decay", "D", TextFormat::Seconds, true, "Envelope 1 decay time"),
        ("env1_sustain", "S", TextFormat::Percent, false, "Envelope 1 sustain level"),
        ("env1_release", "R", TextFormat::Seconds, true, "Envelope 1 release time"),
    ]
    .iter()
    .enumerate()
    {
        dial(&mut ui, id, caption, [ox + 2.0 + i as f32 * 45.0, 20.0, 44.0, 68.0], *format, 0, *log, hint);
    }
    envelope_widget(
        &mut ui,
        "env1_graph",
        "Envelope 1",
        [ox + 2.0, 92.0, 180.0, 64.0],
        "env1_attack",
        "env1_decay",
        "env1_sustain",
        Some("env1_release"),
        "Envelope 1 amplitude contour",
    );

    // LFO.
    let ox = x[5];
    section_title(&mut ui, "LFO", [ox + 2.0, 4.0, 50.0, 14.0]);
    menu(&mut ui, "lfo_wave", [ox + 2.0, 22.0, 136.0, 20.0], "LFO waveform");
    dial(
        &mut ui,
        "lfo_rate",
        "Rate",
        [ox + 2.0, 46.0, 66.0, 72.0],
        TextFormat::Frequency,
        2,
        true,
        "LFO rate in hertz",
    );
    dial(
        &mut ui,
        "lfo_amount",
        "Amt",
        [ox + 72.0, 46.0, 66.0, 72.0],
        TextFormat::Percent,
        0,
        false,
        "LFO modulation amount",
    );
    modulation_scope(
        &mut ui,
        "lfo_scope",
        "LFO waveform",
        [ox + 2.0, 122.0, 136.0, 34.0],
        "lfo_wave",
        Some("lfo_amount"),
        "LFO wave shape and amount",
    );

    // Voice and global controls.
    let ox = x[6];
    section_title(&mut ui, "VOICE", [ox + 2.0, 4.0, 60.0, 14.0]);
    menu(&mut ui, "voice_mode", [ox + 2.0, 20.0, 72.0, 20.0], "Poly, Mono, Stereo or Unison");
    menu(&mut ui, "voices", [ox + 76.0, 20.0, 46.0, 20.0], "Total voice budget");
    dial(
        &mut ui,
        "variation",
        "Var",
        [ox + 2.0, 46.0, 38.0, 98.0],
        TextFormat::Percent,
        0,
        false,
        "Per-voice pitch and cutoff variation",
    );
    dial(
        &mut ui,
        "glide",
        "Glide",
        [ox + 42.0, 46.0, 38.0, 98.0],
        TextFormat::Seconds,
        0,
        false,
        "Mono legato glide time",
    );
    dial(
        &mut ui,
        "volume",
        "Vol",
        [ox + 82.0, 46.0, 38.0, 98.0],
        TextFormat::Decibels,
        1,
        false,
        "Master output volume",
    );
    graphic(&mut ui, "Output peak", [ox + 2.0, 148.0, 120.0, 12.0], peak_meter(120.0, 12.0));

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
    let cols = [4.0, 320.0, 636.0, 952.0];
    let cw = 308.0;
    let top = 8.0;
    let top_h = 232.0;
    let bottom = 248.0;
    let bottom_h = 304.0;
    let titles = ["OSC 1", "OSC 2 / NOISE", "FILTER", "PITCH / ENV 1", "ENV 2 / CYCLING", "LFO", "MOD MATRIX", "VOICE"];
    section_lines(&mut ui, EXPANDED_WIDTH, EXPANDED_HEIGHT, &[316.0, 632.0, 948.0], &[244.0]);
    for (i, title) in titles.iter().enumerate() {
        let x = if i < 4 { cols[i] } else { cols[i - 4] };
        let y = if i < 4 { top } else { bottom };
        let _ = (top_h, bottom_h, cw);
        section_title(&mut ui, title, [x + 8.0, y + 2.0, cw - 16.0, 16.0]);
    }

    // OSC 1.
    let x = cols[0];
    toggle(&mut ui, "osc1_on", "On", [x + 246.0, 12.0, 58.0, 20.0], "Toggle oscillator 1");
    menu(&mut ui, "osc1_wave", [x + 10.0, 38.0, 180.0, 24.0], "Oscillator 1 waveform");
    toggle(
        &mut ui,
        "osc1_to_filter",
        "To Filter",
        [x + 204.0, 40.0, 100.0, 20.0],
        "Send oscillator 1 through the filter; off bypasses it",
    );
    dial(
        &mut ui,
        "osc1_oct",
        "Oct",
        [x + 8.0, 68.0, 72.0, 92.0],
        TextFormat::Number,
        0,
        false,
        "Octave transpose of oscillator 1",
    );
    dial(
        &mut ui,
        "osc1_shape",
        "Shape",
        [x + 83.0, 68.0, 72.0, 92.0],
        TextFormat::Percent,
        0,
        false,
        "Waveform-specific Shape of oscillator 1",
    );
    dial(
        &mut ui,
        "osc1_gain",
        "Gain",
        [x + 158.0, 68.0, 72.0, 92.0],
        TextFormat::Decibels,
        1,
        false,
        "Oscillator 1 level",
    );
    dial(
        &mut ui,
        "osc1_shape_mod_amount",
        "Shape Mod",
        [x + 233.0, 68.0, 72.0, 92.0],
        TextFormat::Percent,
        0,
        false,
        "How far the Shape Mod source moves oscillator 1 Shape",
    );
    label(&mut ui, "Shape Mod Source", [x + 10.0, 172.0, 180.0, 14.0]);
    menu(&mut ui, "osc1_shape_mod_src", [x + 10.0, 190.0, 180.0, 24.0], "Modulation source for oscillator 1 Shape");
    oscillator_scope(
        &mut ui,
        "osc1_scope",
        "Oscillator 1 waveform",
        [x + 200.0, 170.0, 106.0, 50.0],
        "osc1_wave",
        Some("osc1_shape"),
        "Oscillator 1 live waveform",
    );

    // OSC 2 and Noise.
    let x = cols[1];
    toggle(&mut ui, "osc2_on", "On", [x + 246.0, 12.0, 58.0, 20.0], "Toggle oscillator 2");
    menu(&mut ui, "osc2_wave", [x + 10.0, 38.0, 180.0, 24.0], "Oscillator 2 waveform");
    toggle(
        &mut ui,
        "osc2_to_filter",
        "To Filter",
        [x + 204.0, 40.0, 100.0, 20.0],
        "Send oscillator 2 through the filter; off bypasses it",
    );
    dial(
        &mut ui,
        "osc2_oct",
        "Oct",
        [x + 16.0, 68.0, 84.0, 80.0],
        TextFormat::Number,
        0,
        false,
        "Octave transpose of oscillator 2",
    );
    dial(
        &mut ui,
        "osc2_detune",
        "Detune",
        [x + 108.0, 68.0, 84.0, 80.0],
        TextFormat::Number,
        2,
        false,
        "Fine detune of oscillator 2 in semitones",
    );
    dial(
        &mut ui,
        "osc2_gain",
        "Gain",
        [x + 200.0, 68.0, 84.0, 80.0],
        TextFormat::Decibels,
        1,
        false,
        "Oscillator 2 level",
    );
    section_title(&mut ui, "NOISE", [x + 14.0, 152.0, 90.0, 14.0]);
    dial(
        &mut ui,
        "noise_gain",
        "Gain",
        [x + 14.0, 158.0, 70.0, 60.0],
        TextFormat::Decibels,
        1,
        false,
        "White-noise level",
    );
    toggle(&mut ui, "noise_on", "On", [x + 92.0, 168.0, 68.0, 22.0], "Toggle the white-noise generator");
    toggle(
        &mut ui,
        "noise_to_filter",
        "To Filter",
        [x + 168.0, 168.0, 112.0, 22.0],
        "Send noise through the filter; off bypasses it",
    );
    oscillator_scope(
        &mut ui,
        "osc2_scope",
        "Oscillator 2 waveform",
        [x + 92.0, 194.0, 206.0, 42.0],
        "osc2_wave",
        None,
        "Oscillator 2 live waveform",
    );

    // Filter.
    let x = cols[2];
    menu(&mut ui, "filter_type", [x + 10.0, 38.0, 140.0, 24.0], "Filter mode: low-pass, high-pass, band-pass or notch");
    filter_scope(
        &mut ui,
        "filter_scope",
        "Filter response",
        [x + 156.0, 32.0, 142.0, 34.0],
        "filter_type",
        "filter_freq",
        Some("filter_res"),
        "Response of the selected filter mode: cutoff and resonance",
    );
    dial(
        &mut ui,
        "filter_freq",
        "Freq",
        [x + 6.0, 68.0, 72.0, 84.0],
        TextFormat::Frequency,
        0,
        true,
        "Filter cutoff frequency",
    );
    dial(&mut ui, "filter_res", "Res", [x + 82.0, 68.0, 72.0, 84.0], TextFormat::Percent, 0, false, "Filter resonance");
    dial(
        &mut ui,
        "filter_key",
        "Key",
        [x + 158.0, 68.0, 72.0, 84.0],
        TextFormat::Percent,
        0,
        false,
        "Filter keyboard tracking around middle C",
    );
    dial(
        &mut ui,
        "filter_hp",
        "HP",
        [x + 234.0, 68.0, 72.0, 84.0],
        TextFormat::Frequency,
        0,
        true,
        "Series high-pass cutoff frequency",
    );
    label(&mut ui, "Filter Freq Mod 1", [x + 10.0, 156.0, 140.0, 14.0]);
    label(&mut ui, "Amount", [x + 166.0, 156.0, 100.0, 14.0]);
    menu(&mut ui, "filter_mod1_src", [x + 10.0, 172.0, 150.0, 22.0], "Source for filter cutoff modulation 1");
    number(
        &mut ui,
        "filter_mod1_amount",
        "Filter Freq Mod 1 Amount",
        [x + 166.0, 172.0, 100.0, 22.0],
        0,
        TextFormat::Percent,
        true,
        false,
        "Filter cutoff modulation 1 amount",
    );
    label(&mut ui, "Filter Freq Mod 2", [x + 10.0, 196.0, 140.0, 14.0]);
    label(&mut ui, "Amount", [x + 166.0, 196.0, 100.0, 14.0]);
    menu(&mut ui, "filter_mod2_src", [x + 10.0, 212.0, 150.0, 22.0], "Source for filter cutoff modulation 2");
    number(
        &mut ui,
        "filter_mod2_amount",
        "Filter Freq Mod 2 Amount",
        [x + 166.0, 212.0, 100.0, 22.0],
        0,
        TextFormat::Percent,
        true,
        false,
        "Filter cutoff modulation 2 amount",
    );

    // Pitch and Env 1.
    let x = cols[3];
    toggle(
        &mut ui,
        "retrigger",
        "Retrigger",
        [x + 204.0, 12.0, 102.0, 20.0],
        "Reset both oscillator phases together at note-on",
    );
    label(&mut ui, "Pitch Mod 1", [x + 10.0, 36.0, 140.0, 14.0]);
    label(&mut ui, "Amount", [x + 166.0, 36.0, 100.0, 14.0]);
    menu(&mut ui, "pitch_mod1_src", [x + 10.0, 52.0, 150.0, 22.0], "Source for pitch modulation 1");
    number(
        &mut ui,
        "pitch_mod1_amount",
        "Pitch Mod 1 Amount",
        [x + 166.0, 52.0, 100.0, 22.0],
        0,
        TextFormat::Percent,
        true,
        false,
        "Pitch modulation 1 amount",
    );
    label(&mut ui, "Pitch Mod 2", [x + 10.0, 78.0, 140.0, 14.0]);
    label(&mut ui, "Amount", [x + 166.0, 78.0, 100.0, 14.0]);
    menu(&mut ui, "pitch_mod2_src", [x + 10.0, 94.0, 150.0, 22.0], "Source for pitch modulation 2");
    number(
        &mut ui,
        "pitch_mod2_amount",
        "Pitch Mod 2 Amount",
        [x + 166.0, 94.0, 100.0, 22.0],
        0,
        TextFormat::Percent,
        true,
        false,
        "Pitch modulation 2 amount",
    );
    dial(
        &mut ui,
        "env1_attack",
        "Attack",
        [x + 6.0, 124.0, 72.0, 72.0],
        TextFormat::Seconds,
        2,
        true,
        "Envelope 1 attack time",
    );
    dial(
        &mut ui,
        "env1_decay",
        "Decay",
        [x + 82.0, 124.0, 72.0, 72.0],
        TextFormat::Seconds,
        2,
        true,
        "Envelope 1 decay time",
    );
    dial(
        &mut ui,
        "env1_sustain",
        "Sustain",
        [x + 158.0, 124.0, 72.0, 72.0],
        TextFormat::Percent,
        0,
        false,
        "Envelope 1 sustain level",
    );
    dial(
        &mut ui,
        "env1_release",
        "Release",
        [x + 234.0, 124.0, 72.0, 72.0],
        TextFormat::Seconds,
        2,
        true,
        "Envelope 1 release time",
    );
    envelope_widget(
        &mut ui,
        "env1_graph",
        "Envelope 1",
        [x + 10.0, 198.0, 288.0, 36.0],
        "env1_attack",
        "env1_decay",
        "env1_sustain",
        Some("env1_release"),
        "Envelope 1 amplitude contour",
    );

    // Env 2 and cycling.
    let x = cols[0];
    let y = bottom;
    toggle(
        &mut ui,
        "env2_cycling",
        "Cycling",
        [x + 226.0, y + 8.0, 80.0, 20.0],
        "Switch Envelope 2 between ADSR and the looping Cycling Envelope",
    );
    dial(
        &mut ui,
        "env2_attack",
        "Attack",
        [x + 6.0, y + 34.0, 72.0, 80.0],
        TextFormat::Seconds,
        2,
        true,
        "Envelope 2 attack time",
    );
    dial(
        &mut ui,
        "env2_decay",
        "Decay",
        [x + 82.0, y + 34.0, 72.0, 80.0],
        TextFormat::Seconds,
        2,
        true,
        "Envelope 2 decay time",
    );
    dial(
        &mut ui,
        "env2_sustain",
        "Sustain",
        [x + 158.0, y + 34.0, 72.0, 80.0],
        TextFormat::Percent,
        0,
        false,
        "Envelope 2 sustain level",
    );
    dial(
        &mut ui,
        "env2_release",
        "Release",
        [x + 234.0, y + 34.0, 72.0, 80.0],
        TextFormat::Seconds,
        2,
        true,
        "Envelope 2 release time",
    );
    label(&mut ui, "CYCLING SHAPE", [x + 14.0, y + 120.0, 140.0, 14.0]);
    dial(
        &mut ui,
        "env2_tilt",
        "Tilt",
        [x + 14.0, y + 136.0, 70.0, 72.0],
        TextFormat::Percent,
        0,
        false,
        "Cycling Envelope midpoint: right for a long rise, left for a long fall",
    );
    dial(
        &mut ui,
        "env2_hold",
        "Hold",
        [x + 88.0, y + 136.0, 70.0, 72.0],
        TextFormat::Percent,
        0,
        false,
        "Cycling Envelope time held at the top",
    );
    label(&mut ui, "Rate Mode", [x + 166.0, y + 122.0, 140.0, 14.0]);
    menu(
        &mut ui,
        "env2_rate_mode",
        [x + 166.0, y + 140.0, 140.0, 24.0],
        "Cycling Envelope rate, ratio, time or tempo sync",
    );
    for (index, caption, id, format, is_menu) in [
        (0usize, "Rate (Hz)", "env2_rate", TextFormat::Frequency, false),
        (1, "Ratio", "env2_ratio", TextFormat::Number, false),
        (2, "Time (s)", "env2_time", TextFormat::Seconds, true),
        (3, "Sync", "env2_sync", TextFormat::Number, true),
    ] {
        let _ = is_menu;
        label(&mut ui, caption, [x + 14.0, y + 212.0, 140.0, 14.0]);
        show_last(&mut ui, equals("env2_rate_mode", index as f32));
        if index == 3 {
            menu(&mut ui, "env2_sync", [x + 14.0, y + 228.0, 140.0, 24.0], "Tempo-synced Cycling Envelope division");
            show_last(&mut ui, equals("env2_rate_mode", 3.0));
        } else {
            number(
                &mut ui,
                id,
                caption,
                [x + 14.0, y + 228.0, 140.0, 24.0],
                2,
                format,
                false,
                true,
                "Cycling Envelope rate",
            );
            show_last(&mut ui, equals("env2_rate_mode", index as f32));
        }
    }
    envelope_widget(
        &mut ui,
        "env2_graph",
        "Envelope 2",
        [x + 166.0, y + 176.0, 140.0, 58.0],
        "env2_attack",
        "env2_decay",
        "env2_sustain",
        Some("env2_release"),
        "Envelope 2 modulation contour",
    );
    show_last(&mut ui, equals("env2_cycling", 0.0));
    cycling_scope(
        &mut ui,
        "cycling_scope",
        "Cycling Envelope shape",
        [x + 166.0, y + 176.0, 140.0, 58.0],
        "env2_tilt",
        "env2_hold",
        "Cycling Envelope shape: horizontal Tilt, vertical Hold",
    );
    show_last(&mut ui, equals("env2_cycling", 1.0));
    label(&mut ui, "Tilt shapes the loop; Hold adds a plateau.", [x + 14.0, y + 268.0, 280.0, 14.0]);

    // LFO.
    let x = cols[1];
    toggle(
        &mut ui,
        "lfo_retrigger",
        "Retrigger",
        [x + 214.0, y + 8.0, 92.0, 20.0],
        "Restart the LFO on each note; off uses the free-running phase",
    );
    label(&mut ui, "Wave", [x + 10.0, y + 26.0, 140.0, 14.0]);
    menu(&mut ui, "lfo_wave", [x + 10.0, y + 42.0, 150.0, 24.0], "LFO waveform");
    label(&mut ui, "Rate Mode", [x + 166.0, y + 26.0, 140.0, 14.0]);
    menu(&mut ui, "lfo_rate_mode", [x + 166.0, y + 42.0, 140.0, 24.0], "LFO rate, ratio, time or tempo sync");
    dial(
        &mut ui,
        "lfo_amount",
        "Amount",
        [x + 12.0, y + 82.0, 72.0, 76.0],
        TextFormat::Percent,
        0,
        false,
        "LFO modulation amount",
    );
    for (index, caption, id, format) in [
        (0usize, "Rate (Hz)", "lfo_rate", TextFormat::Frequency),
        (1, "Ratio", "lfo_ratio", TextFormat::Number),
        (2, "Time (s)", "lfo_time", TextFormat::Seconds),
        (3, "Sync", "lfo_sync", TextFormat::Number),
    ] {
        label(&mut ui, caption, [x + 98.0, y + 74.0, 150.0, 14.0]);
        show_last(&mut ui, equals("lfo_rate_mode", index as f32));
        if index == 3 {
            menu(&mut ui, "lfo_sync", [x + 98.0, y + 90.0, 150.0, 24.0], "Tempo-synced LFO division");
            show_last(&mut ui, equals("lfo_rate_mode", 3.0));
        } else {
            number(&mut ui, id, caption, [x + 98.0, y + 90.0, 150.0, 24.0], 2, format, false, true, "LFO rate");
            show_last(&mut ui, equals("lfo_rate_mode", index as f32));
        }
    }
    label(&mut ui, "Amount Mod Source", [x + 10.0, y + 152.0, 150.0, 14.0]);
    menu(&mut ui, "lfo_amount_mod_src", [x + 10.0, y + 168.0, 150.0, 24.0], "Source that modulates the LFO amount");
    dial(
        &mut ui,
        "lfo_amount_mod_amount",
        "Amt Mod",
        [x + 170.0, y + 148.0, 72.0, 76.0],
        TextFormat::Percent,
        0,
        false,
        "How far the source moves LFO amount",
    );
    modulation_scope(
        &mut ui,
        "lfo_scope",
        "LFO waveform",
        [x + 10.0, y + 228.0, 296.0, 54.0],
        "lfo_wave",
        Some("lfo_amount"),
        "LFO wave shape and amount",
    );

    // Modulation matrix.
    let x = cols[2];
    let y = bottom;
    label(&mut ui, "Source", [x + 24.0, y + 28.0, 112.0, 14.0]);
    label(&mut ui, "Destination", [x + 140.0, y + 28.0, 116.0, 14.0]);
    label(&mut ui, "Amount", [x + 260.0, y + 28.0, 46.0, 14.0]);
    for (i, (src, dst, amt, row)) in [
        ("mod1_src", "mod1_dst", "mod1_amount", 1),
        ("mod2_src", "mod2_dst", "mod2_amount", 2),
        ("mod3_src", "mod3_dst", "mod3_amount", 3),
    ]
    .iter()
    .enumerate()
    {
        let row_y = y + 46.0 + i as f32 * 44.0;
        label(&mut ui, &format!("{row}"), [x + 10.0, row_y + 5.0, 14.0, 14.0]);
        menu(&mut ui, src, [x + 24.0, row_y, 112.0, 24.0], "Modulation matrix source");
        menu(&mut ui, dst, [x + 140.0, row_y, 116.0, 24.0], "Modulation matrix destination");
        number(
            &mut ui,
            amt,
            "Matrix Amount",
            [x + 260.0, row_y, 46.0, 24.0],
            0,
            TextFormat::Percent,
            true,
            false,
            "Modulation matrix amount",
        );
    }
    graphic(&mut ui, "Signal flow", [x + 10.0, y + 190.0, 296.0, 96.0], flow_graphic(296.0, 96.0));

    // Voice and global controls.
    let x = cols[3];
    let y = bottom;
    label(&mut ui, "Mode", [x + 10.0, y + 26.0, 140.0, 14.0]);
    menu(&mut ui, "voice_mode", [x + 10.0, y + 42.0, 140.0, 24.0], "Poly, Mono, Stereo or Unison voice mode");
    label(&mut ui, "Voices", [x + 166.0, y + 26.0, 140.0, 14.0]);
    menu(&mut ui, "voices", [x + 166.0, y + 42.0, 140.0, 24.0], "Total voice budget");
    dial(
        &mut ui,
        "mono_thickness",
        "Thickness",
        [x + 6.0, y + 78.0, 72.0, 76.0],
        TextFormat::Percent,
        0,
        false,
        "Mono mode: relative level of the three extra voices",
    );
    dial(
        &mut ui,
        "stereo_spread",
        "Spread",
        [x + 82.0, y + 78.0, 72.0, 76.0],
        TextFormat::Percent,
        0,
        false,
        "Stereo mode: separation of the left and right pair",
    );
    dial(
        &mut ui,
        "unison_strength",
        "Strength",
        [x + 158.0, y + 78.0, 72.0, 76.0],
        TextFormat::Percent,
        0,
        false,
        "Unison mode: detune spread of the four voices",
    );
    dial(
        &mut ui,
        "variation",
        "Variation",
        [x + 234.0, y + 78.0, 72.0, 76.0],
        TextFormat::Percent,
        0,
        false,
        "Per-voice pitch and cutoff variation",
    );
    dial(
        &mut ui,
        "glide",
        "Glide",
        [x + 10.0, y + 158.0, 86.0, 72.0],
        TextFormat::Seconds,
        2,
        false,
        "Mono legato glide time",
    );
    dial(
        &mut ui,
        "volume",
        "Volume",
        [x + 110.0, y + 158.0, 86.0, 72.0],
        TextFormat::Decibels,
        1,
        false,
        "Master output volume",
    );
    dial(
        &mut ui,
        "vel_to_vol",
        "Vel > Vol",
        [x + 210.0, y + 158.0, 86.0, 72.0],
        TextFormat::Percent,
        0,
        false,
        "How much MIDI velocity controls volume",
    );
    label(&mut ui, "Transpose", [x + 10.0, y + 232.0, 68.0, 14.0]);
    label(&mut ui, "PB Range", [x + 84.0, y + 232.0, 68.0, 14.0]);
    label(&mut ui, "Serial", [x + 158.0, y + 232.0, 68.0, 14.0]);
    number(
        &mut ui,
        "transpose",
        "Transpose",
        [x + 10.0, y + 248.0, 68.0, 22.0],
        0,
        TextFormat::Number,
        true,
        false,
        "Global transpose in semitones",
    );
    number(
        &mut ui,
        "pitch_bend_range",
        "PB Range",
        [x + 84.0, y + 248.0, 68.0, 22.0],
        1,
        TextFormat::Number,
        true,
        false,
        "Pitch bend range in semitones",
    );
    number(
        &mut ui,
        "variation_seed",
        "Serial",
        [x + 158.0, y + 248.0, 68.0, 22.0],
        0,
        TextFormat::Number,
        true,
        false,
        "Seed of the per-voice Variation offsets",
    );
    toggle(
        &mut ui,
        "legato",
        "Legato",
        [x + 234.0, y + 278.0, 72.0, 22.0],
        "Mono legato: overlapping notes retune without retriggering",
    );
    toggle(
        &mut ui,
        "note_pb",
        "Note PB",
        [x + 234.0, y + 250.0, 72.0, 22.0],
        "Apply identified per-note pitch bend from MPE",
    );
    ui
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::INFO;
    use suhina_device_sdk::ui::Widget;

    #[test]
    fn both_canvases_load_and_the_editor_binds_every_parameter() {
        let loaded = layout().panel(&INFO).expect("layout loads");
        let compact = loaded.ui.as_ref().expect("compact canvas");
        let expanded = loaded.expanded.as_ref().expect("expanded canvas");
        assert_eq!(compact.size, [COMPACT_WIDTH, COMPACT_HEIGHT]);
        assert_eq!(expanded.size, [EXPANDED_WIDTH, EXPANDED_HEIGHT]);
        assert_eq!(compact.hidden_parameters.len(), INFO.params.len());
        assert_eq!(expanded.hidden_parameters.len(), INFO.params.len());
        for canvas in [compact, expanded] {
            for control in &canvas.controls {
                let [x, y, w, h] = control.bounds;
                assert!(w >= 8.0 && h >= 8.0, "{}", control.id);
                assert!(x >= 0.0 && y >= 0.0 && x + w <= canvas.size[0] && y + h <= canvas.size[1], "{}", control.id);
            }
        }
        let bound: std::collections::HashSet<&str> = expanded
            .controls
            .iter()
            .flat_map(|c| [c.x.as_ref(), c.y.as_ref()].into_iter().flatten())
            .map(|b| b.parameter.as_str())
            .collect();
        for parameter in INFO.params.iter() {
            assert!(bound.contains(&*parameter.id), "{} is not bound in the editor", parameter.id);
        }
        // The compact row draws only a subset; every parameter is still listed as drawn by the layout.
        let compact_bound: Vec<&str> = compact
            .controls
            .iter()
            .flat_map(|c| [c.x.as_ref(), c.y.as_ref()].into_iter().flatten())
            .map(|b| b.parameter.as_str())
            .collect();
        assert!(compact_bound.contains(&"filter_freq"));
        assert!(compact_bound.contains(&"volume"));
        assert!(!compact_bound.contains(&"variation_seed"));
        assert!(expanded.controls.iter().any(|c| matches!(c.widget, Some(Widget::Dial { .. }))));
        assert!(compact.controls.iter().any(|c| c.id == "env1_graph"));
        for canvas in [compact, expanded] {
            for (prefix, id) in [("osc1", "osc1_scope"), ("osc2", "osc2_scope")] {
                let scope = canvas.controls.iter().find(|c| c.id == id).unwrap_or_else(|| panic!("missing {id}"));
                let expected_shape = (prefix == "osc1").then(|| format!("{prefix}_shape"));
                assert!(
                    matches!(
                        &scope.widget,
                        Some(Widget::OscillatorScope { wave, shape })
                            if *wave == format!("{prefix}_wave") && *shape == expected_shape
                    ),
                    "scope for {prefix}"
                );
            }
            assert!(
                canvas.controls.iter().any(|c| matches!(
                    &c.widget,
                    Some(Widget::ModulationScope { shape, amount: Some(amount) })
                        if shape == "lfo_wave" && amount == "lfo_amount"
                )),
                "modulation scope"
            );
        }
        let mix = compact.controls.iter().find(|c| c.id == "osc_mix_scope").unwrap();
        assert!(matches!(
            &mix.widget,
            Some(Widget::OscillatorMixScope { sources, noise: Some(noise) })
                if sources.len() == 2
                    && sources[0].wave == "osc1_wave"
                    && sources[1].wave == "osc2_wave"
                    && sources[1].detune.as_deref() == Some("osc2_detune")
                    && noise.gain == "noise_gain"
                    && noise.enabled.as_deref() == Some("noise_on")
        ));
        // Lit toggles fill with the theme accent and swap their label to Off when silent.
        for canvas in [compact, expanded] {
            assert!(canvas.accent_on);
            for toggle in canvas.controls.iter().filter(|c| c.gesture == UiGesture::Toggle) {
                assert!(matches!(&toggle.widget, Some(Widget::Button { off_label: Some(off), .. }) if off == "Off"));
            }
        }
        assert!(expanded.controls.iter().any(|c| matches!(
            &c.widget,
            Some(Widget::CyclingScope { tilt, hold }) if tilt == "env2_tilt" && hold == "env2_hold"
        )));
        for parameter in ["env1_attack", "env1_decay", "env1_sustain", "env1_release"] {
            assert!(
                compact.controls.iter().any(|c| c.y.as_ref().is_some_and(|b| b.parameter == parameter)),
                "compact keeps the {parameter} knob"
            );
        }
        // Both envelopes use the host-drawn ADSR widget while their A/S/D/R knobs remain.
        for (id, attack, decay, level, release) in [
            ("env1_graph", "env1_attack", "env1_decay", "env1_sustain", "env1_release"),
            ("env2_graph", "env2_attack", "env2_decay", "env2_sustain", "env2_release"),
        ] {
            let graph = expanded.controls.iter().find(|c| c.id == id).expect("envelope graph");
            assert!(matches!(
                &graph.widget,
                Some(Widget::Envelope { attack: a, decay: d, level: l, release: Some(r) })
                    if a == attack && d == decay && l == level && r == release
            ));
            let knobs: Vec<&str> = expanded
                .controls
                .iter()
                .filter(|c| c.id.contains("_dial"))
                .flat_map(|c| c.y.as_ref().map(|b| b.parameter.as_str()))
                .collect();
            for param in [attack, decay, level, release] {
                assert!(knobs.contains(&param), "missing knob for {param}");
            }
        }
        let env2_graph = expanded.controls.iter().find(|c| c.id == "env2_graph").unwrap();
        assert!(env2_graph.visible_when.as_ref().is_some_and(|v| (v.evaluate(&|_, _, _| 0.) - 1.).abs() < 1e-6));
        let cycling = expanded.controls.iter().find(|c| c.name == "Cycling Envelope shape").unwrap();
        assert!(
            cycling.visible_when.as_ref().is_some_and(|v| (v.evaluate(&|id, _, _| if id == "env2_cycling" {
                1.
            } else {
                0.
            }) - 1.)
                .abs()
                < 1e-6)
        );
        for id in ["env2_ratio_number", "lfo_ratio_number"] {
            let field = expanded.controls.iter().find(|c| c.id == id).unwrap_or_else(|| panic!("missing {id}"));
            assert!(field.y.as_ref().is_some_and(|b| b.logarithmic), "{id} is not logarithmic");
        }
        // Regression guard for the expanded layout: these controls used to overlap.
        for (a, b) in [
            ("env2_tilt_dial", "env2_rate_number"),
            ("env2_hold_dial", "env2_rate_number"),
            ("lfo_amount_mod_amount_dial", "lfo_scope"),
            ("vel_to_vol_dial", "legato_toggle"),
        ] {
            let find = |id: &str| {
                let c = expanded.controls.iter().find(|c| c.id == id).unwrap_or_else(|| panic!("missing {id}"));
                let [x, y, w, h] = c.bounds;
                (x, y, x + w, y + h)
            };
            let (ax, ay, ar, ab) = find(a);
            let (bx, by, br, bb) = find(b);
            assert!(
                ar <= bx || br <= ax || ab <= by || bb <= ay,
                "{a} {ax},{ay}..{ar},{ab} overlaps {b} {bx},{by}..{br},{bb}"
            );
        }
    }

    #[test]
    fn tooltips_explain_controls_without_mouse_instructions() {
        let loaded = layout().panel(&INFO).expect("layout loads");
        for canvas in [loaded.ui.as_ref().unwrap(), loaded.expanded.as_ref().unwrap()] {
            for control in &canvas.controls {
                assert!(!control.tooltip.to_lowercase().contains("drag"), "{}: {}", control.id, control.tooltip);
                let bound = control.x.is_some() || control.y.is_some();
                if bound && !control.tooltip.is_empty() {
                    assert!(control.tooltip.len() > 6, "{} says too little", control.id);
                }
            }
        }
    }
}
