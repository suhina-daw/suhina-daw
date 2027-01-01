// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Uni8's compact panel (docs/spec/uni8.md): a single 1080 by 168 px studio row with a live
//! oscillator-mix display at the left, oscillator, filter, LFO and amplitude-envelope sections, a
//! Modulators / MIDI routing table with editable cells, and the voice controls at the right.
//! Section separators, headings and accent states use Suhina's theme tokens. The Unison Spread dial is dimmed
//! whenever Voice Mode is Poly or Mono, and the Legato switch whenever it is not Mono.

use suhina_device_sdk::builtin::{COMPACT_HEIGHT, Layout};
use suhina_device_sdk::ui::{
    ActiveWhen, CustomControl, DeviceUi, DialReadout, Draw, NoiseMixSource, OscillatorMixSource, PAGE_ID, TextAlign,
    TextFormat, UiBinding, UiExpression, UiGesture, UiValue, Widget,
};

use crate::PARAMS;
use crate::params::OSC_WAVES;

/// The compact panel's width.
pub const COMPACT_WIDTH: f32 = 1080.0;

const BORDER: [u8; 4] = [3, 1, 4, 140];
const ACCENT: [u8; 4] = [3, 1, 5, 255];
const TEXT: [u8; 4] = [3, 1, 1, 230];
const MUTED: [u8; 4] = [3, 1, 1, 160];
const FAINT: [u8; 4] = [3, 1, 1, 100];

/// Page selection values of the Modulators / MIDI tabs (host-owned `#page`).
const PAGE_MODULATORS: u16 = 0;
const PAGE_MIDI: u16 = 1;
const MOD_ROW_Y: [f32; 3] = [44.0, 66.0, 88.0];
/// One routing cell: its parameter id and tooltip, or none when the target has no routing there.
type ModCell = Option<(&'static str, &'static str)>;
/// A row of the table: its target name and source cells.
type ModRow<const N: usize> = (&'static str, [ModCell; N]);

const MOD_COL_X: [f32; 2] = [682.0, 750.0];
const MOD_COL_W: [f32; 2] = [60.0, 58.0];
const MOD_HEADERS: [&str; 2] = ["LFO", "Filter env"];
/// Modulators page: the three targets the LFO and filter envelope can modulate.
const MOD_PAGE_ROWS: [ModRow<2>; 3] = [
    (
        "Cutoff",
        [
            Some(("lfo_filter_amount", "LFO depth to filter cutoff")),
            Some(("filter_env_amount", "Filter envelope depth to cutoff")),
        ],
    ),
    ("Pitch", [Some(("lfo_pitch_amount", "LFO depth to pitch")), None]),
    ("Pulse width", [Some(("lfo_pwm_amount", "LFO depth to pulse width")), None]),
];

const MIDI_COL_X: [f32; 3] = [680.0, 718.0, 760.0];
const MIDI_COL_W: [f32; 3] = [38.0, 42.0, 48.0];
const MIDI_HEADERS: [&str; 3] = ["Key", "Velocity", "Aftertouch"];
/// MIDI page: key tracking, velocity and aftertouch sensitivity for cutoff and volume.
const MIDI_PAGE_ROWS: [ModRow<3>; 2] = [
    (
        "Cutoff",
        [
            Some(("filter_key_track", "Key tracking to filter cutoff")),
            Some(("vel_to_filter", "Velocity sensitivity to filter cutoff")),
            Some(("at_to_filter", "Aftertouch sensitivity to filter cutoff")),
        ],
    ),
    (
        "Volume",
        [
            None,
            Some(("vel_to_amp", "Velocity sensitivity to amplitude")),
            Some(("at_to_amp", "Aftertouch sensitivity to amplitude")),
        ],
    ),
];

/// X positions of the 1 px vertical separators between the panel's six flat sections.
const SECTION_BREAKS: [f32; 5] = [344.0, 500.0, 616.0, 816.0, 936.0];
/// The instrument's layout: the compact panel.
pub fn layout() -> Layout {
    Layout { ui: Some(compact()), ..Layout::default() }
}

fn hidden_parameters() -> Vec<String> {
    PARAMS.iter().map(|parameter| parameter.id.to_string()).collect()
}

fn equals(parameter: &str, value: f32) -> UiValue {
    UiValue::parameter(parameter, false).equals(value)
}

fn bind(parameter: &str, logarithmic: bool) -> UiBinding {
    UiBinding { parameter: parameter.into(), logarithmic, drag_scale: 1.0 }
}

#[allow(clippy::too_many_arguments)]
fn push<'a>(
    ui: &'a mut DeviceUi,
    id: String,
    name: &str,
    bounds: [f32; 4],
    widget: Option<Widget>,
    gesture: UiGesture,
    x: Option<UiBinding>,
    y: Option<UiBinding>,
    tooltip: &str,
) -> &'a mut CustomControl {
    let index = ui.controls.len();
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
        active_when: None,
    });
    &mut ui.controls[index]
}

