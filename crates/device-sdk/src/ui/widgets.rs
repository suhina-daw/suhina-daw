// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
const TEXT: [u8; 4] = [236, 232, 225, 255];
const DARK: [u8; 4] = [37, 36, 33, 255];
const RIM: [u8; 4] = [56, 55, 51, 255];
const ACCENT: [u8; 4] = [166, 163, 255, 255];
const INK: [u8; 4] = [29, 28, 26, 255];
fn text(x: f32, y: f32, label: &str, color: [u8; 4], center: bool) -> Draw {
    Draw::Text {
        position: [x.into(), y.into()],
        text: label.into(),
        size: 10.,
        color,
        parameter: None,
        decimals: 0,
        align: if center { TextAlign::Center } else { TextAlign::Left },
        format: TextFormat::Number,
    }
}
fn rect(x: f32, y: f32, w: UiValue, h: f32, color: [u8; 4]) -> Draw {
    Draw::Rect { rect: [x.into(), y.into(), w, h.into()], color, radius: 0. }
}
fn equal(id: &str, v: u16) -> UiValue {
    UiValue::Expression(Box::new(UiExpression::Equal { a: UiValue::parameter(id, false), b: (v as f32).into() }))
}
fn readout(id: &str, x: f32, y: f32, decimals: usize, color: [u8; 4], center: bool) -> Draw {
    Draw::Text {
        position: [x.into(), y.into()],
        text: String::new(),
        size: 10.,
        color,
        parameter: Some(id.into()),
        decimals,
        align: if center { TextAlign::Center } else { TextAlign::Left },
        format: TextFormat::Number,
    }
}
fn conditional_text(x: f32, y: f32, label: &str, color: [u8; 4], visible: UiValue) -> Draw {
    let mut d = text(x, y, label, color, true);
    if let Draw::Text { position, .. } = &mut d {
        position[0] = UiValue::from(x) + (UiValue::from(1.) + visible * (-1.).into()) * 4096.0.into();
    }
    d
}
fn button(ui: &mut DeviceUi, id: &str, value: Option<u16>, label: &str, b: [f32; 4]) {
    let [_, _, w, h] = b;
    let active = value.map_or_else(|| UiValue::normalized(id, false), |v| equal(id, v));
    ui.controls.push(CustomControl {
        active_when: None,
        id: format!("{id}_{}", value.unwrap_or(99)),
        name: label.into(),
        tooltip: format!("{id}: {label}"),
        bounds: b,
        widget: None,
        visible_when: None,
        gesture: value.map_or(UiGesture::Toggle, UiGesture::Set),
        x: Some(UiBinding::new(id)),
        y: None,
        drawing: vec![
            rect(0., 0., w.into(), h, [46, 45, 42, 255]),
            rect(0., 0., active.clone() * w.into(), h, ACCENT),
            conditional_text(w / 2., 0., label, TEXT, UiValue::from(1.) + active.clone() * (-1.).into()),
            conditional_text(w / 2., 0., label, INK, active),
        ],
    });
}
fn number(ui: &mut DeviceUi, id: &str, b: [f32; 4], decimals: usize, log: bool, color: [u8; 4], center: bool) {
    ui.controls.push(CustomControl {
        active_when: None,
        id: id.into(),
        name: id.replace('_', " "),
        tooltip: "Drag vertically; Shift for precision; double click resets".into(),
        bounds: b,
        widget: None,
        visible_when: None,
        gesture: UiGesture::Drag,
        x: None,
        y: Some(UiBinding { parameter: id.into(), logarithmic: log, drag_scale: 1. }),
        drawing: vec![readout(id, if center { b[2] / 2. } else { 4. }, 0., decimals, color, center)],
    });
}
fn knob(ui: &mut DeviceUi, id: &str, label: &str, b: [f32; 4], log: bool) {
    let [x, y, w, h] = b;
    let label_height = if label.is_empty() { 0. } else { 12. };
    let angle = UiValue::from(-2.35) + UiValue::normalized(id, log) * 4.7.into();
    let cx = w / 2.;
    let cy = (h - 12.) / 2.;
    let center_y = cy + label_height;
    let radius = cy.clamp(0., 9.);
    ui.controls.push(CustomControl {
        active_when: None,
        id: id.into(),
        name: if label.is_empty() { id.replace('_', " ") } else { label.into() },
        tooltip: "Drag vertically; Shift for precision; double click resets".into(),
        bounds: [x, y - label_height, w, h + label_height],
        widget: None,
        visible_when: None,
        gesture: UiGesture::Drag,
        x: None,
        y: Some(UiBinding { parameter: id.into(), logarithmic: log, drag_scale: 1. }),
        drawing: vec![
            text(cx, 0., label, TEXT, true),
            Draw::Circle { center: [cx.into(), center_y.into()], radius: radius.into(), color: RIM },
            Draw::Circle {
                center: [cx.into(), center_y.into()],
                radius: (radius - 1.).max(0.).into(),
                color: [46, 45, 42, 255],
            },
            Draw::Line {
                from: [cx.into(), center_y.into()],
                to: [
                    UiValue::from(cx) + angle.clone().cos() * (radius - 2.).max(0.).into(),
                    UiValue::from(center_y) + angle.sin() * (radius - 2.).max(0.).into(),
                ],
                color: ACCENT,
                width: 1.5,
            },
            readout(id, cx, h - 12. + label_height, 0, TEXT, true),
        ],
    });
}

