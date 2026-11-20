// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Expanded pages expose the existing engine honestly; page selection stays in the host.

use super::Canvas;
use suhina_device_sdk::ui::{DeviceUi, UiGesture, Widget};

/// The editor's look over its light artwork: see-through cards instead of solid sections,
/// pill buttons, a dark lit button and a brass accent. Dark themes keep the theme's own look.
const EDITOR_STYLE: &str = "@media (prefers-color-scheme: light) {
  device-section { background-color: rgba(255, 250, 242, 0.55); color: #8a6a4c;
    border-color: rgba(110, 78, 48, 0.22); border-width: 1px; radius: 12px;
    box-shadow: 0 6px 18px rgba(90, 60, 30, 0.12); }
  button { image: none; background-color: rgba(255, 252, 246, 0.62); color: #4b3a2c;
    border-color: rgba(110, 78, 48, 0.25); border-width: 1px; radius: 15px; accent-color: #d9a066; }
  dropdown { background-color: rgba(255, 252, 246, 0.62); color: #4b3a2c;
    border-color: rgba(110, 78, 48, 0.25); border-width: 1px; radius: 8px; }
  button:hover { background-color: rgba(255, 252, 246, 0.92); }
  button[checked] { background-color: #3b2b22; border-color: #3b2b22; color: #fbf1e3; }
  knob { color: #6b5442; accent-color: #b8742f; }
  knob-body { color: #fffaf3; }
  knob-ring { background-color: rgba(110, 78, 48, 0.16); }
  knob-pointer { color: #3b2b22; }
  label { color: #5b4636; }
}";
/// The revisions whose Model page shows #1599's struck-body group: a profile or a fitted set.
const PROFILE_OR_FITTED: &[u16] = &[2, 4];
pub(super) fn canvas() -> DeviceUi {
    // 40 points below the controls keep the artwork's logo clear of them.
    let mut ui = Canvas::new([880.0, 560.0]);
    ui.artwork(super::EDITOR_LIGHT);
    ui.style(EDITOR_STYLE);
    ui.title("Instrument", [24.0, 16.0, 400.0, 34.0], 28.0);
    ui.label("Experimental struck modal · revision 1", [24.0, 54.0, 450.0, 20.0]);
    ui.only_revision(1);
    ui.label("Experimental modal profile · revision 2", [24.0, 54.0, 450.0, 20.0]);
    ui.only_revision(2);
    ui.label("Experimental struck and bar bodies · revision 3", [24.0, 54.0, 450.0, 20.0]);
    ui.only_revision(3);
    ui.label("SOURCE", [632.0, 16.0, 220.0, 18.0]);
    ui.menu(
        "source",
        "Editor source",
        [632.0, 40.0, 220.0, 30.0],
        "Choose the modal body, local sample, or their Hybrid mix",
    );
    for (i, name) in ["Play", "Model", "Sample", "Hold"].into_iter().enumerate() {
        ui.navigate(name, [24.0 + i as f32 * 144.0, 92.0, 132.0, 32.0], i as u16, false);
    }

    // Beside the page buttons on every page, as the Source menu is.
    ui.toggle(
        "soft_pedal",
        "Soft pedal",
        [704.0, 92.0, 152.0, 32.0],
        "Una corda for fitted models: quieter, darker strikes without beating, as with a soft pedal (CC 67) held down",
    );

    ui.page(0);
    ui.group("PERFORMANCE", [24.0, 144.0, 832.0, 192.0]);
    ui.dial("gain", "Output gain", [40.0, 192.0, 120.0, 116.0], "Gain for both sources");
    ui.dial(
        "release",
        "Release",
        [174.0, 192.0, 120.0, 116.0],
        "After note-off: the damper for fitted models (caps every T60), the fade for samples and the original model",
    );
    ui.dial("blend", "Hybrid blend", [308.0, 192.0, 120.0, 116.0], "Hybrid only: move from modal body to local sample");
    ui.dial(
        "attack",
        "Attack",
        [442.0, 192.0, 120.0, 116.0],
        "Amplitude envelope rise for the sample and fitted models; 0 keeps a fitted recording's own attack",
    );
    ui.dial(
        "decay",
        "Decay",
        [576.0, 192.0, 120.0, 116.0],
        "Amplitude envelope fall to Sustain, for the sample and fitted models",
    );
    ui.dial(
        "sustain",
        "Sustain",
        [710.0, 192.0, 120.0, 116.0],
        "Amplitude envelope held level for the sample and fitted models; 100 % plays a recording as fitted",
    );
    ui.dial("blend", "Hybrid blend", [376.0, 192.0, 108.0, 116.0], "Hybrid only: move from modal body to local sample");
    ui.dial("attack", "Sample attack", [496.0, 192.0, 108.0, 116.0], "Sample layer only: onset fade time");
    ui.dial("sustain", "Sample sustain", [616.0, 192.0, 108.0, 116.0], "Sample layer only: held amplitude level");
    ui.dial(
        "stereo_width",
        "Stereo width",
        [736.0, 192.0, 108.0, 116.0],
        "Bar bodies: spread the bars from left (low) to right (high) like a row of bars",
    );
    ui.group("PLAYABLE RANGE", [24.0, 352.0, 832.0, 112.0]);
    for (i, (id, label)) in [
        ("key_low", "Lowest key"),
        ("key_high", "Highest key"),
        ("velocity_low", "Lowest velocity"),
        ("velocity_high", "Highest velocity"),
    ]
    .into_iter()
    .enumerate()
    {
        ui.number(id, label, 44.0 + i as f32 * 206.0, 390.0, 174.0);
    }
    ui.label(
        "Keys: C3 = 60. Pitch wheel ±2 semitones. Sustain pedal holds keys; CC 67 is the soft pedal.",
        [24.0, 486.0, 640.0, 24.0],
    );
    // Any fitted sound can glide: a note played while another key is held slides from its pitch.
    ui.toggle(
        "glide",
        "Legato glide",
        [680.0, 470.0, 176.0, 30.0],
        "Fitted models: a note played while another key is held glides from that key's pitch, with the recording's own glide shape when it has one",
    );
    ui.number("glide_time", "Glide time", 680.0, 504.0, 176.0);

    ui.page(1);
    ui.group("STRUCK BODY", [24.0, 144.0, 832.0, 180.0]);
    ui.only_revisions(PROFILE_OR_FITTED, 1);
    ui.dial(
        "body_decay",
        "Body decay",
        [54.0, 188.0, 170.0, 164.0],
        "Struck: fundamental T60. Profile and bars: scales their decays relative to 2 seconds. Next strike only",
    );
    ui.only_revisions(PROFILE_OR_FITTED, 1);
    ui.dial(
        "brightness",
        "Brightness",
        [248.0, 170.0, 150.0, 140.0],
        "Energy in the higher resonances; affects the next strike",
    );
    ui.only_revisions(PROFILE_OR_FITTED, 1);
    ui.dial(
        "structure",
        "Structure",
        [446.0, 170.0, 150.0, 140.0],
        "Stretch the original or accepted resonance frequencies; affects the next strike",
    );
    ui.only_revisions(PROFILE_OR_FITTED, 1);
    ui.dial(
        "strike",
        "Strike colour",
        [646.0, 208.0, 150.0, 138.0],
        "Creative excitation weighting of accepted modes, not a measured impact position; next strike only",
    );
    ui.only_revision(2);
    ui.dial(
        "strike",
        "Strike colour",
        [646.0, 170.0, 150.0, 140.0],
        "Creative excitation weighting of fitted modes, not a measured impact position; next strike only",
    );
    ui.only_revision(4);
    // Fitted models: several recordings, the hammer and the pedals.
    ui.group("FITTED MODEL", [24.0, 334.0, 832.0, 112.0]);
    ui.only_revision(4);
    for (i, (id, name, hint)) in [
        ("morph", "Source morph", "Weight between the model's sources (instruments); 50 % weighs every source equally"),
        (
            "velocity_brightness",
            "Velocity to brightness",
            "How much a harder or softer strike than the recording brightens or darkens it and changes its knock",
        ),
        ("damper_noise", "Damper noise", "The short noise of a damper landing on note-off"),
        ("pedal_resonance", "Pedal resonance", "Undamped strings ringing along while the sustain pedal is down"),
    ]
    .into_iter()
    .enumerate()
    {
        ui.dial(id, name, [54.0 + i as f32 * 196.0, 350.0, 110.0, 92.0], hint);
        ui.only_revision(4);
    }
    // Struck and the bar and tine bodies (revision 3, and 1 read as 3); a profile or fitted set
    // ignores them.
    super::editor_bodies::body_page(&mut ui);
    ui.label("Modes per voice", [40.0, 456.0, 196.0, 20.0]);
    ui.menu(
        "quality",
        "Modes per voice",
        [240.0, 452.0, 132.0, 30.0],
        "8 or 16 resonances per modal voice; fitted models: 64 or 128 sines",
    );
    ui.label("Modal and Hybrid sources · up to 16 modal voices", [400.0, 456.0, 440.0, 20.0]);
    ui.label(
        "An experimental resonator or a model fitted from recordings, not a calibrated instrument. Changes shape the next strike.",
        [24.0, 490.0, 832.0, 24.0],
    );

    ui.page(2);
    ui.waveform([24.0, 144.0, 832.0, 140.0]);
    ui.number("root", "Root key", 24.0, 304.0, 130.0);
    ui.label("Playback", [182.0, 304.0, 148.0, 18.0]);
    ui.caption_of("playback");
    ui.menu(
        "playback",
        "Sample playback",
        [182.0, 326.0, 148.0, 28.0],
        "Gate follows the key, One shot runs to the end, Loop repeats the loop region, Sustain holds in segments of the loop region, Continue holds with the fitted continuation",
    );
    for (i, (id, label)) in
        [("start", "Source start"), ("end", "Source end"), ("loop_start", "Loop start"), ("loop_end", "Loop end")]
            .into_iter()
            .enumerate()
    {
        ui.number(id, label, 354.0 + i as f32 * 128.0, 304.0, 116.0);
    }
    ui.dial("attack", "Attack", [24.0, 386.0, 84.0, 104.0], "Amplitude envelope rise, sample and fitted models");
    ui.dial("decay", "Decay", [112.0, 386.0, 84.0, 104.0], "Amplitude envelope fall to Sustain");
    ui.dial("sustain", "Sustain", [200.0, 386.0, 92.0, 104.0], "Amplitude envelope held level");
    ui.add(
        "Sample analysis",
        Widget::SampleAnalysis,
        [300.0, 386.0, 548.0, 124.0],
        None,
        UiGesture::Drag,
        "Analyze the loaded sample locally, check its root proposal, then accept one undoable change",
    );

    // Continue playback: the held note carried on by the fitted continuation.
    ui.page(3);
    ui.group("HELD NOTE CONTINUATION", [24.0, 144.0, 832.0, 192.0]);
    for (i, (id, name, hint)) in [
        ("width", "Width", "Stereo width of the continuation and the recording around it; 0 is mono"),
        (
            "vibrato_depth",
            "Vibrato depth",
            "The vibrato's depth as a factor of the recorded; beyond 1 every partial follows it fully",
        ),
        ("vibrato_rate", "Vibrato rate", "The vibrato's rate in Hz; 0 keeps the recorded rate"),
        (
            "continuation_morph",
            "Hold morph",
            "Morph toward the second continuation set with instrument.setContinuationMorph; next note",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        ui.dial(id, name, [54.0 + i as f32 * 200.0, 192.0, 140.0, 124.0], hint);
    }
    ui.label(
        "Sample playback Continue: the recording plays to the loop region's end, then the fitted continuation carries the note on.",
        [24.0, 352.0, 832.0, 40.0],
    );
    ui.finish()
}
