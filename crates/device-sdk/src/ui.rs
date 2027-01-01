// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Data-only drawing programs, image resources and input bindings for custom panels.
use crate::{DeviceSdkError, Parameter};
mod author;
mod widgets;
pub use author::ControlGroup;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, io::Cursor, path::Path};
pub use widgets::{DialReadout, FileRowPart, NoiseMixSource, OscillatorMixSource, Widget};

pub const MAX_ASSET_BYTES: usize = 512 * 1024;
pub const MAX_ASSETS_BYTES: usize = 1024 * 1024;
pub const MAX_IMAGE_PIXELS: u64 = 1_000_000;
pub const MAX_DRAW_COMMANDS: usize = 1024;

/// What a canvas may hold. A `.sd` file comes from anywhere and keeps to [`Limits::SD`]; a built-in
/// device's layout ships with Suhina and may be larger, with one control per operator's partial.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Limits {
    pub controls: usize,
    pub hidden: usize,
    pub draws: usize,
    pub expressions: usize,
    pub local_pages: bool,
    /// Host-drawn built-in panels (the EQ, Compressor and LFO displays) are valid only for their
    /// built-in layouts, never for a graph file that happens to declare the same parameter ids.
    pub host_widgets: bool,
}

impl Limits {
    pub const SD: Self = Self {
        controls: 128,
        hidden: 128,
        draws: MAX_DRAW_COMMANDS,
        expressions: 32_768,
        local_pages: false,
        host_widgets: false,
    };
    pub const BUILT_IN: Self = Self {
        controls: 2_048,
        hidden: 2_048,
        draws: 32_768,
        expressions: 2_000_000,
        local_pages: true,
        host_widgets: true,
    };
}
type Color = [u8; 4];
fn white() -> Color {
    [255; 4]
}
fn one() -> f32 {
    1.0
}
fn uv_default() -> [f32; 4] {
    [0.0, 0.0, 1.0, 1.0]
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DeviceUi {
    /// Canvas width and height in logical pixels; defaults to 640 × 240.
    pub size: [f32; 2],
    /// Preferred scrollable body width and height; None preserves automatic host sizing.
    pub viewport_size: Option<[f32; 2]>,
    pub background: Color,
    pub assets: Vec<ImageAsset>,
    pub layers: Vec<Draw>,
    pub controls: Vec<CustomControl>,
    pub hidden_parameters: Vec<String>,
    /// An expanded canvas only: open as a strip over the device row, scaled to the strip's width,
    /// rather than over the whole main area at its own size.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub strip: bool,
    /// Whether a button that is on fills with the accent (`true`) or the control's active color.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub accent_on: bool,
    /// While this is above zero the host keeps drawing the canvas, about 30 frames a second, for
    /// a drawing that moves with `#time` ([`TIME_ID`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub animate_when: Option<UiValue>,
    /// Quick presets its `preset` buttons apply.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub presets: Vec<UiPreset>,
    /// The panel's own style sheet (version 6): presentation only, applied above the
    /// application theme and below the user's overrides, and only inside this panel. `#id`
    /// selects a control by its id. Parts it leaves out keep the application's theme.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub style: Option<String>,
}

/// Longest panel style sheet, in bytes.
pub const MAX_STYLE_BYTES: usize = 64 * 1024;

/// Host theme colors used to resolve the SDK's built-in widget drawings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WidgetPalette {
    pub text: [u8; 4],
    pub panel: [u8; 4],
    pub control: [u8; 4],
    pub border: [u8; 4],
    pub accent: [u8; 4],
    pub accent_text: [u8; 4],
}
impl Default for WidgetPalette {
    fn default() -> Self {
        Self {
            text: [236, 232, 225, 255],
            panel: [37, 36, 33, 255],
            control: [46, 45, 42, 255],
            border: [56, 55, 51, 255],
            accent: [166, 163, 255, 255],
            accent_text: [29, 28, 26, 255],
        }
    }
}
impl Default for DeviceUi {
    fn default() -> Self {
        Self {
            size: [640.0, 240.0],
            viewport_size: None,
            background: [37, 36, 33, 255],
            assets: Vec::new(),
            layers: Vec::new(),
            controls: Vec::new(),
            hidden_parameters: Vec::new(),
            strip: false,
            accent_on: false,
            animate_when: None,
            presets: Vec::new(),
            style: None,
        }
    }
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImageAsset {
    pub id: String,
    pub data: String,
}
type AssetReader = image::ImageReader<Cursor<Vec<u8>>>;

impl ImageAsset {
    /// Authoring helper: embeds a PNG/JPEG rather than retaining its file path.
    pub fn from_file(id: impl Into<String>, path: &Path) -> Result<Self, DeviceSdkError> {
        use std::io::Read;
        let file = std::fs::File::open(path).map_err(|e| DeviceSdkError(format!("image {}: {e}", path.display())))?;
        let mut bytes = Vec::new();
        file.take((MAX_ASSET_BYTES + 1) as u64).read_to_end(&mut bytes).map_err(|e| DeviceSdkError(e.to_string()))?;
        Self::from_bytes(id, &bytes)
    }
    pub fn from_bytes(id: impl Into<String>, bytes: &[u8]) -> Result<Self, DeviceSdkError> {
        if bytes.len() > MAX_ASSET_BYTES {
            return Err(DeviceSdkError("image exceeds 512 KiB".into()));
        }
        let asset = Self { id: id.into(), data: STANDARD.encode(bytes) };
        asset.dimensions()?;
        Ok(asset)
    }
    /// A reader of the image, and how many bytes the image has.
    fn reader(&self) -> Result<(AssetReader, usize), DeviceSdkError> {
        if self.data.len() > MAX_ASSET_BYTES.div_ceil(3) * 4 {
            return Err(DeviceSdkError(format!("image {:?} exceeds 512 KiB", self.id)));
        }
        let bytes = STANDARD.decode(&self.data).map_err(|e| DeviceSdkError(format!("image {:?}: {e}", self.id)))?;
        if bytes.len() > MAX_ASSET_BYTES {
            return Err(DeviceSdkError("decoded asset bytes exceed 512 KiB".into()));
        }
        let size = bytes.len();
        let mut reader = image::ImageReader::new(Cursor::new(bytes))
            .with_guessed_format()
            .map_err(|e| DeviceSdkError(e.to_string()))?;
        if !matches!(reader.format(), Some(image::ImageFormat::Png | image::ImageFormat::Jpeg)) {
            return Err(DeviceSdkError("UI images must be PNG or JPEG".into()));
        }
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(4096);
        limits.max_image_height = Some(4096);
        limits.max_alloc = Some(16 * 1024 * 1024);
        reader.limits(limits);
        Ok((reader, size))
    }
    pub fn dimensions(&self) -> Result<[u32; 2], DeviceSdkError> {
        self.measure().map(|(dimensions, _)| dimensions)
    }
    /// The image's width and height, and how many bytes it has.
    fn measure(&self) -> Result<([u32; 2], usize), DeviceSdkError> {
        let (reader, size) = self.reader()?;
        let (w, h) = reader.into_dimensions().map_err(|e| DeviceSdkError(format!("image {:?}: {e}", self.id)))?;
        if w == 0 || h == 0 || w > 4096 || h > 4096 || u64::from(w) * u64::from(h) > MAX_IMAGE_PIXELS {
            return Err(DeviceSdkError(format!("image {:?} exceeds dimension/pixel limits", self.id)));
        }
        Ok(([w, h], size))
    }
    /// Decode with limits off the audio thread; callers cache these pixels/textures.
    pub fn decode_rgba(&self) -> Result<(Vec<u8>, [usize; 2]), DeviceSdkError> {
        let [w, h] = self.dimensions()?;
        let rgba =
            self.reader()?.0.decode().map_err(|e| DeviceSdkError(format!("image {:?}: {e}", self.id)))?.to_rgba8();
        Ok((rgba.into_raw(), [w as usize, h as usize]))
    }
}

/// Shared oscillator preview for waveform menus and drawing expressions.
pub fn waveform(shape: usize, cycles: f64) -> f64 {
    if let Some(shape) = suhina_dsp::lfo::Shape::ALL.get(shape) {
        suhina_dsp::lfo::wave(*shape, cycles)
    } else {
        (cycles * 8.).sin() * 0.6 + (cycles * 3.).cos() * 0.4
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum UiValue {
    Number(f32),
    Expression(Box<UiExpression>),
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum UiExpression {
    Parameter {
        parameter: String,
        #[serde(default)]
        normalized: bool,
        #[serde(default)]
        logarithmic: bool,
    },
    Add {
        a: UiValue,
        b: UiValue,
    },
    Multiply {
        a: UiValue,
        b: UiValue,
    },
    Equal {
        a: UiValue,
        b: UiValue,
    },
    /// The device's live value at `index` (`Device::readouts`), 0 while it hands none.
    Readout {
        index: u8,
    },
    /// The smaller of the two.
    Min {
        a: UiValue,
        b: UiValue,
    },
    /// The larger of the two.
    Max {
        a: UiValue,
        b: UiValue,
    },
    Exp {
        value: UiValue,
    },
    Log {
        value: UiValue,
    },
    Sin {
        value: UiValue,
    },
    Cos {
        value: UiValue,
    },
    Wave {
        shape: UiValue,
        cycles: UiValue,
    },
}
impl From<f32> for UiValue {
    fn from(value: f32) -> Self {
        Self::Number(value)
    }
}
impl UiValue {
    pub fn parameter(id: impl Into<String>, normalized: bool) -> Self {
        Self::Expression(Box::new(UiExpression::Parameter { parameter: id.into(), normalized, logarithmic: false }))
    }
    pub fn normalized(id: impl Into<String>, logarithmic: bool) -> Self {
        Self::Expression(Box::new(UiExpression::Parameter { parameter: id.into(), normalized: true, logarithmic }))
    }
    pub fn exp(self) -> Self {
        Self::Expression(Box::new(UiExpression::Exp { value: self }))
    }
    pub fn ln(self) -> Self {
        Self::Expression(Box::new(UiExpression::Log { value: self }))
    }
    pub fn sin(self) -> Self {
        Self::Expression(Box::new(UiExpression::Sin { value: self }))
    }
    pub fn cos(self) -> Self {
        Self::Expression(Box::new(UiExpression::Cos { value: self }))
    }
    pub fn evaluate(&self, parameter: &impl Fn(&str, bool, bool) -> f64) -> f32 {
        self.eval(parameter, 0).clamp(-16384.0, 16384.0) as f32
    }
    /// The value as a number to write rather than a place to draw, so without a coordinate's limit.
    pub fn number(&self, parameter: &impl Fn(&str, bool, bool) -> f64) -> f64 {
        self.eval(parameter, 0)
    }
    fn eval(&self, parameter: &impl Fn(&str, bool, bool) -> f64, depth: usize) -> f64 {
        if depth > 16 {
            return 0.0;
        }
        let v = match self {
            Self::Number(v) => *v as f64,
            Self::Expression(expr) => match expr.as_ref() {
                UiExpression::Parameter { parameter: id, normalized, logarithmic } => {
                    parameter(id, *normalized, *logarithmic)
                }
                UiExpression::Add { a, b } => a.eval(parameter, depth + 1) + b.eval(parameter, depth + 1),
                UiExpression::Multiply { a, b } => a.eval(parameter, depth + 1) * b.eval(parameter, depth + 1),
                UiExpression::Equal { a, b } => {
                    f64::from((a.eval(parameter, depth + 1) - b.eval(parameter, depth + 1)).abs() < 0.0001)
                }
                UiExpression::Readout { index } => {
                    READOUT_IDS.get(usize::from(*index)).map_or(0.0, |id| parameter(id, false, false))
                }
                UiExpression::Min { a, b } => a.eval(parameter, depth + 1).min(b.eval(parameter, depth + 1)),
                UiExpression::Max { a, b } => a.eval(parameter, depth + 1).max(b.eval(parameter, depth + 1)),
                UiExpression::Exp { value } => value.eval(parameter, depth + 1).exp(),
                UiExpression::Log { value } => value.eval(parameter, depth + 1).ln(),
                UiExpression::Sin { value } => value.eval(parameter, depth + 1).sin(),
                UiExpression::Cos { value } => value.eval(parameter, depth + 1).cos(),
                UiExpression::Wave { shape, cycles } => {
                    waveform(shape.eval(parameter, depth + 1) as usize, cycles.eval(parameter, depth + 1))
                }
            },
        };
        if v.is_finite() { v.clamp(-1e12, 1e12) } else { 0.0 }
    }
}
impl std::ops::Add for UiValue {
    type Output = Self;
    fn add(self, rhs: Self) -> Self {
        Self::Expression(Box::new(UiExpression::Add { a: self, b: rhs }))
    }
}
impl std::ops::Mul for UiValue {
    type Output = Self;
    fn mul(self, rhs: Self) -> Self {
        Self::Expression(Box::new(UiExpression::Multiply { a: self, b: rhs }))
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImageFit {
    #[default]
    Stretch,
    Contain,
    Cover,
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextAlign {
    #[default]
    Left,
    Center,
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextFormat {
    Choice,
    #[default]
    Number,
    Frequency,
    Tempo,
    Seconds,
    Percent,
    Decibels,
    Balance,
    /// A MIDI key shown as its note name (60 is C3), as the host names keys elsewhere.
    Key,
    /// A ratio, written `n:1` (a compressor's ratio).
    Ratio,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Draw {
    Rect {
        rect: [UiValue; 4],
        color: Color,
        #[serde(default)]
        radius: f32,
    },
    Circle {
        center: [UiValue; 2],
        radius: UiValue,
        color: Color,
    },
    Line {
        from: [UiValue; 2],
        to: [UiValue; 2],
        color: Color,
        #[serde(default = "one")]
        width: f32,
    },
    Path {
        points: Vec<[UiValue; 2]>,
        color: Color,
        #[serde(default = "one")]
        width: f32,
        #[serde(default)]
        closed: bool,
        #[serde(default)]
        fill: Option<Color>,
    },
    Arc {
        center: [UiValue; 2],
        radius: UiValue,
        start: UiValue,
        end: UiValue,
        color: Color,
        #[serde(default = "one")]
        width: f32,
    },
    Text {
        #[serde(default)]
        align: TextAlign,
        #[serde(default)]
        format: TextFormat,
        position: [UiValue; 2],
        text: String,
        color: Color,
        size: f32,
        #[serde(default)]
        parameter: Option<String>,
        #[serde(default)]
        decimals: usize,
    },
    /// A number computed from an expression (a ratio from a slope, a live value), written as
    /// `prefix`, the number with `decimals`, then `suffix`.
    Value {
        #[serde(default)]
        align: TextAlign,
        position: [UiValue; 2],
        value: UiValue,
        #[serde(default)]
        prefix: String,
        #[serde(default)]
        suffix: String,
        color: Color,
        size: f32,
        #[serde(default)]
        decimals: usize,
    },
    Image {
        asset: String,
        rect: [UiValue; 4],
        #[serde(default = "uv_default")]
        uv: [f32; 4],
        #[serde(default = "white")]
        tint: Color,
        #[serde(default)]
        tile_size: Option<[f32; 2]>,
        #[serde(default)]
        fit: ImageFit,
    },
    Gradient {
        rect: [UiValue; 4],
        colors: [Color; 4],
    },
    /// A curve from one expression: `samples` points from `from` to `to` along x, each at the
    /// height `y` gives while the parameter `#x` ([`PLOT_X_ID`]) reads its share of the way, 0 to
    /// 1. A part beyond `top` or `bottom` is not drawn: the line ends at the edge.
    Plot {
        from: UiValue,
        to: UiValue,
        top: UiValue,
        bottom: UiValue,
        samples: u16,
        y: UiValue,
        color: Color,
        #[serde(default = "one")]
        width: f32,
    },
}
impl Draw {
    pub fn rect(rect: [f32; 4], color: Color) -> Self {
        Self::Rect { rect: rect.map(UiValue::from), color, radius: 0.0 }
    }
    pub fn image(asset: impl Into<String>, rect: [f32; 4]) -> Self {
        Self::Image {
            asset: asset.into(),
            rect: rect.map(UiValue::from),
            uv: uv_default(),
            tint: white(),
            tile_size: None,
            fit: ImageFit::Stretch,
        }
    }
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UiGesture {
    #[default]
    Drag,
    Position,
    /// A one-axis slider. Clicking focuses it for typing. Dragging its full length moves
    /// through the range, starting from the current value.
    Slide,
    Toggle,
    Momentary,
    Menu,
    /// Set the X parameter to a literal value, for segmented selectors.
    Set(u16),
    /// Select a tab; selecting the active tab returns to value zero.
    Tab(u16),
    /// Apply the canvas's quick preset at this index: every value it holds, as one undo step.
    Preset(u16),
    /// Run the device's randomizer (`device.randomize`).
    Randomize,
    /// Set the X parameter to a literal value and open the device's expanded panel, for a button
    /// that goes to one of its pages.
    Expand(u16),
    /// One column of a drawing: a press on it and a drag over its neighbours set each one's Y
    /// parameter to the pointer's height, as one undo step, and the X parameter, if it has one, to
    /// this value, as a wave drawn by hand asks for the wave that plays it.
    Draw(u16),
}

/// A quick preset a canvas button applies: parameter values by id. Parameters it leaves out keep
/// their values.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct UiPreset {
    pub name: String,
    pub values: std::collections::BTreeMap<String, f64>,
}

/// The ids a canvas's parameter lookup gets for the device's live values: `#r0` is readout 0.
/// A host hands them in beside the parameters; they are never parameters of a device.
pub const READOUT_IDS: [&str; 35] = [
    "#r0", "#r1", "#r2", "#r3", "#r4", "#r5", "#r6", "#r7", "#r8", "#r9", "#r10", "#r11", "#r12", "#r13", "#r14",
    "#r15", "#r16", "#r17", "#r18", "#r19", "#r20", "#r21", "#r22", "#r23", "#r24", "#r25", "#r26", "#r27", "#r28",
    "#r29", "#r30", "#r31", "#r32", "#r33", "#r34",
];

/// Colors a theme sets by name: a drawing in one of these RGB values (its alpha kept) takes the
/// CSS custom property's color, or the default when the theme sets none. A display's dark ground
/// and a device's series of colors (its bands, its operators, a gain line, a spectrum) follow the
/// theme so.
pub const THEME_TOKENS: [([u8; 3], &str, [u8; 3]); 6] = [
    ([3, 0, 1], "--device-display", [10, 17, 23]),
    ([3, 0, 2], "--device-series-1", [242, 166, 90]),
    ([3, 0, 3], "--device-series-2", [95, 211, 192]),
    ([3, 0, 4], "--device-series-3", [159, 180, 255]),
    ([3, 0, 5], "--device-series-4", [255, 207, 122]),
    ([3, 0, 6], "--device-series-5", [63, 196, 228]),
];

/// The theme's palette by token, for drawings of controls without a widget (which the SDK does not
/// resolve): text, panel, control, border and accent, each `[3, 1, k]` with the drawing's alpha.
pub const THEME_PALETTE_TOKENS: [([u8; 3], &str); 5] =
    [([3, 1, 1], "text"), ([3, 1, 2], "panel"), ([3, 1, 3], "control"), ([3, 1, 4], "border"), ([3, 1, 5], "accent")];

/// The id a canvas reads to know whether its device's expanded panel is open (1) or not (0).
pub const EXPANDED_ID: &str = "#expanded";
/// Built-in layouts' host-owned page selection. Not a device parameter or project edit.
/// Only linear X bindings on Set/Expand buttons may write it; expressions may read it.
pub const PAGE_ID: &str = "#page";
pub const MAX_PAGE: u16 = 15;
/// What a [`Draw::Plot`]'s `y` reads for its share of the way along the curve, 0 to 1.
pub const PLOT_X_ID: &str = "#x";
/// What an expression reads for the host's clock, in seconds, for a drawing that moves by itself.
pub const TIME_ID: &str = "#time";

/// Most quick presets on one canvas.
pub const MAX_UI_PRESETS: usize = 32;
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UiBinding {
    pub parameter: String,
    #[serde(default)]
    pub logarithmic: bool,
    #[serde(default = "one")]
    pub drag_scale: f32,
}
impl UiBinding {
    pub fn new(parameter: impl Into<String>) -> Self {
        Self { parameter: parameter.into(), logarithmic: false, drag_scale: 1. }
    }
}
/// When a control has an effect. While `condition` reads zero or less the control is inactive:
/// the host draws it dimmed and adds `reason` to its tooltip, and it still takes edits, so a value
/// can be prepared before the setting that brings it into play. It changes nothing a parameter
/// holds: presentation only, written in `.sd` version 7.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActiveWhen {
    pub condition: UiValue,
    /// Why the control has no effect while inactive (\"Modal and Hybrid only\"), 1 to 256 bytes.
    pub reason: String,
}
impl ActiveWhen {
    pub fn new(condition: UiValue, reason: impl Into<String>) -> Self {
        Self { condition, reason: reason.into() }
    }
}
/// Longest [`ActiveWhen::reason`], in bytes.
pub const MAX_INACTIVE_REASON: usize = 256;
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CustomControl {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub widget: Option<Widget>,
    #[serde(default)]
    pub visible_when: Option<UiValue>,
    /// Dims the control while it has no effect ([`ActiveWhen`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_when: Option<ActiveWhen>,
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub tooltip: String,
    pub bounds: [f32; 4],
    #[serde(default)]
    pub gesture: UiGesture,
    #[serde(default)]
    pub x: Option<UiBinding>,
    #[serde(default)]
    pub y: Option<UiBinding>,
    #[serde(default)]
    pub drawing: Vec<Draw>,
}

impl DeviceUi {
    pub(crate) fn validate(&self, parameters: &[Parameter]) -> Result<(), DeviceSdkError> {
        self.validate_within(parameters, &Limits::SD)
    }

    pub(crate) fn validate_within(&self, parameters: &[Parameter], limits: &Limits) -> Result<(), DeviceSdkError> {
        let fail = |s: &str| DeviceSdkError(format!("device UI: {s}"));
        if self.viewport_size.is_some_and(|size| size.iter().any(|v| !v.is_finite() || !(24.0..=8192.0).contains(v))) {
            return Err(fail("viewport dimensions exceed limits"));
        }
        if self.size.iter().any(|v| !v.is_finite() || !(24.0..=8192.0).contains(v))
            || self.controls.len() > limits.controls
            || self.assets.len() > 32
            || self.hidden_parameters.len() > limits.hidden
        {
            return Err(fail("canvas dimensions or item count exceed limits"));
        }
        if self.style.as_ref().is_some_and(|style| style.len() > MAX_STYLE_BYTES || style.contains('\0')) {
            return Err(fail("panel style exceeds 64 KiB or contains NUL"));
        }
        // Drawings may also read the device's live values (a text's value, a parameter lookup).
        let readouts = parameters
            .iter()
            .map(|p| p.id.as_str())
            .chain(READOUT_IDS)
            .chain([EXPANDED_ID, PLOT_X_ID, TIME_ID])
            .chain(limits.local_pages.then_some(PAGE_ID))
            .collect::<HashSet<_>>();
        let ids = parameters.iter().map(|p| p.id.as_str()).collect::<HashSet<_>>();
        let mut asset_ids = HashSet::new();
        let mut pixels = 0u64;
        let mut bytes = 0usize;
        for asset in &self.assets {
            if asset.id.is_empty() || asset.id.len() > 128 || !asset_ids.insert(asset.id.as_str()) {
                return Err(fail("image ids must be unique and 1..128 bytes"));
            }
            let ([w, h], size) = asset.measure()?;
            pixels += u64::from(w) * u64::from(h);
            bytes = bytes.checked_add(size).ok_or_else(|| fail("asset size overflow"))?;
            if pixels > 4_000_000 || bytes > MAX_ASSETS_BYTES {
                return Err(fail("combined image assets exceed byte/pixel limits"));
            }
        }
        if self.hidden_parameters.iter().any(|id| !ids.contains(id.as_str())) {
            return Err(fail("hidden row refers to unknown parameter"));
        }
        if self.presets.len() > MAX_UI_PRESETS {
            return Err(fail("more than 32 quick presets"));
        }
        for preset in &self.presets {
            if preset.name.is_empty() || preset.name.len() > 64 || preset.values.len() > 256 {
                return Err(fail("a quick preset needs a name of 1..64 bytes and at most 256 values"));
            }
            for (id, value) in &preset.values {
                let p = parameters
                    .iter()
                    .find(|p| &p.id == id)
                    .ok_or_else(|| fail(&format!("quick preset {:?} sets unknown parameter {id:?}", preset.name)))?;
                if !value.is_finite() || !(p.min..=p.max).contains(value) {
                    return Err(fail(&format!("quick preset {:?} sets {id} outside its range", preset.name)));
                }
            }
        }
        let count = self.controls.iter().try_fold(self.layers.len(), |total, c| {
            total.checked_add(c.drawings().len()).ok_or_else(|| fail("drawing count overflow"))
        })?;
        if count > limits.draws {
            return Err(fail("too many drawing commands"));
        }
        let mut controls = HashSet::new();
        let mut expression_budget = limits.expressions;
        if let Some(animate) = &self.animate_when {
            animate.validate(&readouts, 0, &mut expression_budget)?;
        }
        for c in &self.controls {
            if c.widget.is_some() && !c.drawing.is_empty() {
                return Err(fail("widget and drawing are mutually exclusive"));
            }
            if let Some(widget) = &c.widget {
                if !limits.host_widgets
                    && matches!(
                        widget,
                        Widget::EqCurve | Widget::CompressorDisplay | Widget::LfoScope { .. } | Widget::LfoMappings
                    )
                {
                    return Err(fail("host-drawn widget is only available to its built-in device"));
                }
                let valid = match widget {
                    Widget::Label { .. }
                    | Widget::Panel { .. }
                    | Widget::Separator
                    | Widget::Graphic { .. }
                    | Widget::SampleWaveform
                    | Widget::SampleRecording
                    | Widget::SampleAnalysis
                    | Widget::SampleFile => c.x.is_none() && c.y.is_none(),
                    // The device's body controls that read nothing but host state: the switch
                    // and the file rows and their steppers. The file rows' `what` names the
                    // panel's words ("model", "cab") the host checks as it draws.
                    Widget::DeviceSwitch => c.x.is_none() && c.y.is_none(),
                    Widget::DeviceFiles { what, .. } => {
                        c.x.is_none() && c.y.is_none() && !what.is_empty() && what.len() <= 32
                    }
                    Widget::DeviceNote => c.x.is_none() && c.y.is_none(),
                    // Strands reads value expressions only: one to six modes and its other inputs.
                    Widget::Strands { modes, since, velocity, height, thickness, speed, presence, .. } => {
                        c.x.is_none()
                            && c.y.is_none()
                            && (1..=6).contains(&modes.len())
                            && modes
                                .iter()
                                .chain([since, velocity, height, thickness, speed, presence])
                                .all(|v| v.validate(&readouts, 0, &mut expression_budget).is_ok())
                    }
                    // Only the built-in EQ's parameter set reads as an EqCurve's bands:
                    // requiring all 24 keeps a graph file from claiming the host-drawn
                    // panel for parameters that are not the EQ's.
                    Widget::EqCurve => {
                        const EQ_BANDS: [&str; 24] = [
                            "a1Frequency",
                            "a1Gain",
                            "a1Q",
                            "a2Frequency",
                            "a2Gain",
                            "a2Q",
                            "a3Frequency",
                            "a3Gain",
                            "a3Q",
                            "a4Frequency",
                            "a4Gain",
                            "a4Q",
                            "a5Frequency",
                            "a5Gain",
                            "a5Q",
                            "a6Frequency",
                            "a6Gain",
                            "a6Q",
                            "a7Frequency",
                            "a7Gain",
                            "a7Q",
                            "a8Frequency",
                            "a8Gain",
                            "a8Q",
                        ];
                        EQ_BANDS.iter().all(|&id| parameters.iter().any(|p| p.id == id))
                            && c.x.is_none()
                            && c.y.is_none()
                    }
                    // Only the built-in Compressor's parameter set reads as a CompressorDisplay's.
                    Widget::CompressorDisplay => {
                        const COMPRESSOR: [&str; 5] = ["threshold", "ratio", "knee", "output", "mix"];
                        COMPRESSOR.iter().all(|&id| parameters.iter().any(|p| p.id == id))
                            && c.x.is_none()
                            && c.y.is_none()
                    }
                    Widget::LfoScope { wave, amount, offset } => {
                        const LFO: [&str; 13] = [
                            "wave",
                            "sync",
                            "rate",
                            "time",
                            "depth",
                            "offset",
                            "phase",
                            "delay",
                            "attack",
                            "smooth",
                            "jitter",
                            "hold",
                            "retrigger",
                        ];
                        LFO.iter().all(|&id| parameters.iter().any(|p| p.id == id))
                            && wave == "wave"
                            && amount == "depth"
                            && offset == "offset"
                            && c.gesture == UiGesture::Position
                            && c.x.is_none()
                            && c.y.is_none()
                            && c.bounds[2] >= 80.
                            && c.bounds[3] >= 48.
                    }
                    Widget::LfoMappings => {
                        const LFO: [&str; 13] = [
                            "wave",
                            "sync",
                            "rate",
                            "time",
                            "depth",
                            "offset",
                            "phase",
                            "delay",
                            "attack",
                            "smooth",
                            "jitter",
                            "hold",
                            "retrigger",
                        ];
                        LFO.iter().all(|&id| parameters.iter().any(|p| p.id == id))
                            && c.gesture == UiGesture::Position
                            && c.x.is_none()
                            && c.y.is_none()
                    }
                    Widget::Envelope { attack, decay, level, release } => {
                        let ids: Vec<_> =
                            [Some(attack), Some(decay), Some(level), release.as_ref()].into_iter().flatten().collect();
                        c.x.is_none()
                            && c.y.is_none()
                            && c.bounds[2] >= 40.
                            // A compact panel's envelope under its values is 24 px tall.
                            && c.bounds[3] >= 24.
                            && ids.iter().collect::<HashSet<_>>().len() == ids.len()
                            && ids.iter().enumerate().all(|(i, id)| {
                                parameters.iter().any(|p| {
                                    p.id == id.as_str()
                                        && p.min < p.max
                                        && if i == 2 {
                                            if release.is_some() {
                                                p.min == 0. && p.max == 1.
                                            } else {
                                                p.min < 0. && p.max > 0.
                                            }
                                        } else {
                                            p.min >= 0. && p.max <= 60.
                                        }
                                })
                            })
                    }
                    Widget::OscillatorScope { wave, shape } => {
                        let wave_ok = parameters.iter().any(|p| {
                            p.id == wave.as_str()
                                && p.min == 0.
                                && p.max >= 1.
                                && p.max <= 6.
                                && p.ui.options.len() == p.max as usize + 1
                        });
                        let shape_ok = shape.as_ref().is_none_or(|id| {
                            parameters.iter().any(|p| p.id == id.as_str() && p.min == 0. && p.max == 1.)
                        });
                        c.gesture == UiGesture::Position
                            && c.x.is_none()
                            && c.y.is_none()
                            && shape.as_deref() != Some(wave.as_str())
                            && wave_ok
                            && shape_ok
                            && c.bounds[2] >= 40.
                            && c.bounds[3] >= 24.
                    }
                    Widget::FilterScope { mode, cutoff, resonance } => {
                        let find = |id: &str| parameters.iter().find(|p| p.id == id);
                        // The built-in Subtractive has four 12 dB modes plus its 24 dB low-pass.
                        let mode_ok = find(mode).is_some_and(|p| {
                            p.min == 0. && (p.max == 3. || p.max == 4.) && p.ui.options.len() == p.max as usize + 1
                        });
                        let cutoff_ok = find(cutoff).is_some_and(|p| p.min > 0. && p.max > p.min);
                        let resonance_ok =
                            resonance.as_ref().is_none_or(|id| find(id).is_some_and(|p| p.min >= 0. && p.max > p.min));
                        c.gesture == UiGesture::Position
                            && c.x.is_none()
                            && c.y.is_none()
                            && mode != cutoff
                            && mode_ok
                            && cutoff_ok
                            && resonance_ok
                            && c.bounds[2] >= 40.
                            && c.bounds[3] >= 24.
                    }
                    Widget::OscillatorMixScope { sources, noise } => {
                        let find = |id: &str| parameters.iter().find(|p| p.id == id);
                        let mut seen = HashSet::new();
                        let mut unique = true;
                        for source in sources {
                            for id in [
                                Some(&source.wave),
                                source.shape.as_ref(),
                                source.pulse_width.as_ref(),
                                Some(&source.gain),
                                source.enabled.as_ref(),
                                source.octave.as_ref(),
                                source.detune.as_ref(),
                                source.detune_cents.as_ref(),
                            ]
                            .into_iter()
                            .flatten()
                            {
                                unique &= seen.insert(id.as_str());
                            }
                        }
                        if let Some(noise) = noise {
                            for id in [Some(&noise.gain), noise.enabled.as_ref()].into_iter().flatten() {
                                unique &= seen.insert(id.as_str());
                            }
                        }
                        let wave_ok = |id: &str| {
                            find(id).is_some_and(|p| {
                                p.min == 0. && (1. ..=6.).contains(&p.max) && p.ui.options.len() == p.max as usize + 1
                            })
                        };
                        let shape_ok =
                            |id: Option<&str>| id.is_none_or(|id| find(id).is_some_and(|p| p.min == 0. && p.max == 1.));
                        let width_ok =
                            |id: Option<&str>| id.is_none_or(|id| find(id).is_some_and(|p| p.min == 0. && p.max == 1.));
                        let gain_ok = |id: &str| find(id).is_some_and(|p| p.min < 0. && p.max > 0.);
                        let toggle_ok = |id: &str| find(id).is_some_and(|p| p.min == 0. && p.max == 1.);
                        let pitch_ok = |id: &str, limit: f64| {
                            find(id).is_some_and(|p| p.min >= -limit && p.max <= limit && p.min < p.max)
                        };
                        let offset_ok = |offset: Option<f64>| {
                            offset.is_none_or(|offset| offset.is_finite() && (-6.0..=6.0).contains(&offset))
                        };
                        let sources_ok = !sources.is_empty()
                            && sources.len() <= 4
                            && sources.iter().all(|source| {
                                wave_ok(&source.wave)
                                    && shape_ok(source.shape.as_deref())
                                    && width_ok(source.pulse_width.as_deref())
                                    && gain_ok(&source.gain)
                                    && source.enabled.as_deref().is_none_or(toggle_ok)
                                    && source.octave.as_deref().is_none_or(|id| pitch_ok(id, 6.))
                                    && offset_ok(source.octave_offset)
                                    && source.detune.as_deref().is_none_or(|id| pitch_ok(id, 24.))
                                    && source.detune_cents.as_deref().is_none_or(|id| pitch_ok(id, 1200.))
                            });
                        let noise_ok = noise
                            .as_ref()
                            .is_none_or(|noise| gain_ok(&noise.gain) && noise.enabled.as_deref().is_none_or(toggle_ok));
                        c.gesture == UiGesture::Position
                            && c.x.is_none()
                            && c.y.is_none()
                            && unique
                            && sources_ok
                            && noise_ok
                            && c.bounds[2] >= 40.
                            && c.bounds[3] >= 24.
                    }
                    Widget::ModulationScope { shape, amount, enabled } => {
                        let shape_ok = parameters.iter().any(|p| {
                            p.id == shape.as_str()
                                && p.min == 0.
                                && (2..=8).contains(&(p.max as i64))
                                && p.ui.options.len() == p.max as usize + 1
                        });
                        let range_ok = |id: &str| parameters.iter().any(|p| p.id == id && p.min == 0. && p.max == 1.);
                        let amount_ok = amount.as_deref().is_none_or(range_ok);
                        let enabled_ok = enabled.as_deref().is_none_or(range_ok);
                        c.gesture == UiGesture::Position
                            && c.x.is_none()
                            && c.y.is_none()
                            && amount.as_deref() != Some(shape.as_str())
                            && enabled.as_deref() != Some(shape.as_str())
                            && amount
                                .as_deref()
                                .zip(enabled.as_deref())
                                .is_none_or(|(amount, enabled)| amount != enabled)
                            && shape_ok
                            && amount_ok
                            && enabled_ok
                            && c.bounds[2] >= 40.
                            && c.bounds[3] >= 24.
                    }
                    Widget::CyclingScope { tilt, hold } => {
                        let axis = |id: &str| parameters.iter().any(|p| p.id == id && p.min == 0. && p.max == 1.);
                        c.gesture == UiGesture::Position
                            && c.x.is_none()
                            && c.y.is_none()
                            && tilt != hold
                            && axis(tilt)
                            && axis(hold)
                            && c.bounds[2] >= 40.
                            && c.bounds[3] >= 24.
                    }
                    Widget::Button { .. } => {
                        matches!(
                            c.gesture,
                            UiGesture::Toggle
                                | UiGesture::Momentary
                                | UiGesture::Set(_)
                                | UiGesture::Tab(_)
                                | UiGesture::Preset(_)
                                | UiGesture::Randomize
                                | UiGesture::Expand(_)
                        )
                    }
                    Widget::Disclosure { .. } => c.gesture == UiGesture::Toggle,
                    Widget::Handle { span, offset, .. } => {
                        c.gesture == UiGesture::Position
                            && (c.x.is_some() || c.y.is_some())
                            && span.as_ref().is_none_or(|span| {
                                span.iter().all(|v| v.validate(&readouts, 0, &mut expression_budget).is_ok())
                            })
                            && offset.as_ref().is_none_or(|v| v.validate(&readouts, 0, &mut expression_budget).is_ok())
                    }
                    Widget::Number { .. } | Widget::Knob { .. } | Widget::Stepper { .. } => {
                        c.gesture == UiGesture::Drag && c.x.is_none() && c.y.is_some()
                    }
                    Widget::Dial { readout, .. } => {
                        c.gesture == UiGesture::Drag
                            && c.x.is_none()
                            && c.y.is_some()
                            && readout.as_ref().is_none_or(|readout| {
                                readout.prefix.len() + readout.suffix.len() <= 256
                                    && readout.value.validate(&readouts, 0, &mut expression_budget).is_ok()
                            })
                    }
                    Widget::ValueMenu { choices } => {
                        let mut values = HashSet::new();
                        c.gesture == UiGesture::Menu
                            && !choices.is_empty()
                            && choices.len() <= 128
                            && choices.iter().all(|(value, label)| {
                                values.insert(value)
                                    && !label.is_empty()
                                    && label.len() <= 128
                                    && c.x.as_ref().is_some_and(|b| {
                                        parameters.iter().any(|p| {
                                            p.id == b.parameter
                                                && f64::from(*value) >= p.min
                                                && f64::from(*value) <= p.max
                                        })
                                    })
                            })
                    }
                    Widget::Menu => c.gesture == UiGesture::Menu,
                    Widget::WaveformPreview { shape } => {
                        c.gesture == UiGesture::Position
                            && c.x.is_some()
                            && c.y.is_none()
                            && parameters.iter().any(|p| p.id == *shape && p.min == 0. && matches!(p.max, 5. | 6.))
                    }
                    Widget::WaveformMenu => {
                        c.gesture == UiGesture::Menu
                            && c.x.as_ref().is_some_and(|binding| {
                                parameters.iter().any(|p| {
                                    p.id == binding.parameter
                                        && p.min == 0.
                                        && matches!(p.max, 5. | 6.)
                                        && p.ui.options.len() == p.max as usize + 1
                                })
                            })
                    }
                    Widget::FilterBand { min_hz, max_hz } => {
                        c.gesture == UiGesture::Position
                            && c.x.as_ref().is_some_and(|binding| binding.logarithmic)
                            && c.y.as_ref().is_some_and(|binding| !binding.logarithmic)
                            && min_hz.is_finite()
                            && max_hz.is_finite()
                            && *min_hz > 0.
                            && max_hz > min_hz
                    }
                };
                if !valid {
                    return Err(fail("widget has incompatible gesture, bindings or frequency range"));
                }
            }
            if let UiGesture::Tab(value) = c.gesture {
                let valid = value > 0
                    && c.x.as_ref().is_some_and(|b| {
                        !b.logarithmic && parameters.iter().any(|p| p.id == b.parameter && p.min == 0.)
                    });
                if !valid {
                    return Err(fail("tabs require a positive value and a zero-based linear parameter"));
                }
            }
            let [x, y, w, h] = c.bounds;
            if c.id.is_empty()
                || c.id.len() > 128
                || !controls.insert(c.id.as_str())
                || c.name.is_empty()
                || c.name.len() > 128
                || c.tooltip.len() > 1024
                || c.bounds.iter().any(|v| !v.is_finite())
                || x < 0.0
                || y < 0.0
                || w < 8.0
                || h < 8.0
                || x + w > self.size[0]
                || y + h > self.size[1]
            {
                return Err(fail(&format!("invalid custom control id/name/bounds: {:.64}", c.id)));
            }
            if let Some(condition) = &c.visible_when {
                condition.validate(&readouts, 0, &mut expression_budget)?;
            }
            if let Some(active) = &c.active_when {
                if active.reason.trim().is_empty() || active.reason.len() > MAX_INACTIVE_REASON {
                    return Err(fail(&format!("an inactive control says why in 1..256 bytes: {:.64}", c.id)));
                }
                active.condition.validate(&readouts, 0, &mut expression_budget)?;
            }
            if matches!(c.gesture, UiGesture::Expand(_)) && c.x.is_none() {
                return Err(fail("an expand gesture binds X to the parameter it sets"));
            }
            if c.gesture == UiGesture::Slide && (c.x.is_some() == c.y.is_some() || c.widget.is_some()) {
                return Err(fail("a slide gesture binds one axis and has no widget"));
            }
            if matches!(c.gesture, UiGesture::Draw(_)) && (c.y.is_none() || c.widget.is_some()) {
                return Err(fail("a draw gesture binds Y and has no widget"));
            }
            if c.gesture == UiGesture::Randomize {
                if !matches!(c.widget, Some(Widget::Button { .. })) || c.x.is_some() || c.y.is_some() {
                    return Err(fail("a randomize gesture is a button without bindings"));
                }
            } else if let UiGesture::Preset(index) = c.gesture {
                if !matches!(c.widget, Some(Widget::Button { .. })) || c.x.is_some() || c.y.is_some() {
                    return Err(fail("a preset gesture is a button without bindings"));
                }
                if usize::from(index) >= self.presets.len() {
                    return Err(fail("a preset gesture names a preset the canvas does not have"));
                }
            } else if c.x.is_none()
                && c.y.is_none()
                && !matches!(
                    c.widget,
                    Some(
                        Widget::Label { .. }
                            | Widget::Panel { .. }
                            | Widget::Separator
                            | Widget::Graphic { .. }
                            | Widget::SampleWaveform
                            | Widget::SampleRecording
                            | Widget::SampleAnalysis
                            | Widget::SampleFile
                            | Widget::Envelope { .. }
                            | Widget::OscillatorScope { .. }
                            | Widget::OscillatorMixScope { .. }
                            | Widget::ModulationScope { .. }
                            | Widget::CyclingScope { .. }
                            | Widget::FilterScope { .. }
                            // The host's device-state controls read no parameter.
                            | Widget::DeviceSwitch
                            | Widget::DeviceFiles { .. }
                            | Widget::DeviceNote
                            | Widget::Strands { .. }
                            | Widget::EqCurve
                            | Widget::CompressorDisplay
                            | Widget::LfoScope { .. }
                            | Widget::LfoMappings
                    )
                )
            {
                return Err(fail("custom control needs a parameter binding"));
            }
            if c.x.as_ref().zip(c.y.as_ref()).is_some_and(|(x, y)| x.parameter == y.parameter) {
                return Err(fail("X and Y must bind different parameters"));
            }
            if matches!(
                c.gesture,
                UiGesture::Toggle | UiGesture::Momentary | UiGesture::Set(_) | UiGesture::Tab(_) | UiGesture::Menu
            ) && (c.x.is_none() || c.y.is_some())
            {
                return Err(fail("button gestures require only X binding"));
            }
            for binding in [c.x.as_ref(), c.y.as_ref()].into_iter().flatten() {
                // A negative scale drags the other way (a ratio knob over a slope).
                if !binding.drag_scale.is_finite() || !(0.01..=100.).contains(&binding.drag_scale.abs()) {
                    return Err(fail("drag scale must be finite and within 0.01..100 either way"));
                }
                if binding.parameter == PAGE_ID {
                    let target = match c.gesture {
                        UiGesture::Set(page) | UiGesture::Expand(page) => Some(page),
                        _ => None,
                    };
                    if !limits.local_pages
                        || !matches!(c.widget, Some(Widget::Button { .. }))
                        || binding.logarithmic
                        || c.y.is_some()
                        || target.is_none_or(|page| page > MAX_PAGE)
                    {
                        return Err(fail(
                            "local pages require a built-in Set/Expand button with a linear X binding, 0..15",
                        ));
                    }
                    continue;
                }
                let p = parameters
                    .iter()
                    .find(|p| p.id == binding.parameter)
                    .ok_or_else(|| fail("unknown bound parameter"))?;
                if c.gesture == UiGesture::Menu
                    && ((!matches!(c.widget, Some(Widget::ValueMenu { .. }))
                        && p.control != crate::ParameterControl::Choice)
                        || binding.logarithmic)
                {
                    return Err(fail("menu needs a non-logarithmic Choice binding"));
                }
                if p.min >= p.max || (binding.logarithmic && p.min <= 0.0) {
                    return Err(fail("binding needs a nonempty range; logarithmic range must be positive"));
                }
                if let UiGesture::Set(value) | UiGesture::Tab(value) = c.gesture
                    && !(p.min..=p.max).contains(&f64::from(value))
                {
                    return Err(fail("button value is outside the bound parameter range"));
                }
            }
        }
        for draw in self.layers.iter().cloned().chain(self.controls.iter().flat_map(|c| c.drawings().into_owned())) {
            draw.validate(&readouts, &asset_ids, &mut expression_budget)?;
        }
        Ok(())
    }
}
impl UiValue {
    fn validate(&self, ids: &HashSet<&str>, depth: usize, budget: &mut usize) -> Result<(), DeviceSdkError> {
        let fail = || DeviceSdkError("UI expression: invalid value, parameter or complexity".into());
        if depth > 16 || *budget == 0 {
            return Err(fail());
        }
        *budget -= 1;
        match self {
            Self::Number(v) => {
                if !v.is_finite() || v.abs() > 1e6 {
                    return Err(fail());
                }
            }
            Self::Expression(expr) => match expr.as_ref() {
                UiExpression::Parameter { parameter, .. } => {
                    if !ids.contains(parameter.as_str()) {
                        return Err(fail());
                    }
                }
                UiExpression::Add { a, b }
                | UiExpression::Multiply { a, b }
                | UiExpression::Equal { a, b }
                | UiExpression::Min { a, b }
                | UiExpression::Max { a, b }
                | UiExpression::Wave { shape: a, cycles: b } => {
                    a.validate(ids, depth + 1, budget)?;
                    b.validate(ids, depth + 1, budget)?;
                }
                UiExpression::Readout { index } => {
                    if usize::from(*index) >= READOUT_IDS.len() {
                        return Err(fail());
                    }
                }
                UiExpression::Sin { value }
                | UiExpression::Cos { value }
                | UiExpression::Exp { value }
                | UiExpression::Log { value } => value.validate(ids, depth + 1, budget)?,
            },
        }
        Ok(())
    }
}
impl Draw {
    fn validate(&self, ids: &HashSet<&str>, assets: &HashSet<&str>, budget: &mut usize) -> Result<(), DeviceSdkError> {
        let fail = |s: &str| DeviceSdkError(format!("UI drawing: {s}"));
        let width = |v: f32| {
            if v.is_finite() && (0.0..=128.0).contains(&v) { Ok(()) } else { Err(fail("invalid stroke width/radius")) }
        };
        let values: Vec<&UiValue> = match self {
            Self::Rect { rect, radius, .. } => {
                width(*radius)?;
                rect.iter().collect()
            }
            Self::Gradient { rect, .. } => rect.iter().collect(),
            Self::Plot { from, to, top, bottom, samples, y, width: w, .. } => {
                width(*w)?;
                if !(2..=512).contains(samples) {
                    return Err(fail("a plot takes 2..512 samples"));
                }
                vec![from, to, top, bottom, y]
            }
            Self::Circle { center, radius, .. } => center.iter().chain([radius]).collect(),
            Self::Line { from, to, width: w, .. } => {
                width(*w)?;
                from.iter().chain(to).collect()
            }
            Self::Path { points, width: w, fill, .. } => {
                width(*w)?;
                if points.len() < if fill.is_some() { 3 } else { 2 } || points.len() > 256 {
                    return Err(fail("path requires 2..256 points, at least 3 when filled"));
                }
                points.iter().flatten().collect()
            }
            Self::Arc { center, radius, start, end, width: w, .. } => {
                width(*w)?;
                center.iter().chain([radius, start, end]).collect()
            }
            Self::Text { position, text, size, parameter, decimals, .. } => {
                if text.len() > 1024
                    || !size.is_finite()
                    || !(8.0..=48.0).contains(size)
                    || *decimals > 8
                    || parameter.as_ref().is_some_and(|p| !ids.contains(p.as_str()))
                {
                    return Err(fail("invalid text/font/parameter"));
                }
                position.iter().collect()
            }
            Self::Value { position, value, prefix, suffix, size, decimals, .. } => {
                if prefix.len() + suffix.len() > 256
                    || !size.is_finite()
                    || !(8.0..=48.0).contains(size)
                    || *decimals > 8
                {
                    return Err(fail("invalid value text"));
                }
                position.iter().chain([value]).collect()
            }
            Self::Image { asset, rect, uv, tile_size, .. } => {
                if !assets.contains(asset.as_str())
                    || uv.iter().any(|v| !v.is_finite() || !(0.0..=1.0).contains(v))
                    || uv[2] <= uv[0]
                    || uv[3] <= uv[1]
                    || tile_size.is_some_and(|s| s.iter().any(|v| !v.is_finite() || !(1.0..=4096.0).contains(v)))
                {
                    return Err(fail("invalid asset reference, UV or tile size"));
                }
                rect.iter().collect()
            }
        };
        for value in values {
            value.validate(ids, 0, budget)?;
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "ui_tests.rs"]
mod tests;