/// `Strands`' colors when a layout leaves them out: warm ivory, champagne gold, deep bronze and
/// a brass thread.
pub const STRAND_LIGHT: [u8; 4] = [255, 249, 237, 255];
pub const STRAND_MID: [u8; 4] = [222, 189, 135, 255];
pub const STRAND_SHADOW: [u8; 4] = [128, 87, 54, 255];
pub const STRAND_THREAD: [u8; 4] = [199, 128, 51, 255];

fn strand_light() -> [u8; 4] {
    STRAND_LIGHT
}

fn strand_mid() -> [u8; 4] {
    STRAND_MID
}

fn strand_shadow() -> [u8; 4] {
    STRAND_SHADOW
}

fn strand_thread() -> [u8; 4] {
    STRAND_THREAD
}

/// A dial's computed readout: the number its panel shows, with a prefix and suffix, in place of
/// the bound parameter's own value.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DialReadout {
    pub value: UiValue,
    #[serde(default)]
    pub prefix: String,
    #[serde(default)]
    pub suffix: String,
}

/// Reusable functional UI nodes. Each instance uses its control's bindings and bounds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Widget {
    /// Host-provided sample waveform with editable region/loop markers and recording actions.
    SampleWaveform,
    /// Host-backed sample input and recording controls, independent of the waveform.
    SampleRecording,
    /// Host-owned local analysis/proposal commands; never an automatable sound parameter.
    SampleAnalysis,
    /// The loaded sample's file name and its facts (sample rate, channels, length), or that no
    /// file is loaded; host-drawn, it takes no input.
    SampleFile,
    /// Cumulative ADSR; omitting release makes a bipolar Attack/Decay envelope.
    Envelope {
        attack: String,
        decay: String,
        level: String,
        release: Option<String>,
    },
    Button {
        label: String,
        #[serde(default)]
        off_label: Option<String>,
        #[serde(default)]
        indicator: bool,
    },
    Number {
        decimals: usize,
        format: TextFormat,
        color: [u8; 4],
        center: bool,
        #[serde(default)]
        bordered: bool,
        #[serde(default)]
        prefix: String,
        #[serde(default)]
        suffix: String,
    },
    Knob {
        label: String,
    },
    /// Ringed dial whose diameter follows the available control area.
    Dial {
        label: String,
        #[serde(default)]
        decimals: usize,
        #[serde(default)]
        format: TextFormat,
        /// The canvas's image asset drawn as the dial's face: the device's own knob, over which
        /// the host draws the value's arc and the pointer. No theme's knob artwork replaces it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        image: Option<String>,
        /// What the dial shows instead of its parameter's own value: a rate the range turns
        /// into hertz, a ratio from two parameters. Its normalized position still turns the
        /// bound parameter. Without it the dial shows the parameter in its `format`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        readout: Option<DialReadout>,
    },
    Stepper {
        decimals: usize,
    },
    /// Host-drawn live preview of one oscillator's waveform and its Shape. `wave` names a
    /// choice parameter whose option labels name oscillator waves (Sine, Triangle, Shark Tooth,
    /// Saturated, Saw, Pulse, Rectangle), and `shape` optionally names its 0..1 Shape parameter;
    /// without one the drawn shape is zero.
    OscillatorScope {
        wave: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        shape: Option<String>,
    },
    /// Host-drawn response graph of a state-variable filter. `mode` names the choice parameter
    /// whose four options are low-pass, high-pass, band-pass and notch (in that order); `cutoff`
    /// names its positive frequency parameter and `resonance` optionally names its 0..1.3
    /// resonance parameter. The host draws the selected mode's slope over 20 Hz to 20 kHz.
    FilterScope {
        mode: String,
        cutoff: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        resonance: Option<String>,
    },
    /// Host-drawn live preview of a summed oscillator mix. Each source's wave, shape or pulse
    /// width, level and optional enabled, octave, fixed octave offset and detune controls follow
    /// existing parameters; the host draws two cycles of the first source and clamps the sum to
    /// the scope's amplitude.
    OscillatorMixScope {
        sources: Vec<OscillatorMixSource>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        noise: Option<NoiseMixSource>,
    },
    /// Host-drawn live preview of a modulation waveform. `shape` names a choice parameter using
    /// the shared modulation shapes (eight or nine choices), `amount` optionally names a 0..1
    /// amount parameter that scales the drawn amplitude, and `enabled` optionally names a 0..1
    /// toggle that flattens the plot when off.
    ModulationScope {
        shape: String,
        #[serde(default)]
        amount: Option<String>,
        #[serde(default)]
        enabled: Option<String>,
    },
    /// Host-drawn, draggable preview of the cycling envelope's Tilt and Hold. `tilt` and `hold`
    /// name 0..1 parameters; horizontal pointer position sets Tilt and vertical position sets
    /// Hold in one undo gesture.
    CyclingScope {
        tilt: String,
        hold: String,
    },
    /// Non-interactive, theme-aware section caption.
    Label {
        label: String,
    },
    /// Passive, theme-aware section background and optional heading.
    Panel {
        #[serde(default)]
        label: String,
    },
    /// Non-interactive vertical section divider.
    Separator,
    Disclosure {
        label: String,
    },
    Menu,
    /// Menu entries map display labels to explicit integer parameter values.
    ValueMenu {
        choices: Vec<(u16, String)>,
    },
    WaveformMenu,
    /// Theme-aware oscillator preview; X binds its rate, shape names its waveform parameter.
    WaveformPreview {
        shape: String,
    },
    FilterBand {
        min_hz: f32,
        max_hz: f32,
    },
    /// A drawing that takes no input (a display, a curve): its own drawings, no binding.
    Graphic {
        drawing: Vec<Draw>,
    },
    /// A line across the control that moves with its binding and is dragged directly: an X binding
    /// gives a vertical line moved sideways, a Y binding a horizontal one moved up and down. The
    /// value maps to the control's bounds as `position` does, the other way along an axis whose
    /// binding has a negative `drag_scale`. `span` limits the line (and where it is grabbed)
    /// across the other axis, in canvas units; the whole bounds without it. `offset` moves the
    /// bounds along its travel (sideways with an X binding), in canvas units, for a value that
    /// starts where another ends. With both bindings it is a point: a dot at both values, dragged
    /// on both axes as one undo step. `dot` draws a one-axis handle the same way, in the middle
    /// of its line. `relative` moves the value by how far the pointer moves, a full bounds for
    /// its whole range, rather than to where the pointer is: for a handle whose `offset` follows
    /// its own value (a dot that stays on a curve it bends), which would otherwise run away.
    /// `hollow` draws its dot smaller, as a ring, for a handle that shapes something rather than
    /// placing it.
    Handle {
        color: [u8; 4],
        #[serde(default)]
        span: Option<[crate::ui::UiValue; 2]>,
        #[serde(default)]
        offset: Option<crate::ui::UiValue>,
        #[serde(default)]
        dot: bool,
        #[serde(default)]
        relative: bool,
        #[serde(default)]
        hollow: bool,
    },
    /// The device's on/off as a control in its own body: the header's square, bigger,
    /// running `device.setEnabled`. The host reads the state and draws it; it has no
    /// parameter of its own.
    DeviceSwitch,
    /// A file-backing device's pack row or file row: one piece per control, so its bounds,
    /// accessible name and popup bounds belong to one dropdown or stepper. `part` places it;
    /// `what` names the device's file ("model", "cab") whose folders' lists the host feeds.
    DeviceFiles {
        part: FileRowPart,
        what: String,
    },
    /// The one-line note a file-backing device's panel shows under the controls when its
    /// file does not run (the fault, or that the file moved); nothing when it does.
    DeviceNote,
    /// Host-drawn ribbons of very fine dots that show sound as light: they flow at rest, swell
    /// and raise a ribbon per further mode with the modes' energies, and throw a shell of sparks
    /// out of the center at a strike (docs/spec/sdk-custom-ui.md › Reusable functional widgets).
    /// Every field but the colors is a value expression read each frame; it has no binding.
    Strands {
        /// 1 to 6 energies, 0 to 1. The first carries the ribbons that always flow.
        modes: Vec<crate::ui::UiValue>,
        /// Seconds since the last strike, and its strength, 0 to 1.
        since: crate::ui::UiValue,
        velocity: crate::ui::UiValue,
        /// 0 to 1: how far the ribbons spread, how wide they are and how fast they flow.
        height: crate::ui::UiValue,
        thickness: crate::ui::UiValue,
        speed: crate::ui::UiValue,
        /// 0 to 1: how strongly they show.
        presence: crate::ui::UiValue,
        /// A dot facing the light, in between, turned away, and one fibre in seven.
        #[serde(default = "strand_light")]
        light: [u8; 4],
        #[serde(default = "strand_mid")]
        mid: [u8; 4],
        #[serde(default = "strand_shadow")]
        shadow: [u8; 4],
        #[serde(default = "strand_thread")]
        thread: [u8; 4],
    },
    /// Host-drawn response display of the eight-band EQ: the grid, the curve of each band
    /// group in use and a draggable dot per band, with the selected band's Frequency, Gain
    /// and Q strips, the bands' type menus and numbered selectors, and the Edit switch beside
    /// them. The host finds the band parameters by their ids (`a1Frequency` … `b8Q`); which
    /// band is selected is panel state, never a parameter (docs/spec/eq.md › The panel).
    EqCurve,
    /// Host-drawn display of the built-in Compressor, in three views a row of tabs picks: the
    /// transfer curve with the detector's level on it, the activity history (the level the
    /// detector reads and the gain reduction scrolling by) and the meters alone; the input,
    /// gain-reduction and output meters beside each, and the threshold dragged on the curve
    /// or the input meter. Which view shows is panel state, never a parameter. The host finds
    /// the parameters by their ids (`threshold`, `ratio`, `knee`, `output`, `mix`;
    /// docs/spec/compressor.md › The panel) and reads the device's readouts.
    CompressorDisplay,
    /// Host-drawn display of the built-in LFO: its scrolling output history from the watched
    /// device's scope ring, with the offset-shifted baseline and live output readout (`#r0`).
    /// Only the built-in LFO's parameter set may place it.
    LfoScope {
        wave: String,
        amount: String,
        offset: String,
    },
    /// Host-drawn LFO mapping slots: eight slots with their targets, map and unmap actions, and
    /// range controls. Only the built-in LFO's parameter set may place it.
    LfoMappings,
}

