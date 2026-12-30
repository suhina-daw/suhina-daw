// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Drum Synth's compact panel (`docs/spec/drum-synth.md` › Panel): the Voice buttons, the shared
//! Volume, the selected voice's decay envelope as a curve, and up to seven dials for the selected
//! voice. Controls of the other voices stay in the layout with `visible_when` so switching the
//! voice shows that voice's own settings.

use suhina_device_api::{ParamKind, Scale, Unit};
use suhina_device_sdk::builtin::Layout;
use suhina_device_sdk::ui::{
    CustomControl, DeviceUi, Draw, PLOT_X_ID, TextAlign, TextFormat, UiBinding, UiExpression, UiGesture, UiValue,
    Widget,
};

use crate::params::{CHOKE_NAMES, PARAMS, VOICE_NAMES, param as p};

/// The compact canvas: wide enough for seven dials beside Volume and the envelope display.
pub const WIDTH: f32 = 732.0;
/// The compact canvas height: a voice row above one row of dials.
pub const HEIGHT: f32 = 124.0;

const TEXT: [u8; 4] = [3, 1, 1, 255];
const DISPLAY: [u8; 4] = [3, 0, 1, 255];
const SERIES_1: [u8; 4] = [3, 0, 2, 255];
const SERIES_2: [u8; 4] = [3, 0, 3, 255];
const GRID: [u8; 4] = [3, 1, 4, 90];

const VOICE_X: f32 = 4.0;
const VOICE_Y: f32 = 4.0;
const VOICE_W: f32 = 68.0;
const VOICE_H: f32 = 22.0;
const VOICE_GAP: f32 = 4.0;

const DIAL_W: f32 = 72.0;
const DIAL_H: f32 = 84.0;
const DIAL_Y: f32 = 34.0;
const VOLUME_X: f32 = 4.0;
const ENV_X: f32 = 80.0;
const ENV_W: f32 = 140.0;
const ENV_H: f32 = 84.0;
const DIALS_X: f32 = 224.0;
const PLOT_TOP: f32 = 24.0;
const PLOT_BOTTOM: f32 = ENV_H - 10.0;

const TOOLTIP: &str = "Drag vertically; Shift for precision; double click resets";

/// The Drum Synth layout.
pub fn layout() -> Layout {
    Layout { ui: Some(panel()), ..Layout::default() }
}

/// `voice == index` as a visibility expression.
fn voice_is(index: usize) -> UiValue {
    UiValue::Expression(Box::new(UiExpression::Equal {
        a: UiValue::parameter("voice", false),
        b: UiValue::from(index as f32),
    }))
}

fn hidden_parameters() -> Vec<String> {
    PARAMS.iter().map(|parameter| parameter.id.to_string()).collect()
}

#[allow(clippy::too_many_arguments)]
fn push(
    ui: &mut DeviceUi,
    id: &str,
    name: &str,
    bounds: [f32; 4],
    widget: Option<Widget>,
    gesture: UiGesture,
    x: Option<UiBinding>,
    y: Option<UiBinding>,
    drawing: Vec<Draw>,
    tooltip: &str,
    visible_when: Option<UiValue>,
) {
    ui.controls.push(CustomControl {
        id: id.into(),
        name: name.into(),
        tooltip: tooltip.into(),
        bounds,
        widget,
        gesture,
        x,
        y,
        drawing,
        visible_when,
        active_when: None,
    });
}

fn text_format(unit: Unit) -> TextFormat {
    match unit {
        Unit::Hertz => TextFormat::Frequency,
        Unit::Seconds => TextFormat::Seconds,
        Unit::Percent => TextFormat::Percent,
        Unit::Decibels => TextFormat::Decibels,
        _ => TextFormat::Number,
    }
}

fn decimals(unit: Unit) -> usize {
    match unit {
        Unit::Hertz | Unit::Decibels => 1,
        Unit::Seconds | Unit::Octaves => 2,
        Unit::Percent | Unit::Semitones | Unit::None => 0,
        _ => 2,
    }
}