#[allow(clippy::too_many_arguments)]
fn dial<'a>(
    ui: &'a mut DeviceUi,
    id: &str,
    caption: &str,
    bounds: [f32; 4],
    format: TextFormat,
    decimals: usize,
    logarithmic: bool,
    tooltip: &str,
) -> &'a mut CustomControl {
    push(
        ui,
        format!("{id}_dial"),
        caption,
        bounds,
        Some(Widget::Dial { label: caption.into(), decimals, format, image: None, readout: None }),
        UiGesture::Drag,
        None,
        Some(bind(id, logarithmic)),
        tooltip,
    )
}

#[allow(clippy::too_many_arguments)]
fn level_dial<'a>(
    ui: &'a mut DeviceUi,
    id: &str,
    caption: &str,
    bounds: [f32; 4],
    tooltip: &str,
) -> &'a mut CustomControl {
    push(
        ui,
        format!("{id}_dial"),
        caption,
        bounds,
        Some(Widget::Dial {
            label: caption.into(),
            decimals: 0,
            format: TextFormat::Number,
            image: None,
            readout: Some(DialReadout {
                value: UiValue::parameter(id, false),
                prefix: String::new(),
                suffix: " dB".into(),
            }),
        }),
        UiGesture::Drag,
        None,
        Some(bind(id, false)),
        tooltip,
    )
}

fn menu<'a>(ui: &'a mut DeviceUi, id: &str, name: &str, bounds: [f32; 4], tooltip: &str) -> &'a mut CustomControl {
    push(
        ui,
        format!("{id}_menu"),
        name,
        bounds,
        Some(Widget::Menu),
        UiGesture::Menu,
        Some(bind(id, false)),
        None,
        tooltip,
    )
}

fn toggle<'a>(ui: &'a mut DeviceUi, id: &str, caption: &str, bounds: [f32; 4], tooltip: &str) -> &'a mut CustomControl {
    push(
        ui,
        format!("{id}_toggle"),
        caption,
        bounds,
        Some(Widget::Button { label: caption.into(), off_label: None, indicator: false }),
        UiGesture::Toggle,
        Some(bind(id, false)),
        None,
        tooltip,
    )
}

#[allow(clippy::too_many_arguments)]
fn set_button<'a>(
    ui: &'a mut DeviceUi,
    parameter: &str,
    value: u16,
    label: &str,
    bounds: [f32; 4],
    name: &str,
    tooltip: &str,
) -> &'a mut CustomControl {
    push(
        ui,
        format!("{parameter}_{value}"),
        &format!("{name} {label}"),
        bounds,
        Some(Widget::Button { label: label.into(), off_label: None, indicator: false }),
        UiGesture::Set(value),
        Some(bind(parameter, false)),
        None,
        tooltip,
    )
}

fn text_at(x: f32, y: f32, text: &str, size: f32, color: [u8; 4], align: TextAlign) -> Draw {
    Draw::Text {
        position: [x.into(), y.into()],
        text: text.into(),
        size,
        color,
        parameter: None,
        decimals: 0,
        align,
        format: TextFormat::Number,
    }
}

fn dash(column_x: f32, column_w: f32, row_y: f32) -> Draw {
    text_at(column_x + column_w / 2.0, row_y + 3.5, "-", 10.0, FAINT, TextAlign::Center)
}