/// One oscillator in a [`Widget::OscillatorMixScope`] preview.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OscillatorMixSource {
    /// Choice parameter whose option labels name oscillator waves.
    pub wave: String,
    /// Optional 0..1 Shape parameter; without one the drawn shape is zero.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shape: Option<String>,
    /// Optional 0..1 pulse-width parameter used directly as the duty cycle of a Pulse wave
    /// instead of `shape`, clamped to 5%..95%; ignored by other waves.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pulse_width: Option<String>,
    /// Level parameter in decibels.
    pub gain: String,
    /// Optional 0..1 toggle that mutes the source when off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<String>,
    /// Optional integer octave parameter.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub octave: Option<String>,
    /// Optional fixed octave offset added to the source's pitch, in octaves.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub octave_offset: Option<f64>,
    /// Optional detune parameter in semitones.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detune: Option<String>,
    /// Optional detune parameter in cents.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detune_cents: Option<String>,
}

/// The white-noise source in a [`Widget::OscillatorMixScope`] preview.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NoiseMixSource {
    /// Level parameter in decibels.
    pub gain: String,
    /// Optional 0..1 toggle that mutes the noise when off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<String>,
}

/// What a [`Widget::DeviceFiles`] control places: the pack row's or file row's dropdown on
/// its own control, or one of the row's steppers, so its bounds and accessible name belong
/// to one button or dropdown. The dropdown and its steppers talk to the same current pack
/// and file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileRowPart {
    /// The pack row's dropdown: the device file's pack, the folder's packs under it.
    Pack,
    /// The pack row's previous pack stepper.
    PreviousPack,
    /// The pack row's next pack stepper.
    NextPack,
    /// The file row's dropdown: the file's own name, the current pack's files under it.
    File,
    /// The file row's previous file stepper.
    PreviousFile,
    /// The file row's next file stepper.
    NextFile,
}
impl CustomControl {
    /// Legacy custom drawings and typed widgets share the host's interaction path.
    pub fn drawings(&self) -> std::borrow::Cow<'_, [Draw]> {
        match &self.widget {
            Some(widget) => std::borrow::Cow::Owned(widget.drawings(self)),
            None => std::borrow::Cow::Borrowed(&self.drawing),
        }
    }

    /// Resolve built-in widget colors against the host's active theme.
    pub fn drawings_with_palette(&self, palette: &WidgetPalette) -> std::borrow::Cow<'_, [Draw]> {
        if self.widget.is_none() {
            return std::borrow::Cow::Borrowed(&self.drawing);
        }
        let mut drawings = self.drawings().into_owned();
        for draw in &mut drawings {
            resolve_widget_draw(draw, palette);
        }
        std::borrow::Cow::Owned(drawings)
    }
}

