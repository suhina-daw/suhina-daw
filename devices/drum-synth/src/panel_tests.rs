// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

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
    &["snare_tune", "snare_body_decay", "snare_noise_level", "snare_noise_decay", "snare_noise_color", "snare_balance"],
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