/// The chrome of one Modulators / MIDI page: column headers with accent underlines, target
/// labels and dashes where a routing cell has no parameter.
fn page_chrome<const N: usize>(headers: &[&str; N], col_x: [f32; N], col_w: [f32; N], rows: &[ModRow<N>]) -> Vec<Draw> {
    let mut out = Vec::new();
    out.push(Draw::Line {
        from: [621.0.into(), 22.0.into()],
        to: [813.0.into(), 22.0.into()],
        color: BORDER,
        width: 1.0,
    });
    out.push(text_at(622.0, 25.0, "Target", 8.5, MUTED, TextAlign::Left));
    for (column, header) in headers.iter().enumerate() {
        let x = col_x[column];
        let w = col_w[column];
        out.push(text_at(x + w / 2.0, 25.0, header, 8.5, ACCENT, TextAlign::Center));
        out.push(Draw::Line {
            from: [(x + 3.0).into(), 37.0.into()],
            to: [(x + w - 3.0).into(), 37.0.into()],
            color: ACCENT,
            width: 1.0,
        });
    }
    for (row, (target, cells)) in rows.iter().enumerate() {
        let y = MOD_ROW_Y[row];
        out.push(text_at(622.0, y + 3.5, target, 9.5, TEXT, TextAlign::Left));
        for (column, cell) in cells.iter().enumerate() {
            if cell.is_none() {
                out.push(dash(col_x[column], col_w[column], y));
            }
        }
    }
    out
}

fn table_page<const N: usize>(
    ui: &mut DeviceUi,
    page: u16,
    name: &str,
    headers: &[&str; N],
    col_x: [f32; N],
    col_w: [f32; N],
    rows: &[ModRow<N>],
) {
    let when = equals(PAGE_ID, f32::from(page));
    let drawing = page_chrome(headers, col_x, col_w, rows);
    let chrome = push(
        ui,
        format!("page_{page}_chrome"),
        name,
        [0.0, 0.0, COMPACT_WIDTH, COMPACT_HEIGHT],
        Some(Widget::Graphic { drawing }),
        UiGesture::Drag,
        None,
        None,
        "",
    );
    chrome.visible_when = Some(when.clone());
    for (row, (_, cells)) in rows.iter().enumerate() {
        for (column, cell) in cells.iter().enumerate() {
            let Some((parameter, tooltip)) = cell else { continue };
            let bounds = [col_x[column], MOD_ROW_Y[row], col_w[column], 18.0];
            let control = push(
                ui,
                format!("mod_{parameter}"),
                tooltip,
                bounds,
                None,
                UiGesture::Drag,
                None,
                Some(bind(parameter, false)),
                &format!("{tooltip}; drag vertically"),
            );
            control.visible_when = Some(when.clone());
            control.drawing = vec![
                Draw::Value {
                    align: TextAlign::Center,
                    position: [(bounds[2] / 2.0).into(), 3.5.into()],
                    value: UiValue::Expression(Box::new(UiExpression::Multiply {
                        a: UiValue::parameter(*parameter, false),
                        b: 100.0.into(),
                    })),
                    prefix: String::new(),
                    suffix: "%".into(),
                    color: ACCENT,
                    size: 10.0,
                    decimals: 0,
                },
                Draw::Text {
                    position: [(bounds[2] / 2.0).into(), 3.5.into()],
                    text: String::new(),
                    color: [3, 1, 1, 0],
                    parameter: Some((*parameter).into()),
                    decimals: 0,
                    align: TextAlign::Center,
                    format: TextFormat::Percent,
                    size: 10.0,
                },
            ];
        }
    }
}