#[allow(clippy::too_many_arguments)]
fn dial(ui: &mut DeviceUi, parameter: usize, bounds: [f32; 4], visible_when: Option<UiValue>) {
    let Some(info) = PARAMS.get(parameter) else {
        return;
    };
    let id = info.id.as_ref();
    let caption = info.name.as_ref();
    let logarithmic = matches!(info.kind, ParamKind::Continuous(Scale::Logarithmic));
    let format = text_format(info.unit);
    let decimals = decimals(info.unit);
    let y = UiBinding { parameter: id.into(), logarithmic, drag_scale: 1.0 };
    push(
        ui,
        &format!("{id}_dial"),
        caption,
        bounds,
        Some(Widget::Dial { label: caption.into(), decimals, format, image: None, readout: None }),
        UiGesture::Drag,
        None,
        Some(y),
        vec![],
        TOOLTIP,
        visible_when,
    );
}

fn push_voice_buttons(ui: &mut DeviceUi) {
    for (index, name) in VOICE_NAMES.iter().enumerate() {
        let x = VOICE_X + index as f32 * (VOICE_W + VOICE_GAP);
        push(
            ui,
            &format!("voice_{index}"),
            name,
            [x, VOICE_Y, VOICE_W, VOICE_H],
            Some(Widget::Button { label: (*name).into(), off_label: None, indicator: false }),
            UiGesture::Set(index as u16),
            Some(UiBinding::new("voice")),
            None,
            vec![],
            &format!("Select the {} voice", name),
            None,
        );
    }
}

/// The exponential decay curve for the envelope display. The horizontal axis is logarithmic in
/// time across the decay parameter's full range, so the curve falls to -60 dB at the knot's
/// position and past it stays at the floor.
fn decay_curve(parameter: &str, min_seconds: f64, max_seconds: f64, top: f32, bottom: f32) -> UiValue {
    let x = UiValue::parameter(PLOT_X_ID, false);
    let decay = UiValue::parameter(parameter, false);
    let ln_min = min_seconds.ln() as f32;
    let ln_ratio = (max_seconds / min_seconds).ln() as f32;
    // t / decay = exp(ln(min) + x · ln(max/min) − ln(decay)); level = exp(−ln(1000) · t/decay).
    let relative = (UiValue::from(ln_min) + x * UiValue::from(ln_ratio) + UiValue::from(-1.0) * decay.ln()).exp();
    let level = (relative * UiValue::from(-6.907_755_3_f32)).exp();
    UiValue::from(bottom) + UiValue::from(-(bottom - top)) * level
}

struct Curve {
    parameter: &'static str,
    min_seconds: f64,
    max_seconds: f64,
    color: [u8; 4],
}

fn envelope_curves(voice: usize) -> Vec<Curve> {
    match voice {
        0 => vec![Curve { parameter: "kick_decay", min_seconds: 0.02, max_seconds: 2.0, color: SERIES_1 }],
        1 => vec![
            Curve { parameter: "snare_body_decay", min_seconds: 0.01, max_seconds: 0.5, color: SERIES_1 },
            Curve { parameter: "snare_noise_decay", min_seconds: 0.01, max_seconds: 1.0, color: SERIES_2 },
        ],
        2 => vec![Curve { parameter: "hihat_decay", min_seconds: 0.005, max_seconds: 2.0, color: SERIES_1 }],
        3 => vec![Curve { parameter: "clap_tail", min_seconds: 0.02, max_seconds: 1.0, color: SERIES_1 }],
        4 => vec![Curve { parameter: "tom_decay", min_seconds: 0.03, max_seconds: 2.0, color: SERIES_1 }],
        _ => vec![Curve { parameter: "cymbal_decay", min_seconds: 0.1, max_seconds: 8.0, color: SERIES_1 }],
    }
}