fn resolve_widget_draw(draw: &mut Draw, palette: &WidgetPalette) {
    let resolve = |color: &mut [u8; 4]| {
        *color = match *color {
            [236, 232, 225, 255] => palette.text,
            [37, 36, 33, 255] => palette.panel,
            [46, 45, 42, 255] => palette.control,
            [56, 55, 51, 255] => palette.border,
            [92, 92, 88, 255] | [112, 112, 112, 255] => palette.border,
            [30, 30, 30, 255] => palette.control,
            [166, 163, 255, 255] => palette.accent,
            [29, 28, 26, 255] => palette.accent_text,
            color => color,
        };
    };
    match draw {
        Draw::Rect { color, .. }
        | Draw::Circle { color, .. }
        | Draw::Text { color, .. }
        | Draw::Value { color, .. } => resolve(color),
        Draw::Line { color, .. } | Draw::Arc { color, .. } | Draw::Plot { color, .. } => resolve(color),
        Draw::Path { color, fill, .. } => {
            resolve(color);
            if let Some(fill) = fill {
                resolve(fill);
            }
        }
        Draw::Gradient { colors, .. } => colors.iter_mut().for_each(resolve),
        Draw::Image { tint, .. } => resolve(tint),
    }
}
impl Widget {
    fn drawings(&self, control: &CustomControl) -> Vec<Draw> {
        let mut ui = DeviceUi::default();
        let [_, _, w, height] = control.bounds;
        if let Self::Label { label } = self {
            let mut caption = text(0., 0., label, TEXT, false);
            if let Draw::Text { size, .. } = &mut caption {
                *size = 11.;
            }
            return vec![caption];
        }
        if let Self::Panel { label } = self {
            let mut drawing = vec![
                rect(0., 0., w.into(), height, RIM),
                rect(1., 1., (w - 2.).into(), height - 2., if label.is_empty() { DARK } else { [46, 45, 42, 255] }),
            ];
            if !label.is_empty() {
                let mut heading = text(4., 2., label, TEXT, false);
                if let Draw::Text { size, .. } = &mut heading {
                    *size = 9.;
                }
                drawing.push(heading);
            }
            return drawing;
        }
        if matches!(self, Self::Separator) {
            return vec![Draw::Line {
                from: [(w / 2.).into(), 0.0.into()],
                to: [(w / 2.).into(), height.into()],
                color: RIM,
                width: 1.,
            }];
        }
        if let Self::Graphic { drawing } = self {
            return drawing.clone();
        }
        if let (Self::Button { label, .. }, UiGesture::Preset(_) | UiGesture::Randomize | UiGesture::Expand(_)) =
            (self, control.gesture)
        {
            // A quick preset's button has no parameter of its own: a plain face and its name.
            return vec![rect(0., 0., w.into(), height, [46, 45, 42, 255]), text(w / 2., 0., label, TEXT, true)];
        }
        let Some(binding) = control.x.as_ref().or(control.y.as_ref()) else {
            return vec![];
        };
        let id = binding.parameter.as_str();
        match self {
            Self::Button { label, off_label, indicator } => {
                let value = if let UiGesture::Set(v) | UiGesture::Tab(v) = control.gesture { Some(v) } else { None };
                button(&mut ui, id, value, label, [0., 0., w, height]);
                if let Some(c) = ui.controls.last_mut() {
                    if *indicator {
                        c.drawing = vec![
                            rect(0., 1., 8.0.into(), 8., [92, 92, 88, 255]),
                            rect(0., 1., UiValue::normalized(id, false) * 8.0.into(), 8., ACCENT),
                            text(11., 0., label, TEXT, false),
                        ];
                    } else if let Some(off) = off_label {
                        let active = UiValue::normalized(id, false);
                        c.drawing = vec![
                            rect(0., 0., w.into(), height, DARK),
                            rect(0., 0., active.clone() * w.into(), height, ACCENT),
                            conditional_text(w / 2., 0., off, TEXT, UiValue::from(1.) + active.clone() * (-1.).into()),
                            conditional_text(w / 2., 0., label, INK, active),
                        ];
                    }
                }
            }
            Self::Number { decimals, format, color, center, bordered, prefix, suffix } => {
                number(&mut ui, id, [0., 0., w, height], *decimals, binding.logarithmic, *color, *center);
                if let Some(c) = ui.controls.last_mut() {
                    if let Some(Draw::Text { format: f, text, size, .. }) = c.drawing.first_mut() {
                        *f = *format;
                        *text = prefix.clone();
                        if *bordered {
                            *size = 9.;
                        }
                    }
                    if *bordered {
                        c.drawing.insert(0, rect(0., 0., w.into(), height, RIM));
                        c.drawing.insert(1, rect(1., 1., (w - 2.).into(), height - 2., [46, 45, 42, 255]));
                    }
                    if !suffix.is_empty() {
                        c.drawing.push(text(20., 0., suffix, *color, false));
                    }
                }
            }
            Self::Label { .. } | Self::Panel { .. } | Self::Separator | Self::Handle { .. } | Self::Graphic { .. } => {
                return vec![];
            }
            Self::Stepper { decimals } => {
                let mut value = readout(id, 3., (height - 10.) / 2., *decimals, ACCENT, false);
                if let Draw::Text { size, .. } = &mut value {
                    *size = 9.;
                }
                let mut out =
                    vec![rect(0., 0., w.into(), height, RIM), rect(1., 1., (w - 2.).into(), height - 2., DARK), value];
                for (cy, sign) in [(height * 0.28, -1.), (height * 0.72, 1.)] {
                    out.push(Draw::Path {
                        points: vec![
                            [(w - 9.).into(), (cy - sign * 1.5).into()],
                            [(w - 6.).into(), (cy + sign * 1.5).into()],
                            [(w - 3.).into(), (cy - sign * 1.5).into()],
                        ],
                        color: TEXT,
                        width: 0.8,
                        closed: false,
                        fill: None,
                    });
                }
                return out;
            }
            Self::Dial { label, decimals, format, image, readout: shown } => {
                let label_height = if label.is_empty() { 0. } else { 24. };
                let room = ((height - label_height - 18.) / 2.).min(w / 2. - 2.).max(1.);
                // The rim's width grows with the dial (3 up to a radius of 18), and the dark ring
                // inside the arc is as wide as the arc, so a big dial keeps its proportions; the
                // arc's outer edge stays where it was, two units past the room.
                let rim = (room / 6.).max(3.);
                let r = (room + 2. - rim / 2.).max(1.);
                let cx = w / 2.;
                let cy = label_height + (height - label_height - 18.) / 2.;
                let angle = UiValue::from(2.35) + UiValue::normalized(id, binding.logarithmic) * 4.7.into();
                let mut caption =
                    text(cx, if label.contains('\n') { 0. } else { label_height / 4. }, label, TEXT, true);
                if let Draw::Text { size, .. } = &mut caption {
                    *size = 9.;
                }
                let mut value = match shown {
                    Some(DialReadout { value, prefix, suffix }) => Draw::Value {
                        align: TextAlign::Center,
                        position: [cx.into(), (height - 16.).into()],
                        value: value.clone(),
                        prefix: prefix.clone(),
                        suffix: suffix.clone(),
                        color: TEXT,
                        size: 10.,
                        decimals: *decimals,
                    },
                    None => readout(id, cx, height - 16., *decimals, TEXT, true),
                };
                if let Draw::Text { format: f, .. } = &mut value {
                    *f = *format;
                }
                if let Some(image) = image {
                    // The device's own face: the track and the value's arc around it in the
                    // theme's colors, the image inside, the pointer over it.
                    let face = (r - 3.).max(1.);
                    let mut out = Vec::with_capacity(6);
                    if !label.is_empty() {
                        out.push(caption);
                    }
                    out.extend([
                        Draw::Arc {
                            center: [cx.into(), cy.into()],
                            radius: (r - 1.).max(0.).into(),
                            start: 2.35.into(),
                            end: 7.05.into(),
                            color: RIM,
                            width: 2.,
                        },
                        Draw::Arc {
                            center: [cx.into(), cy.into()],
                            radius: (r - 1.).max(0.).into(),
                            start: 2.35.into(),
                            end: angle.clone(),
                            color: ACCENT,
                            width: 2.,
                        },
                        Draw::image(image.clone(), [cx - face, cy - face, face * 2., face * 2.]),
                        Draw::Line {
                            from: [
                                UiValue::from(cx) + angle.clone().cos() * (face * 0.3).into(),
                                UiValue::from(cy) + angle.clone().sin() * (face * 0.3).into(),
                            ],
                            to: [
                                UiValue::from(cx) + angle.clone().cos() * (face * 0.62).into(),
                                UiValue::from(cy) + angle.sin() * (face * 0.62).into(),
                            ],
                            color: TEXT,
                            width: if r > 20. { 2. } else { 1.5 },
                        },
                        value,
                    ]);
                    return out;
                }
                return vec![
                    caption,
                    Draw::Arc {
                        center: [cx.into(), cy.into()],
                        radius: r.into(),
                        start: 2.35.into(),
                        end: 7.05.into(),
                        color: RIM,
                        width: rim,
                    },
                    Draw::Circle { center: [cx.into(), cy.into()], radius: (r - rim / 2.).max(0.).into(), color: DARK },
                    Draw::Circle {
                        center: [cx.into(), cy.into()],
                        radius: (r - rim * 1.5).max(0.).into(),
                        color: [46, 45, 42, 255],
                    },
                    Draw::Line {
                        from: [
                            UiValue::from(cx) + angle.clone().cos() * (r * 0.25).into(),
                            UiValue::from(cy) + angle.clone().sin() * (r * 0.25).into(),
                        ],
                        to: [
                            UiValue::from(cx) + angle.clone().cos() * (r * 0.72).into(),
                            UiValue::from(cy) + angle.sin() * (r * 0.72).into(),
                        ],
                        color: ACCENT,
                        width: if r > 20. { 2. } else { 1.5 },
                    },
                    value,
                ];
            }
            Self::SampleWaveform
            | Self::SampleRecording
            | Self::SampleAnalysis
            | Self::SampleFile
            | Self::Envelope { .. }
            | Self::OscillatorScope { .. }
            | Self::OscillatorMixScope { .. }
            | Self::ModulationScope { .. }
            | Self::CyclingScope { .. }
            | Self::FilterScope { .. }
            | Self::EqCurve
            | Self::CompressorDisplay
            | Self::LfoScope { .. }
            | Self::LfoMappings => {}
            // Host-rendered: the host draws them from its own state.
            Self::DeviceSwitch | Self::DeviceFiles { .. } | Self::DeviceNote | Self::Strands { .. } => {}
            Self::Knob { label } => {
                let label_height = if label.is_empty() { 0. } else { 12. };
                knob(&mut ui, id, label, [0., label_height, w, height - label_height], binding.logarithmic);
            }
            Self::Disclosure { label } => {
                let mut disclosure = vec![text(9., 0., label, TEXT, false)];
                for (value, points) in [(1, [[1., 3.], [6., 3.], [3.5, 8.]]), (0, [[1., 2.], [1., 9.], [6., 5.5]])] {
                    let hidden = (UiValue::from(1.) + equal(id, value) * (-1.).into()) * 4096.0.into();
                    disclosure.push(Draw::Path {
                        points: points
                            .into_iter()
                            .map(|[x, y]| [UiValue::from(x) + hidden.clone(), y.into()])
                            .collect(),
                        color: TEXT,
                        width: 1.,
                        closed: true,
                        fill: Some(TEXT),
                    });
                }

                return disclosure;
            }
            Self::WaveformPreview { shape } => {
                let points = (0..129)
                    .map(|i| {
                        let t = i as f32 / 128.;
                        let cycles = UiValue::from(t)
                            * (UiValue::from(0.25) + UiValue::normalized(id, binding.logarithmic) * 3.75.into());
                        let wave = UiValue::Expression(Box::new(UiExpression::Wave {
                            shape: UiValue::parameter(shape, false),
                            cycles,
                        }));
                        [UiValue::from(t * w), UiValue::from(height / 2. - 1.) + wave * (-(height / 2. - 3.)).into()]
                    })
                    .collect();
                return vec![Draw::Path { points, color: ACCENT, width: 1.2, closed: false, fill: None }];
            }
            Self::WaveformMenu => {
                let mut wave = vec![rect(0., 0., w.into(), height, [46, 45, 42, 255])];
                for shape in 0..7 {
                    let shift = (UiValue::from(1.) + equal(id, shape) * (-1.).into()) * 4096.0.into();
                    let mut pts = Vec::new();
                    for i in 0..17 {
                        let t = i as f32 / 16.;
                        let y = waveform(shape as usize, f64::from(t) * if shape == 5 { 3. } else { 1. }) as f32;
                        pts.push([UiValue::from(4. + t * (w - 22.)) + shift.clone(), (height / 2. - y * 3.).into()]);
                    }
                    wave.push(Draw::Path { points: pts, color: ACCENT, width: 1., closed: false, fill: None });
                }
                wave.push(Draw::Path {
                    points: vec![
                        [(w - 13.).into(), (height / 2. - 2.).into()],
                        [(w - 10.).into(), (height / 2. + 1.).into()],
                        [(w - 7.).into(), (height / 2. - 2.).into()],
                    ],
                    color: ACCENT,
                    width: 1.,
                    closed: false,
                    fill: None,
                });

                return wave;
            }
            Self::ValueMenu { choices } => {
                let mut drawings = vec![
                    rect(0., 0., w.into(), height, RIM),
                    rect(1., 1., (w - 2.).into(), height - 2., [46, 45, 42, 255]),
                ];
                drawings.extend(choices.iter().map(|(value, label)| {
                    conditional_text((w - 16.) / 2., (height - 10.) / 2., label, ACCENT, equal(id, *value))
                }));
                drawings.push(Draw::Path {
                    points: vec![
                        [(w - 12.).into(), (height / 2. - 2.).into()],
                        [(w - 8.).into(), (height / 2. + 1.).into()],
                        [(w - 4.).into(), (height / 2. - 2.).into()],
                    ],
                    color: ACCENT,
                    width: 1.,
                    closed: false,
                    fill: None,
                });
                return drawings;
            }
            Self::Menu => {
                let mut label = readout(id, 4., (height - 10.) / 2., 0, ACCENT, false);
                if let Draw::Text { format, .. } = &mut label {
                    *format = TextFormat::Choice;
                }
                return vec![
                    rect(0., 0., w.into(), height, RIM),
                    rect(1., 1., (w - 2.).into(), height - 2., [46, 45, 42, 255]),
                    label,
                    Draw::Path {
                        points: vec![
                            [(w - 12.).into(), (height / 2. - 2.).into()],
                            [(w - 8.).into(), (height / 2. + 1.).into()],
                            [(w - 4.).into(), (height / 2. - 2.).into()],
                        ],
                        color: ACCENT,
                        width: 1.,
                        closed: false,
                        fill: None,
                    },
                ];
            }
            Self::FilterBand { min_hz, max_hz } => {
                let (Some(x), Some(y)) = (&control.x, &control.y) else {
                    return vec![];
                };
                let mut drawing = vec![rect(0., 0., w.into(), height, DARK)];
                for i in 1..28 {
                    let x = i as f32 * w / 28.;
                    drawing.push(Draw::Line {
                        from: [x.into(), 0.0.into()],
                        to: [x.into(), height.into()],
                        color: [56, 55, 51, 255],
                        width: 0.5,
                    });
                }
                for i in 1..6 {
                    let y = i as f32 * height / 6.;
                    drawing.push(Draw::Line {
                        from: [0.0.into(), y.into()],
                        to: [w.into(), y.into()],
                        color: [56, 55, 51, 255],
                        width: 0.5,
                    });
                }
                let cx = UiValue::normalized(&x.parameter, true) * w.into();
                let center_log = UiValue::parameter(&x.parameter, false).ln();
                let half_width = UiValue::parameter(&y.parameter, false) * (std::f32::consts::LN_2 * 0.5).into();
                let low_log = center_log.clone() + half_width.clone() * (-1.).into();
                let high_log_inverse = center_log * (-1.).into() + half_width * (-1.).into();
                let mut points = Vec::new();
                for i in 0..129 {
                    let t = i as f32 / 128.;
                    let log_f = min_hz.ln() + t * (max_hz / min_hz).ln();
                    let highpass_loss =
                        (UiValue::from(1.) + ((low_log.clone() + (-log_f).into()) * 4.0.into()).exp()).ln();
                    let lowpass_loss =
                        (UiValue::from(1.) + ((high_log_inverse.clone() + log_f.into()) * 4.0.into()).exp()).ln();
                    let y = UiValue::from(height * 30. / 118.)
                        + (highpass_loss + lowpass_loss)
                            * ((height * 88. / 118.) / (1.8 * std::f32::consts::LN_10)).into();
                    points.push([(t * w).into(), y]);
                }
                drawing.push(Draw::Path { points, color: ACCENT, width: 1.2, closed: false, fill: None });
                let cy = UiValue::from(height) + UiValue::normalized(&y.parameter, false) * (-height).into();
                drawing.push(Draw::Circle { center: [cx.clone(), cy.clone()], radius: 4.6.into(), color: ACCENT });
                drawing.push(Draw::Circle { center: [cx, cy], radius: 3.0.into(), color: DARK });

                return drawing;
            }
        }
        let mut drawings = ui.controls.pop().map_or_else(Vec::new, |c| c.drawing);
        if matches!(self, Self::Button { .. } | Self::Number { .. }) {
            for draw in &mut drawings {
                if let Draw::Text { position, .. } = draw {
                    position[1] = position[1].clone() + ((height - 10.) / 2.).into();
                }
            }
        }
        drawings
    }
}

#[cfg(test)]
#[path = "widgets_tests.rs"]
mod tests;