fn chrome() -> Vec<Draw> {
    let mut out = Vec::new();
    for x in SECTION_BREAKS {
        out.push(Draw::Line { from: [x.into(), 4.0.into()], to: [x.into(), 164.0.into()], color: BORDER, width: 1.0 });
    }
    // Section headings.
    out.push(text_at(6.0, 4.0, "OSC / MIX", 9.0, ACCENT, TextAlign::Left));
    out.push(text_at(156.0, 8.0, "OSC 1", 9.0, TEXT, TextAlign::Left));
    out.push(text_at(156.0, 28.0, "OSC 2", 9.0, TEXT, TextAlign::Left));
    out.push(text_at(156.0, 48.0, "SUB", 9.0, TEXT, TextAlign::Left));
    out.push(text_at(350.0, 5.0, "FILTER", 9.0, ACCENT, TextAlign::Left));
    out.push(text_at(350.0, 91.0, "FILTER ENV", 8.0, ACCENT, TextAlign::Left));
    out.push(text_at(506.0, 5.0, "LFO", 9.0, ACCENT, TextAlign::Left));
    out.push(text_at(822.0, 5.0, "AMP ENV", 9.0, ACCENT, TextAlign::Left));
    out.push(text_at(942.0, 5.0, "VOICE", 9.0, ACCENT, TextAlign::Left));

    // Thin dividers between the four oscillator dial groups and the sub/noise levels.
    for x in [4.0 + 4.0 * 33.8, 4.0 + 8.0 * 33.8, 4.0 + 9.0 * 33.8] {
        out.push(Draw::Line { from: [x.into(), 68.0.into()], to: [x.into(), 162.0.into()], color: BORDER, width: 1.0 });
    }
    out
}