fn envelope_drawing(voice: usize) -> Vec<Draw> {
    let mut drawing = vec![
        Draw::Rect { rect: [0.0.into(), 0.0.into(), ENV_W.into(), ENV_H.into()], color: DISPLAY, radius: 4.0 },
        Draw::Text {
            position: [8.0.into(), 14.0.into()],
            text: "Envelope".into(),
            size: 9.0,
            color: TEXT,
            parameter: None,
            decimals: 0,
            align: TextAlign::Left,
            format: TextFormat::Number,
        },
    ];
    for fraction in [0.25_f32, 0.5, 0.75] {
        let y = PLOT_TOP + (PLOT_BOTTOM - PLOT_TOP) * fraction;
        drawing.push(Draw::Line {
            from: [8.0.into(), y.into()],
            to: [(ENV_W - 8.0).into(), y.into()],
            color: GRID,
            width: 1.0,
        });
    }
    drawing.push(Draw::Line {
        from: [8.0.into(), PLOT_BOTTOM.into()],
        to: [(ENV_W - 8.0).into(), PLOT_BOTTOM.into()],
        color: GRID,
        width: 1.0,
    });
    for curve in envelope_curves(voice) {
        drawing.push(Draw::Plot {
            from: 8.0.into(),
            to: (ENV_W - 8.0).into(),
            top: PLOT_TOP.into(),
            bottom: PLOT_BOTTOM.into(),
            samples: 96,
            y: decay_curve(curve.parameter, curve.min_seconds, curve.max_seconds, PLOT_TOP, PLOT_BOTTOM),
            color: curve.color,
            width: 1.8,
        });
    }
    drawing
}

fn push_envelope(ui: &mut DeviceUi) {
    for voice in 0..VOICE_NAMES.len() {
        push(
            ui,
            &format!("envelope_{voice}"),
            "Envelope",
            [ENV_X, DIAL_Y, ENV_W, ENV_H],
            Some(Widget::Graphic { drawing: envelope_drawing(voice) }),
            UiGesture::Drag,
            None,
            None,
            vec![],
            "",
            Some(voice_is(voice)),
        );
    }
}

fn push_choke_menu(ui: &mut DeviceUi) {
    let x = DIALS_X + 5.0 * DIAL_W;
    let when = Some(voice_is(2));
    push(
        ui,
        "hihat_choke_label",
        "Choke Group",
        [x, DIAL_Y + 10.0, DIAL_W - 2.0, 16.0],
        Some(Widget::Label { label: "Choke".into() }),
        UiGesture::Drag,
        None,
        None,
        vec![],
        "",
        when.clone(),
    );
    push(
        ui,
        "hihat_choke_menu",
        "Choke Group",
        [x, DIAL_Y + 32.0, DIAL_W - 2.0, 24.0],
        Some(Widget::Menu),
        UiGesture::Menu,
        Some(UiBinding::new("hihat_choke")),
        None,
        vec![],
        &format!(
            "Hi-hat choke group: Off stops nothing; groups 1 to 4 cut other hi-hats of the same group ({} options)",
            CHOKE_NAMES.len()
        ),
        when,
    );
}

const KICK_DIALS: [usize; 7] =
    [p::KICK_PITCH, p::KICK_SWEEP, p::KICK_SWEEP_TIME, p::KICK_DECAY, p::KICK_CLICK, p::KICK_DRIVE, p::KICK_TONE];
const SNARE_DIALS: [usize; 6] = [
    p::SNARE_TUNE,
    p::SNARE_BODY_DECAY,
    p::SNARE_NOISE_LEVEL,
    p::SNARE_NOISE_DECAY,
    p::SNARE_NOISE_COLOR,
    p::SNARE_BALANCE,
];
const HIHAT_DIALS: [usize; 5] = [p::HIHAT_TUNE, p::HIHAT_DECAY, p::HIHAT_BANDPASS, p::HIHAT_HIGHPASS, p::HIHAT_NOISE];
const CLAP_DIALS: [usize; 5] = [p::CLAP_BURSTS, p::CLAP_SPACING, p::CLAP_TAIL, p::CLAP_BANDPASS, p::CLAP_WIDTH];
const TOM_DIALS: [usize; 5] = [p::TOM_PITCH, p::TOM_BEND, p::TOM_BEND_TIME, p::TOM_DECAY, p::TOM_SKIN];
const CYMBAL_DIALS: [usize; 5] =
    [p::CYMBAL_TUNE, p::CYMBAL_DECAY, p::CYMBAL_BRIGHTNESS, p::CYMBAL_RING, p::CYMBAL_NOISE];

fn panel() -> DeviceUi {
    let mut ui = DeviceUi { size: [WIDTH, HEIGHT], hidden_parameters: hidden_parameters(), ..DeviceUi::default() };
    push_voice_buttons(&mut ui);
    dial(&mut ui, p::VOLUME, [VOLUME_X, DIAL_Y, DIAL_W, DIAL_H], None);
    push_envelope(&mut ui);
    let voices: [&[usize]; 6] = [&KICK_DIALS, &SNARE_DIALS, &HIHAT_DIALS, &CLAP_DIALS, &TOM_DIALS, &CYMBAL_DIALS];
    for (voice, parameters) in voices.iter().enumerate() {
        for (column, &parameter) in parameters.iter().enumerate() {
            let x = DIALS_X + column as f32 * DIAL_W;
            dial(&mut ui, parameter, [x, DIAL_Y, DIAL_W, DIAL_H], Some(voice_is(voice)));
        }
    }
    push_choke_menu(&mut ui);
    ui
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::INFO;

    fn visible_values(voice: usize) -> impl Fn(&str, bool, bool) -> f64 {
        move |id, _, _| {
            if id == "voice" {
                voice as f64
            } else {
                INFO.params.iter().find(|parameter| parameter.id == id).map_or(0.0, |parameter| parameter.default)
            }
        }
    }

    fn visible(ui: &DeviceUi, voice: usize) -> Vec<&CustomControl> {
        let values = visible_values(voice);
        ui.controls
            .iter()
            .filter(|control| control.visible_when.as_ref().is_none_or(|value| value.evaluate(&values) > 0.0))
            .collect()
    }

    #[test]
    fn the_panel_loads_and_places_every_control_inside_it() {
        let loaded = layout().panel(&INFO).expect("the layout loads");
        let ui = loaded.ui.expect("a compact canvas");
        assert_eq!(ui.size, [WIDTH, HEIGHT]);
        for control in &ui.controls {
            let [x, y, w, h] = control.bounds;
            assert!(x >= 0.0 && y >= 0.0, "{} is outside", control.id);
            assert!(x + w <= WIDTH && y + h <= HEIGHT, "{} is outside", control.id);
            assert!(!control.id.is_empty() && !control.name.is_empty(), "{} needs an id and a name", control.id);
        }
        let id_count = ui.controls.iter().map(|control| control.id.as_str()).collect::<std::collections::HashSet<_>>();
        assert_eq!(id_count.len(), ui.controls.len(), "control ids are unique");
        assert_eq!(ui.hidden_parameters.len(), INFO.params.len());
        for parameter in INFO.params.iter() {
            assert!(ui.hidden_parameters.contains(&parameter.id.to_string()), "{} hidden", parameter.id);
        }
    }

    #[test]
    fn every_voice_shows_its_own_settings_and_the_shared_controls() {
        let loaded = layout().panel(&INFO).expect("the layout loads");
        let ui = loaded.ui.expect("a compact canvas");
        for voice in 0..VOICE_NAMES.len() {
            let shown = visible(&ui, voice);
            let bound: Vec<&str> = shown
                .iter()
                .flat_map(|control| [control.x.as_ref(), control.y.as_ref()].into_iter().flatten())
                .map(|binding| binding.parameter.as_str())
                .collect();
            for parameter in INFO.params.iter() {
                let id = parameter.id.as_ref();
                let should_show =
                    id == "voice" || id == "volume" || DATA_GROUPS.get(voice).is_some_and(|group| group.contains(&id));
                assert_eq!(
                    bound.contains(&id),
                    should_show,
                    "voice {voice}: parameter {id} bound={:?} should_show={should_show}",
                    bound.contains(&id)
                );
            }
            // The envelope display and every visible control stay inside the canvas and do not
            // overlap one another.
            for (i, a) in shown.iter().enumerate() {
                let [ax, ay, aw, ah] = a.bounds;
                assert!(ax >= 0.0 && ay >= 0.0 && ax + aw <= WIDTH && ay + ah <= HEIGHT, "{}", a.id);
                for b in shown.iter().skip(i + 1) {
                    let [bx, by, bw, bh] = b.bounds;
                    let apart = ax + aw <= bx || bx + bw <= ax || ay + ah <= by || by + bh <= ay;
                    assert!(apart, "voice {voice}: {} overlaps {}", a.id, b.id);
                }
                assert!(matches!(a.gesture, UiGesture::Drag | UiGesture::Set(_) | UiGesture::Menu), "{}", a.id);
            }
            assert_eq!(shown.iter().filter(|c| matches!(c.widget, Some(Widget::Graphic { .. }))).count(), 1);
        }
    }

    const DATA_GROUPS: [&[&str]; 6] = [
        &["kick_pitch", "kick_sweep", "kick_sweep_time", "kick_decay", "kick_click", "kick_drive", "kick_tone"],
        &[
            "snare_tune",
            "snare_body_decay",
            "snare_noise_level",
            "snare_noise_decay",
            "snare_noise_color",
            "snare_balance",
        ],
        &["hihat_tune", "hihat_decay", "hihat_bandpass", "hihat_highpass", "hihat_noise", "hihat_choke"],
        &["clap_bursts", "clap_spacing", "clap_tail", "clap_bandpass", "clap_width"],
        &["tom_pitch", "tom_bend", "tom_bend_time", "tom_decay", "tom_skin"],
        &["cymbal_tune", "cymbal_decay", "cymbal_brightness", "cymbal_ring", "cymbal_noise"],
    ];

    #[test]
    fn the_volume_dial_uses_the_same_linear_travel_as_the_parameter() {
        let loaded = layout().panel(&INFO).expect("the layout loads");
        let ui = loaded.ui.expect("a compact canvas");
        let dial = ui.controls.iter().find(|control| control.id == "volume_dial").expect("volume dial");
        let binding = dial.y.as_ref().expect("volume binds Y");
        assert_eq!(binding.parameter, "volume");
        assert!(!binding.logarithmic);
        let volume = INFO.params.iter().find(|parameter| parameter.id == "volume").expect("volume parameter");
        assert!(matches!(volume.kind, ParamKind::Continuous(Scale::Linear)));
        let value = -40.0;
        let expected = (value - volume.min) / (volume.max - volume.min);
        assert!((volume.to_normalized(value) - expected).abs() < 1e-12);
    }

    #[test]
    fn the_envelope_curves_are_finite_and_fall_with_the_decay_setting() {
        let loaded = layout().panel(&INFO).expect("the layout loads");
        let ui = loaded.ui.expect("a compact canvas");
        for voice in 0..VOICE_NAMES.len() {
            let graphic =
                ui.controls.iter().find(|control| control.id == format!("envelope_{voice}")).expect("envelope graphic");
            let Some(Widget::Graphic { drawing }) = &graphic.widget else {
                panic!("envelope {voice} is not a graphic");
            };
            let plots: Vec<&Draw> = drawing.iter().filter(|draw| matches!(draw, Draw::Plot { .. })).collect();
            assert!(!plots.is_empty(), "voice {voice} has a curve");
            for plot in plots {
                let Draw::Plot { top, bottom, y, .. } = plot else { continue };
                let top = top.number(&visible_values(voice));
                let bottom = bottom.number(&visible_values(voice));
                assert!(top < bottom, "top {top}, bottom {bottom}");
                let mut previous = f64::NEG_INFINITY;
                for step in 0..=32 {
                    let x = f64::from(step) / 32.0;
                    let value = y.number(&|id, _norm, _log| {
                        if id == PLOT_X_ID {
                            x
                        } else {
                            let found = INFO.params.iter().find(|parameter| parameter.id == id);
                            found.map_or(0.0, |parameter| parameter.default)
                        }
                    });
                    assert!(value.is_finite(), "voice {voice} x {x}: {value}");
                    assert!(value >= top - 1e-6 && value <= bottom + 1e-6, "voice {voice} x {x}: {value}");
                    // Screen y grows downward, so a falling envelope's y never decreases.
                    assert!(value >= previous - 1e-6, "voice {voice} rises at x {x}: {value} after {previous}");
                    previous = value;
                }
            }
        }
        // The choke menu lists the four groups after Off.
        assert_eq!(CHOKE_NAMES, ["Off", "1", "2", "3", "4"]);
    }
}