fn compact() -> DeviceUi {
    let mut ui = DeviceUi {
        size: [COMPACT_WIDTH, COMPACT_HEIGHT],
        viewport_size: Some([COMPACT_WIDTH, COMPACT_HEIGHT]),
        background: [3, 1, 2, 255],
        hidden_parameters: hidden_parameters(),
        accent_on: true,
        ..DeviceUi::default()
    };
    push(
        &mut ui,
        "chrome".into(),
        "Panel chrome",
        [0.0, 0.0, COMPACT_WIDTH, COMPACT_HEIGHT],
        Some(Widget::Graphic { drawing: chrome() }),
        UiGesture::Drag,
        None,
        None,
        "",
    );

    // Oscillators: live scope and wave selectors above, ten dials below.
    push(
        &mut ui,
        "osc_mix_scope".into(),
        "Oscillator mix waveform",
        [6.0, 14.0, 142.0, 48.0],
        Some(Widget::OscillatorMixScope {
            sources: vec![
                OscillatorMixSource {
                    wave: "osc1_wave".into(),
                    shape: None,
                    pulse_width: Some("osc1_pulse_width".into()),
                    gain: "osc1_level".into(),
                    enabled: None,
                    octave: None,
                    octave_offset: None,
                    detune: Some("osc1_coarse".into()),
                    detune_cents: Some("osc1_fine".into()),
                },
                OscillatorMixSource {
                    wave: "osc2_wave".into(),
                    shape: None,
                    pulse_width: Some("osc2_pulse_width".into()),
                    gain: "osc2_level".into(),
                    enabled: None,
                    octave: None,
                    octave_offset: None,
                    detune: Some("osc2_coarse".into()),
                    detune_cents: Some("osc2_fine".into()),
                },
                OscillatorMixSource {
                    wave: "sub_wave".into(),
                    shape: None,
                    pulse_width: None,
                    gain: "sub_level".into(),
                    enabled: None,
                    octave: None,
                    octave_offset: Some(-1.0),
                    detune: None,
                    detune_cents: None,
                },
            ],
            noise: Some(NoiseMixSource { gain: "noise_level".into(), enabled: None }),
        }),
        UiGesture::Position,
        None,
        None,
        "Live waveform mix of the oscillators and noise",
    );
    for (prefix, name, y) in [("osc1", "Oscillator 1", 4.0), ("osc2", "Oscillator 2", 24.0)] {
        let wave = format!("{prefix}_wave");
        let tooltip = format!("{name} waveform: Saw, Triangle or Pulse");
        set_button(&mut ui, &wave, 0, OSC_WAVES[0], [188.0, y, 42.0, 18.0], name, &tooltip);
        set_button(&mut ui, &wave, 1, OSC_WAVES[1], [232.0, y, 56.0, 18.0], name, &tooltip);
        set_button(&mut ui, &wave, 2, OSC_WAVES[2], [292.0, y, 48.0, 18.0], name, &tooltip);
    }
    let sub_tooltip = "Sub-oscillator waveform an octave below the played note";
    set_button(&mut ui, "sub_wave", 0, "Square", [188.0, 44.0, 62.0, 18.0], "Sub oscillator", sub_tooltip);
    set_button(&mut ui, "sub_wave", 1, "Triangle", [254.0, 44.0, 64.0, 18.0], "Sub oscillator", sub_tooltip);

    let osc_dial = |index: usize| [4.0 + index as f32 * 33.8, 66.0, 33.8, 98.0];
    dial(
        &mut ui,
        "osc1_coarse",
        "Coarse",
        osc_dial(0),
        TextFormat::Number,
        0,
        false,
        "Oscillator 1 coarse tuning in semitones",
    );
    dial(&mut ui, "osc1_fine", "Fine", osc_dial(1), TextFormat::Number, 0, false, "Oscillator 1 fine tuning in cents");
    dial(
        &mut ui,
        "osc1_pulse_width",
        "PW",
        osc_dial(2),
        TextFormat::Percent,
        0,
        false,
        "Oscillator 1 pulse width when its wave is Pulse",
    );
    level_dial(&mut ui, "osc1_level", "Level", osc_dial(3), "Oscillator 1 mixer level");
    dial(
        &mut ui,
        "osc2_coarse",
        "Coarse",
        osc_dial(4),
        TextFormat::Number,
        0,
        false,
        "Oscillator 2 coarse tuning in semitones",
    );
    dial(&mut ui, "osc2_fine", "Fine", osc_dial(5), TextFormat::Number, 0, false, "Oscillator 2 fine tuning in cents");
    dial(
        &mut ui,
        "osc2_pulse_width",
        "PW",
        osc_dial(6),
        TextFormat::Percent,
        0,
        false,
        "Oscillator 2 pulse width when its wave is Pulse",
    );
    level_dial(&mut ui, "osc2_level", "Level", osc_dial(7), "Oscillator 2 mixer level");
    level_dial(&mut ui, "sub_level", "Sub", osc_dial(8), "Sub-oscillator level");
    level_dial(&mut ui, "noise_level", "Noise", osc_dial(9), "White-noise level");

    // Filter and its envelope.
    let filter_tooltip = "Filter mode: Low-pass, Band-pass or High-pass";
    for (index, label, x, width) in [(0u16, "Low", 388.0, 34.0), (1, "Band", 424.0, 36.0), (2, "High", 462.0, 34.0)] {
        set_button(&mut ui, "filter_mode", index, label, [x, 2.0, width, 18.0], "Filter", filter_tooltip);
    }
    for (id, caption, format, decimals, logarithmic, tooltip, x, width) in [
        ("filter_cutoff", "Cutoff", TextFormat::Frequency, 0, true, "Filter cutoff frequency", 348.0, 72.0),
        ("filter_resonance", "Reso", TextFormat::Percent, 0, false, "Filter resonance", 424.0, 72.0),
    ] {
        dial(&mut ui, id, caption, [x, 22.0, width, 68.0], format, decimals, logarithmic, tooltip);
    }
    for (id, caption, format, decimals, logarithmic, x) in [
        ("filter_env_attack", "A", TextFormat::Seconds, 0, true, 348.0),
        ("filter_env_decay", "D", TextFormat::Seconds, 0, true, 385.0),
        ("filter_env_sustain", "S", TextFormat::Percent, 0, false, 422.0),
        ("filter_env_release", "R", TextFormat::Seconds, 0, true, 459.0),
    ] {
        dial(&mut ui, id, caption, [x, 100.0, 37.0, 64.0], format, decimals, logarithmic, "Filter envelope");
    }

    // LFO.
    toggle(&mut ui, "lfo_sync", "Sync", [550.0, 2.0, 60.0, 20.0], "Sync the LFO to the song tempo");
    menu(
        &mut ui,
        "lfo_wave",
        "LFO wave",
        [504.0, 24.0, 108.0, 20.0],
        "LFO waveform: Sine, Triangle, Saw, Square or Sample & Hold",
    );
    let rate = dial(
        &mut ui,
        "lfo_rate",
        "Rate",
        [506.0, 50.0, 52.0, 112.0],
        TextFormat::Frequency,
        2,
        true,
        "Free-running LFO rate in hertz",
    );
    rate.active_when = Some(ActiveWhen::new(equals("lfo_sync", 0.0), "Sync is on; choose a synced division"));
    let synced =
        menu(&mut ui, "lfo_synced_rate", "Synced LFO rate", [560.0, 54.0, 50.0, 22.0], "Tempo-synced LFO division");
    synced.visible_when = Some(equals("lfo_sync", 1.0));

    // Modulators / MIDI tabs and editable routing cells, switched by the host-owned page.
    for (page, label, tooltip) in [
        (PAGE_MODULATORS, "Modulators", "Show LFO and filter-envelope modulation routing"),
        (PAGE_MIDI, "MIDI", "Show key, velocity and aftertouch routing"),
    ] {
        let x = if page == PAGE_MODULATORS { 621.0 } else { 718.0 };
        push(
            &mut ui,
            format!("page_{page}"),
            label,
            [x, 3.0, 95.0, 18.0],
            Some(Widget::Button { label: label.into(), off_label: None, indicator: false }),
            UiGesture::Set(page),
            Some(bind(PAGE_ID, false)),
            None,
            tooltip,
        );
    }
    table_page(&mut ui, PAGE_MODULATORS, "Modulators table", &MOD_HEADERS, MOD_COL_X, MOD_COL_W, &MOD_PAGE_ROWS);
    table_page(&mut ui, PAGE_MIDI, "MIDI table", &MIDI_HEADERS, MIDI_COL_X, MIDI_COL_W, &MIDI_PAGE_ROWS);

    // Amplitude envelope in a two-by-two block with readable captions.
    let amp_env_dials = [
        ("amp_env_attack", "Attack", TextFormat::Seconds, 0, true, [820.0, 24.0]),
        ("amp_env_decay", "Decay", TextFormat::Seconds, 0, true, [876.0, 24.0]),
        ("amp_env_sustain", "Sustain", TextFormat::Percent, 0, false, [820.0, 94.0]),
        ("amp_env_release", "Release", TextFormat::Seconds, 0, true, [876.0, 94.0]),
    ];
    for (id, caption, format, decimals, logarithmic, [x, y]) in amp_env_dials {
        dial(&mut ui, id, caption, [x, y, 54.0, 68.0], format, decimals, logarithmic, "Amplitude envelope");
    }

    // Voice mode and master controls.
    menu(&mut ui, "voice_mode", "Voice mode", [974.0, 2.0, 50.0, 20.0], "Voice mode: Poly, Mono or Unison");
    let legato = toggle(
        &mut ui,
        "legato",
        "Legato",
        [1028.0, 2.0, 44.0, 20.0],
        "Mono legato: overlapping notes retune without retriggering envelopes",
    );
    legato.active_when = Some(ActiveWhen::new(equals("voice_mode", 1.0), "Mono mode only"));
    let unison = dial(
        &mut ui,
        "unison_spread",
        "Unison",
        [940.0, 24.0, 33.0, 140.0],
        TextFormat::Percent,
        0,
        false,
        "Unison Spread: detune and stereo width of the eight-voice stack",
    );
    unison.active_when = Some(ActiveWhen::new(equals("voice_mode", 2.0), "Unison mode only"));
    dial(
        &mut ui,
        "volume",
        "Volume",
        [973.0, 24.0, 40.0, 140.0],
        TextFormat::Decibels,
        0,
        false,
        "Master output volume",
    );
    dial(
        &mut ui,
        "glide",
        "Glide",
        [1013.0, 24.0, 32.0, 140.0],
        TextFormat::Seconds,
        0,
        false,
        "Mono and Unison portamento time",
    );
    dial(
        &mut ui,
        "pitch_bend_range",
        "Bend",
        [1045.0, 24.0, 31.0, 140.0],
        TextFormat::Number,
        1,
        false,
        "Pitch bend range in semitones",
    );

    ui
}
