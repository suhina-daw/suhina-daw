// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! EQ: a parametric equaliser of up to 24 bands (docs/spec/eq.md).
//!
//! The device has 24 band slots. A slot in use is a band: a low cut or high cut (12 or
//! 48 dB/octave), a low or high shelf, a bell, a notch, a tilt shelf or a flat tilt, with its
//! own frequency, gain and Q, and it can be switched off without leaving its slot. Each band
//! has a placement: Stereo runs it on both sides, Left or Right on one, Mid or Side on that part
//! of the mid/side encoding. The bands on left and right run first, in band order, then the mid
//! and side bands, also in band order, on state-variable filters ([`suhina_dsp::Svf`]) whose
//! responses are the cookbook ones. Scale multiplies the gains of the types with gain; Adaptive
//! Q narrows a bell as its gain grows past 6 dB and widens it below. The device adds no latency,
//! unless a band in use is Spectral, or a lane can make one Spectral: then its short-time
//! transform delays the output by [`spectral_dynamics::FRAME`] frames, reported to the chain.

use suhina_device_api::{
    DEFAULT_SAMPLE_RATE, Device, DeviceError, DeviceInfo, ParamBank, ParamInfo, ProcessContext, Role, Scale, Unit,
    check_sample_rate,
};
use suhina_dsp::gain::db_to_gain;
use suhina_dsp::spectral_dynamics::{self, SpectralDynamics};
use suhina_dsp::spectral_dynamics::{BELLS, RESOLUTIONS, Way};
use suhina_dsp::{BandDynamics, Smoother, Svf, SvfCoefficients};

/// Ramp for frequency, gain, Q, Scale and Output changes.
pub const RAMP_SECONDS: f64 = 0.02;
/// How long a band takes to fade out or in when it is switched on or off or changes type, and
/// how long the output dips when the mode changes.
pub const FADE_SECONDS: f64 = 0.01;
/// While a band's frequency, gain or Q moves, its filters are retuned every this many frames.
const RETUNE_FRAMES: u32 = 16;
/// Adaptive Q multiplies a bell's Q by this to the power of its gain in decibels less
/// [`ADAPTIVE_Q_CENTER_DB`].
const ADAPTIVE_Q_BASE: f64 = 1.12;
const ADAPTIVE_Q_CENTER_DB: f64 = 6.0;
/// The Qs of the four sections of an 8th-order Butterworth filter, lowest first.
const BUTTERWORTH_8: [f64; 4] = [0.509_795_6, 0.601_344_9, 0.899_976_2, 2.562_915_4];
/// How much a 48 dB cut's section Qs grow with its Q: by `1 + SLOPE · ln(Q / Q₀)`.
const CUT_48_Q_SLOPE: f64 = 0.263;
/// The default Q, at which a cut is a Butterworth filter: 1/√2.
pub const DEFAULT_Q: f64 = std::f64::consts::FRAC_1_SQRT_2;
/// A shelf's Q is not the cookbook's: the measured shelves match a cookbook shelf whose Q is
/// `SHELF_Q_OFFSET + SHELF_Q_SLOPE · ln(1 + Q / SHELF_Q_KNEE)`, the same at every gain and
/// frequency (1/√2 stays 1/√2, Q 6 gives 1.50, Q 18 gives 1.96).
const SHELF_Q_OFFSET: f64 = 0.1687;
const SHELF_Q_SLOPE: f64 = 0.4281;
const SHELF_Q_KNEE: f64 = 0.281;

const FREQUENCY: (f64, f64) = (10.0, 22_000.0);
/// The levels a band heard alone may play at, in dB.
pub const AUDITION_LEVEL_DB: (f64, f64) = (-30.0, 12.0);
const GAIN: (f64, f64) = (-30.0, 30.0);
const Q_RANGE: (f64, f64) = (0.1, 18.0);

/// The band types, in [`param::TYPE`] order. A cut's steepness is its band's Slope
/// ([`SLOPE_NAMES`]). Projects and imports from before the slopes (version 18 and older, whose
/// types were Low Cut 48, Low Cut 12, …, High Cut 12, High Cut 48, Tilt Shelf, Flat Tilt) are
/// moved onto these with `suhina_model::eq_legacy_type`.
pub const TYPE_NAMES: [&str; 8] =
    ["Low Cut", "Low Shelf", "Bell", "Notch", "High Shelf", "High Cut", "Tilt Shelf", "Flat Tilt"];
/// The types whose gain shapes the response: the shelves, the bell and the two tilts. The cuts
/// and the notch have no gain.
pub const GAIN_TYPES: [usize; 5] = [1, 2, 4, 6, 7];
/// The two cuts' indices in [`TYPE_NAMES`]: their steepness is the band's Slope.
pub const LOW_CUT: usize = 0;
pub const HIGH_CUT: usize = 5;
/// A cut's steepnesses, in [`param::SLOPE`] order, and their dB per octave: 6 dB for each order
/// of the filter, from a first-order filter to a sixteenth-order one.
pub const SLOPE_NAMES: [&str; 9] = [
    "6 dB/oct",
    "12 dB/oct",
    "18 dB/oct",
    "24 dB/oct",
    "30 dB/oct",
    "36 dB/oct",
    "48 dB/oct",
    "72 dB/oct",
    "96 dB/oct",
];
pub const SLOPES_DB: [u32; 9] = [6, 12, 18, 24, 30, 36, 48, 72, 96];
/// A band's Slope at first: 12 dB/octave, the band types' 12 dB cuts as they were.
pub const DEFAULT_SLOPE: usize = 1;
/// The 48 dB/octave Slope, the steep cut a band made at either end of the display takes.
pub const STEEP_SLOPE: usize = 6;
/// The most filter sections a band runs: a 96 dB/octave cut's eight.
pub const MAX_SECTIONS: usize = 8;

/// Whether a type is one of the two cuts, whose steepness is the band's Slope.
pub fn is_cut(type_index: usize) -> bool {
    type_index == LOW_CUT || type_index == HIGH_CUT
}
/// Where a band works in the stereo image, in [`param::PLACE`] order.
pub const PLACE_NAMES: [&str; 5] = ["Stereo", "Left", "Right", "Mid", "Side"];
/// A band's modes, in [`param::MODE`] order: Static as the EQ always was, Dynamic (its gain moves
/// with its level) or Spectral (only what stands out inside it moves).
pub const MODE_NAMES: [&str; 3] = ["Static", "Dynamic", "Spectral"];
/// What a Dynamic or Spectral band's detector hears, in [`param::TRIGGER`] order: the sound coming
/// into the band, or the device's key (its sidechain) through the band's own detector filter.
pub const TRIGGER_NAMES: [&str; 2] = ["Band", "Key"];
/// What a Dynamic or Spectral band's detector hears: the band's own range, or a free one.
pub const DETECTOR_NAMES: [&str; 2] = ["Band", "Free"];
/// What a band heard alone plays: the range it works on, what its detector hears, or what it
/// removes (Delta).
pub const AUDITION_KIND_NAMES: [&str; 3] = ["Range", "Detector", "Delta"];
const DETECTOR_KIND: usize = 1;
const DELTA_KIND: usize = 2;

/// How the Spectral bands' cuts are made, in `Way` order.
pub const WAY_NAMES: [&str; 3] = ["Low Latency", "Look-ahead", "Linear Phase"];
/// The Spectral transform's lengths, in frames, in `RESOLUTIONS` order.
pub const RESOLUTION_NAMES: [&str; 4] = ["1024", "2048", "4096", "8192"];
/// The way and the resolution an EQ starts with: Linear Phase at 2048 frames.
pub const DEFAULT_WAY: usize = 2;
pub const DEFAULT_RESOLUTION: usize = 1;
/// The free detector range's defaults, in hertz: the whole audible range.
pub const DETECT_RANGE: (f64, f64) = (20.0, 20_000.0);
/// The readouts after the 24 bands' gain changes: the first Spectral band's live cut at
/// [`spectral_dynamics::LIVE_POINTS`] frequencies (`spectral_dynamics::LIVE_RANGE`).
pub const SPECTRAL_READOUTS: usize = spectral_dynamics::LIVE_POINTS;
/// The points of each placement's part of the live response ([`Device::live_response`]): the
/// Spectral bands' cuts summed by placement, spread over 10 Hz – 22 kHz.
pub const LIVE_RESPONSE_POINTS: usize = 256;
const _: () = assert!(PLACE_NAMES.len() * LIVE_RESPONSE_POINTS <= suhina_device_api::MAX_LIVE_RESPONSE);
/// The placements' short names, as the panel's placement button reads them.
pub const PLACE_LETTERS: [&str; 5] = ["St", "L", "R", "M", "S"];

/// The band slots. Each has an In Use flag apart from its On: a slot not in use is not shown
/// and does not run, and deleting a band frees its slot without renumbering the others.
pub const BANDS: usize = 24;
/// The slots in use in a new EQ (and in a project saved before there were 24): the first eight,
/// the bands the EQ always had.
pub const FIRST_BANDS: usize = 8;

/// Whether a type has a gain (one of [`GAIN_TYPES`]).
pub fn has_gain(type_index: usize) -> bool {
    GAIN_TYPES.contains(&type_index)
}

/// Parameter indices, in [`INFO`] order: the 24 bands' slots, then the global ones.
pub mod param {
    /// A band's parameters, in this order.
    pub const ON: usize = 0;
    pub const TYPE: usize = 1;
    pub const FREQUENCY: usize = 2;
    pub const GAIN: usize = 3;
    pub const Q: usize = 4;
    pub const IN_USE: usize = 5;
    pub const PLACE: usize = 6;
    pub const MODE: usize = 7;
    pub const RANGE: usize = 8;
    pub const THRESHOLD: usize = 9;
    pub const ATTACK: usize = 10;
    pub const RELEASE: usize = 11;
    pub const DETAIL: usize = 12;
    pub const TRIGGER: usize = 13;
    /// A cut's steepness, in [`super::SLOPE_NAMES`] order.
    pub const SLOPE: usize = 14;
    /// The threshold follows the band's own averaged level (Dynamic and Spectral).
    pub const AUTO_THRESHOLD: usize = 15;
    /// The attack and release follow the band (Dynamic and Spectral).
    pub const AUTO_TIMES: usize = 16;
    /// The detector hears the band's own range, or a free range of its own (`DETECTOR_NAMES`).
    pub const DETECTOR: usize = 17;
    /// The free detector range's low and high edge, in hertz.
    pub const DETECT_LOW: usize = 18;
    pub const DETECT_HIGH: usize = 19;
    /// A Spectral band's detector weighted by 3 dB per octave around 1 kHz.
    pub const TILT: usize = 20;
    /// A Spectral band's Soft way: how far a frequency stands out alone decides its cut.
    pub const SOFT: usize = 21;
    pub(crate) const PER_BAND: usize = 22;

    /// The index of `field` (one of the constants above) of band `band` (from 0).
    pub const fn band(band: usize, field: usize) -> usize {
        band * PER_BAND + field
    }

    pub const OUTPUT: usize = super::BANDS * PER_BAND;
    pub const SCALE: usize = OUTPUT + 1;
    pub const ADAPTIVE_Q: usize = OUTPUT + 2;
    /// The band being auditioned (1 to 24), or 0. A project never stores it: only
    /// `device.audition` sets it, through the engine, while a band is held to listen.
    pub const AUDITION: usize = OUTPUT + 3;
    /// The level a band heard alone plays at, in dB. Passing state as Audition is: only
    /// `device.audition` sets it.
    pub const AUDITION_LEVEL: usize = OUTPUT + 4;
    /// How the Spectral bands' cuts are made (`WAY_NAMES`), and the transform's length
    /// (`RESOLUTION_NAMES`): both set the delay, so they take effect when the device is built.
    pub const SPECTRAL_WAY: usize = OUTPUT + 5;
    pub const SPECTRAL_RESOLUTION: usize = OUTPUT + 6;
    /// What a band heard alone plays (`AUDITION_KIND_NAMES`). Passing state as Audition is: only
    /// `device.audition` sets it.
    pub const AUDITION_KIND: usize = OUTPUT + 7;
    pub(crate) const COUNT: usize = OUTPUT + 8;
}

/// The parameters of every band, then the globals. A band's ids are `a<n><Field>`: bands 1 to 8
/// keep the ids they always had, so a saved project, its automation and an import address
/// them unchanged.
macro_rules! params {
    ($($n:literal: $on:literal, $kind:literal, $frequency:literal, $in_use:literal;)*) => {
        [
            $(
                ParamInfo::in_group(concat!("Band ", $n)).toggle(
                    concat!("a", $n, "On"),
                    concat!("Band ", $n, " On"),
                    $on,
                ),
                ParamInfo::in_group(concat!("Band ", $n)).choice(
                    concat!("a", $n, "Type"),
                    concat!("Band ", $n, " Type"),
                    &TYPE_NAMES,
                    $kind,
                ),
                ParamInfo::in_group(concat!("Band ", $n)).continuous(
                    concat!("a", $n, "Frequency"),
                    concat!("Band ", $n, " Frequency"),
                    FREQUENCY,
                    $frequency,
                    Unit::Hertz,
                    Scale::Logarithmic,
                ),
                ParamInfo::in_group(concat!("Band ", $n)).continuous(
                    concat!("a", $n, "Gain"),
                    concat!("Band ", $n, " Gain"),
                    GAIN,
                    0.0,
                    Unit::Decibels,
                    Scale::Linear,
                ),
                ParamInfo::in_group(concat!("Band ", $n)).continuous(
                    concat!("a", $n, "Q"),
                    concat!("Band ", $n, " Q"),
                    Q_RANGE,
                    DEFAULT_Q,
                    Unit::None,
                    Scale::Logarithmic,
                ),
                ParamInfo::in_group(concat!("Band ", $n)).toggle(
                    concat!("a", $n, "InUse"),
                    concat!("Band ", $n, " In Use"),
                    $in_use,
                ),
                ParamInfo::in_group(concat!("Band ", $n)).choice(
                    concat!("a", $n, "Place"),
                    concat!("Band ", $n, " Placement"),
                    &PLACE_NAMES,
                    0,
                ),
                ParamInfo::in_group(concat!("Band ", $n)).choice(
                    concat!("a", $n, "Mode"),
                    concat!("Band ", $n, " Mode"),
                    &MODE_NAMES,
                    0,
                ),
                ParamInfo::in_group(concat!("Band ", $n)).continuous(
                    concat!("a", $n, "Range"),
                    concat!("Band ", $n, " Range"),
                    GAIN,
                    -6.0,
                    Unit::Decibels,
                    Scale::Linear,
                ),
                ParamInfo::in_group(concat!("Band ", $n)).continuous(
                    concat!("a", $n, "Threshold"),
                    concat!("Band ", $n, " Threshold"),
                    (-60.0, 0.0),
                    -24.0,
                    Unit::Decibels,
                    Scale::Linear,
                ),
                ParamInfo::in_group(concat!("Band ", $n)).continuous(
                    concat!("a", $n, "Attack"),
                    concat!("Band ", $n, " Attack"),
                    (0.0005, 0.2),
                    0.01,
                    Unit::Seconds,
                    Scale::Logarithmic,
                ),
                ParamInfo::in_group(concat!("Band ", $n)).continuous(
                    concat!("a", $n, "Release"),
                    concat!("Band ", $n, " Release"),
                    (0.01, 2.0),
                    0.12,
                    Unit::Seconds,
                    Scale::Logarithmic,
                ),
                ParamInfo::in_group(concat!("Band ", $n)).continuous(
                    concat!("a", $n, "Detail"),
                    concat!("Band ", $n, " Detail"),
                    (0.0, 1.0),
                    0.5,
                    Unit::Percent,
                    Scale::Linear,
                ),
                ParamInfo::in_group(concat!("Band ", $n)).choice(
                    concat!("a", $n, "Trigger"),
                    concat!("Band ", $n, " Trigger"),
                    &TRIGGER_NAMES,
                    0,
                ),
                ParamInfo::in_group(concat!("Band ", $n)).choice(
                    concat!("a", $n, "Slope"),
                    concat!("Band ", $n, " Slope"),
                    &SLOPE_NAMES,
                    DEFAULT_SLOPE,
                ),
                ParamInfo::in_group(concat!("Band ", $n)).toggle(
                    concat!("a", $n, "AutoThreshold"),
                    concat!("Band ", $n, " Auto Threshold"),
                    false,
                ),
                ParamInfo::in_group(concat!("Band ", $n)).toggle(
                    concat!("a", $n, "AutoTimes"),
                    concat!("Band ", $n, " Auto Attack/Release"),
                    false,
                ),
                ParamInfo::in_group(concat!("Band ", $n)).choice(
                    concat!("a", $n, "Detector"),
                    concat!("Band ", $n, " Detector"),
                    &DETECTOR_NAMES,
                    0,
                ),
                ParamInfo::in_group(concat!("Band ", $n)).continuous(
                    concat!("a", $n, "DetectLow"),
                    concat!("Band ", $n, " Detector Low"),
                    FREQUENCY,
                    DETECT_RANGE.0,
                    Unit::Hertz,
                    Scale::Logarithmic,
                ),
                ParamInfo::in_group(concat!("Band ", $n)).continuous(
                    concat!("a", $n, "DetectHigh"),
                    concat!("Band ", $n, " Detector High"),
                    FREQUENCY,
                    DETECT_RANGE.1,
                    Unit::Hertz,
                    Scale::Logarithmic,
                ),
                ParamInfo::in_group(concat!("Band ", $n)).toggle(
                    concat!("a", $n, "Tilt"),
                    concat!("Band ", $n, " Tilt"),
                    true,
                ),
                ParamInfo::in_group(concat!("Band ", $n)).toggle(
                    concat!("a", $n, "Soft"),
                    concat!("Band ", $n, " Soft"),
                    false,
                ),
            )*
            ParamInfo::continuous("output", "Output", (-12.0, 12.0), 0.0, Unit::Decibels, Scale::Linear),
            ParamInfo::continuous("scale", "Scale", (-2.0, 2.0), 1.0, Unit::Percent, Scale::Linear),
            ParamInfo::toggle("adaptiveQ", "Adaptive Q", true),
            ParamInfo::integer("audition", "Audition", (0, BANDS as i32), 0, Unit::None).not_automatable(),
            ParamInfo::continuous("auditionLevel", "Audition Level", AUDITION_LEVEL_DB, 0.0, Unit::Decibels, Scale::Linear)
                .not_automatable(),
            ParamInfo::choice("spectralWay", "Spectral Way", &WAY_NAMES, DEFAULT_WAY).not_automatable(),
            ParamInfo::choice("spectralResolution", "Spectral Resolution", &RESOLUTION_NAMES, DEFAULT_RESOLUTION)
                .not_automatable(),
            ParamInfo::choice("auditionKind", "Audition Kind", &AUDITION_KIND_NAMES, 0).not_automatable(),
        ]
    };
}

/// Bands 1 to 8 keep the defaults the EQ always had; 9 to 16 take the old curve B's, so a
/// project saved with two curves renders the same once its curve B lands there (docs/spec/eq.md ›
/// Projects saved with two curves); 17 to 24 are bells at 1 kHz.
// The defaults are the types they always were: a low shelf, bells, a high shelf, 12 dB cuts (the
// default Slope) for bands 8, 9 and 16. A project keeps only the values that differ from them.
static PARAMS: [ParamInfo; param::COUNT] = params![
    1: true, 1, 30.0, true;
    2: true, 2, 200.0, true;
    3: true, 2, 1000.0, true;
    4: true, 4, 5000.0, true;
    5: false, 2, 100.0, true;
    6: false, 2, 10000.0, true;
    7: false, 2, 5000.0, true;
    8: false, 5, 18000.0, true;
    9: false, 0, 40.0, false;
    10: false, 1, 200.0, false;
    11: true, 2, 100.0, false;
    12: true, 2, 500.0, false;
    13: true, 2, 2000.0, false;
    14: true, 2, 10000.0, false;
    15: false, 4, 5000.0, false;
    16: false, 5, 18000.0, false;
    17: true, 2, 1000.0, false;
    18: true, 2, 1000.0, false;
    19: true, 2, 1000.0, false;
    20: true, 2, 1000.0, false;
    21: true, 2, 1000.0, false;
    22: true, 2, 1000.0, false;
    23: true, 2, 1000.0, false;
    24: true, 2, 1000.0, false;
];

pub static INFO: DeviceInfo = DeviceInfo::new("eq", "EQ", Role::Effect, &PARAMS);

/// What a new EQ starts with beside the defaults: Adaptive Q off, so a band's width is the Q it
/// shows at every gain. The default stays on, which an old project without the value relies on
/// (projects keep only the values that differ from the defaults).
pub const NEW_DEVICE: [(&str, f64); 1] = [("adaptiveQ", 0.0)];

/// One of the band types of [`TYPE_NAMES`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// A cut of this order: 6 dB/octave for each.
    LowCut(usize),
    LowShelf,
    Bell,
    Notch,
    HighShelf,
    HighCut(usize),
    TiltShelf,
    FlatTilt,
}

/// How far a flat tilt's four shelves sit from its frequency, in octaves: two low shelves below
/// and two high shelves above, so the response rises evenly over about ten octaves.
const FLAT_TILT_OCTAVES: [f64; 4] = [-3.75, -1.25, 1.25, 3.75];
/// The flat tilt's shelves' Q: gentle, so the steps of the four shelves blend into one slope.
const FLAT_TILT_Q: f64 = 0.4;

impl Kind {
    /// The type at `index` in [`TYPE_NAMES`], a cut as steep as the Slope at `slope`.
    fn of(index: f64, slope: f64) -> Self {
        let order = SLOPES_DB.get(slope.max(0.0) as usize).map_or(2, |db| (*db / 6) as usize);
        match index as usize {
            LOW_CUT => Self::LowCut(order),
            1 => Self::LowShelf,
            3 => Self::Notch,
            4 => Self::HighShelf,
            HIGH_CUT => Self::HighCut(order),
            6 => Self::TiltShelf,
            7 => Self::FlatTilt,
            _ => Self::Bell,
        }
    }

    /// Whether the type's gain shapes its response, so a band of it with no gain passes the
    /// sound unchanged.
    fn has_gain(self) -> bool {
        matches!(self, Self::LowShelf | Self::HighShelf | Self::Bell | Self::TiltShelf | Self::FlatTilt)
    }

    /// The sections this type runs for a frequency, gain (Scale applied) and Q, and how many.
    fn sections(
        self,
        sr: f64,
        frequency: f64,
        gain: f64,
        q: f64,
        adaptive: bool,
    ) -> ([SvfCoefficients; MAX_SECTIONS], usize) {
        let mut out = [SvfCoefficients::IDENTITY; MAX_SECTIONS];
        let count = match self {
            Self::LowCut(order) => cut_sections(&mut out, true, order, sr, frequency, q),
            Self::HighCut(order) => cut_sections(&mut out, false, order, sr, frequency, q),
            Self::LowShelf => {
                out[0] = SvfCoefficients::low_shelf(sr, frequency, shelf_q(q), gain);
                1
            }
            Self::HighShelf => {
                out[0] = SvfCoefficients::high_shelf(sr, frequency, shelf_q(q), gain);
                1
            }
            Self::Notch => {
                out[0] = SvfCoefficients::notch(sr, frequency, q);
                1
            }
            Self::Bell => {
                let q = if adaptive { q * ADAPTIVE_Q_BASE.powf(gain.abs() - ADAPTIVE_Q_CENTER_DB) } else { q };
                out[0] = SvfCoefficients::bell(sr, frequency, q, gain);
                1
            }
            // Half the gain down below the frequency and half up above it: the band tips the
            // spectrum around its frequency by the whole gain.
            Self::TiltShelf => {
                out[0] = SvfCoefficients::low_shelf(sr, frequency, shelf_q(q), -gain / 2.0);
                out[1] = SvfCoefficients::high_shelf(sr, frequency, shelf_q(q), gain / 2.0);
                2
            }
            // An even slope: half the gain down far below the frequency, half up far above,
            // about the same number of dB in every octave between.
            Self::FlatTilt => {
                for (section, octaves) in out.iter_mut().zip(FLAT_TILT_OCTAVES) {
                    let at = (frequency * 2f64.powf(octaves)).clamp(FREQUENCY.0, sr * 0.45);
                    *section = if octaves < 0.0 {
                        SvfCoefficients::low_shelf(sr, at, FLAT_TILT_Q, -gain / 4.0)
                    } else {
                        SvfCoefficients::high_shelf(sr, at, FLAT_TILT_Q, gain / 4.0)
                    };
                }
                4
            }
        };
        (out, count)
    }
}

/// A cut of `order` (6 dB/octave each) into `out`, a high-pass for a low cut: as many 12 dB
/// sections as the order has pairs, and a 6 dB one for an odd order. Gives how many it used.
///
/// A 12 dB cut is one section at the band's Q, as it always was. A steeper one is a Butterworth
/// filter of its order at the default Q, each section's Q grown by `1 + 0.263 · ln(Q / Q₀)` as
/// the 48 dB cut's always were (docs/spec/eq.md › the 48 dB cuts' Q), so the band's Q makes a
/// corner of any slope sharper or softer alike.
fn cut_sections(
    out: &mut [SvfCoefficients; MAX_SECTIONS],
    low_cut: bool,
    order: usize,
    sr: f64,
    frequency: f64,
    q: f64,
) -> usize {
    let second = |q: f64| {
        if low_cut { SvfCoefficients::highpass(sr, frequency, q) } else { SvfCoefficients::lowpass(sr, frequency, q) }
    };
    let order = order.clamp(1, 2 * MAX_SECTIONS);
    if order == 2 {
        out[0] = second(q);
        return 1;
    }
    let factor = (1.0 + CUT_48_Q_SLOPE * (q / DEFAULT_Q).ln()).max(0.1);
    let mut used = 0;
    for (pair, section) in out.iter_mut().take(order / 2).enumerate() {
        // The 8th order's Qs as they were measured; any other order's from its pole angles.
        let base =
            if order == 8 { BUTTERWORTH_8.get(pair).copied().unwrap_or(DEFAULT_Q) } else { butterworth_q(order, pair) };
        *section = second(base * factor);
        used += 1;
    }
    if !order.is_multiple_of(2)
        && let Some(section) = out.get_mut(used)
    {
        *section = if low_cut {
            SvfCoefficients::highpass_first_order(sr, frequency)
        } else {
            SvfCoefficients::lowpass_first_order(sr, frequency)
        };
        used += 1;
    }
    used
}

/// The Q of section `pair` (from 0, lowest Q first) of a Butterworth filter of `order`: its pole
/// pair's angle from the real axis is `(2k − 1)·π / 2n` for an even order, `k·π / n` for an odd one
/// (k from 1), and its Q `1 / (2 cos θ)`.
fn butterworth_q(order: usize, pair: usize) -> f64 {
    let n = order.max(1) as f64;
    let k = pair as f64 + 1.0;
    let angle = if order.is_multiple_of(2) {
        (2.0 * k - 1.0) * std::f64::consts::PI / (2.0 * n)
    } else {
        k * std::f64::consts::PI / n
    };
    1.0 / (2.0 * angle.cos()).max(1e-9)
}

/// The cookbook Q that gives a shelf the shape its Q control has.
fn shelf_q(q: f64) -> f64 {
    SHELF_Q_OFFSET + SHELF_Q_SLOPE * (q / SHELF_Q_KNEE).ln_1p()
}

/// The filter sections the band with these values runs, for a panel drawing the response
/// curve (docs/spec/eq.md › Behavior): the type's index in [`TYPE_NAMES`] order, its Slope's in
/// [`SLOPE_NAMES`] order, the
/// frequency in Hz, the gain in decibels before Scale, the Q, the Scale factor (1 is 100 %)
/// and whether Adaptive Q is on. The first `count` of the sections are the band's filters;
/// the rest are identity. The panel multiplies the sections' magnitudes to draw the band's
/// response, so the curve is the device's own maths, never a second copy of it.
#[allow(clippy::too_many_arguments)]
pub fn band_sections(
    type_index: usize,
    slope_index: usize,
    sample_rate: f64,
    frequency: f64,
    gain_db: f64,
    q: f64,
    scale: f64,
    adaptive: bool,
) -> ([SvfCoefficients; MAX_SECTIONS], usize) {
    Kind::of(type_index as f64, slope_index as f64).sections(sample_rate, frequency, gain_db * scale, q, adaptive)
}

/// Where a band runs: on both sides of the left/right signal, on one of them, or on the mid or
/// the side of its mid/side encoding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    Stereo,
    Left,
    Right,
    Mid,
    Side,
}

impl Place {
    fn from_index(index: f64) -> Self {
        match index.round() as usize {
            1 => Self::Left,
            2 => Self::Right,
            3 => Self::Mid,
            4 => Self::Side,
            _ => Self::Stereo,
        }
    }

    /// Its index in `PLACE_NAMES`.
    fn index(self) -> usize {
        match self {
            Self::Stereo => 0,
            Self::Left => 1,
            Self::Right => 2,
            Self::Mid => 3,
            Self::Side => 4,
        }
    }

    /// Whether the band runs on the mid/side encoding rather than on left and right.
    fn mid_side(self) -> bool {
        matches!(self, Self::Mid | Self::Side)
    }

    /// Whether the band runs on channel `side` (0 left or mid, 1 right or side) of its signal.
    fn runs_on(self, side: usize) -> bool {
        match self {
            Self::Stereo => true,
            Self::Left | Self::Mid => side == 0,
            Self::Right | Self::Side => side == 1,
        }
    }
}

/// A stereo delay line of a length set when the device is built: what goes in comes out that many
/// frames later (at once with no length).
#[derive(Default)]
struct Delay {
    cells: Vec<[f32; 2]>,
    at: usize,
}

impl Delay {
    /// A line of `length` frames, silent. Allocates.
    fn new(length: usize) -> Self {
        Self { cells: vec![[0.0; 2]; length], at: 0 }
    }

    /// `input` in, the frame `length` frames ago out. Never allocates.
    fn step(&mut self, input: [f64; 2]) -> [f64; 2] {
        let length = self.cells.len();
        let Some(cell) = self.cells.get_mut(self.at) else { return input };
        let out = cell.map(f64::from);
        *cell = input.map(|v| v as f32);
        self.at = (self.at + 1) % length.max(1);
        out
    }

    fn clear(&mut self) {
        self.cells.fill([0.0; 2]);
        self.at = 0;
    }

    fn len(&self) -> usize {
        self.cells.len()
    }
}

/// What a band does with its level (docs/spec/eq.md › Dynamic and Spectral bands).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Static,
    Dynamic,
    Spectral,
}

impl Mode {
    /// The mode a band of `kind` runs for the Mode parameter: Dynamic for the types with gain,
    /// Spectral for the bell and the shelves; any other band is Static whatever it asks.
    fn of(index: f64, kind: Kind) -> Self {
        match index.round() as usize {
            1 if kind.has_gain() => Self::Dynamic,
            2 if matches!(kind, Kind::Bell | Kind::LowShelf | Kind::HighShelf) => Self::Spectral,
            _ => Self::Static,
        }
    }
}

/// One band: what it is now and its smoothed controls.
#[derive(Clone, Copy)]
struct Band {
    /// The type it runs; a new type waits until the band has faded out.
    kind: Kind,
    /// Where it runs; a new placement waits until the band has faded out, as a type does.
    place: Place,
    /// Frequency in octaves above 1 Hz, gain in dB, Q as its natural logarithm: each glides
    /// evenly in that unit.
    octave: Smoother,
    gain: Smoother,
    log_q: Smoother,
    /// How much of the band is heard: 0 bypasses it, 1 is the filter alone.
    amount: Smoother,
    /// Waiting to fade out before its type or placement changes or it stops.
    pending: bool,
    /// Whether it runs at all (on and in use, or still fading out).
    active: bool,
    sections: [SvfCoefficients; MAX_SECTIONS],
    count: usize,
    /// A band of a type with gain and no gain passes the sound unchanged, so it is skipped.
    flat: bool,
    retune_in: u32,
    /// Its mode now; a new one waits until the band has faded out, as a type does.
    mode: Mode,
    /// A Dynamic band's detector and gain computer, the gain change its filters are tuned to
    /// (dB) and its settings: range and threshold in dB, Detail 0 to 1.
    dynamics: BandDynamics,
    dynamic_db: f64,
    range: f64,
    threshold: f64,
    detail: f64,
    /// Whether its detector hears the device's key instead of the band's own sound.
    keyed: bool,
    /// Whether its threshold and its times follow the band, and its free detector range (low and
    /// high, in hertz) when the detector has one.
    auto_threshold: bool,
    auto_times: bool,
    free: Option<(f64, f64)>,
    /// Frames to the next retune of a Dynamic or Spectral band's moving gain.
    dynamic_in: u32,
}

impl Band {
    fn new() -> Self {
        Self {
            kind: Kind::Bell,
            place: Place::Stereo,
            octave: Smoother::new(0.0, 1),
            gain: Smoother::new(0.0, 1),
            log_q: Smoother::new(0.0, 1),
            amount: Smoother::new(0.0, 1),
            pending: false,
            active: false,
            sections: [SvfCoefficients::IDENTITY; MAX_SECTIONS],
            count: 0,
            flat: true,
            retune_in: 0,
            mode: Mode::Static,
            dynamics: BandDynamics::new(),
            dynamic_db: 0.0,
            range: -6.0,
            threshold: -24.0,
            detail: 0.5,
            keyed: false,
            auto_threshold: false,
            auto_times: false,
            free: None,
            dynamic_in: 0,
        }
    }

    fn controls_moving(&self) -> bool {
        !(self.octave.is_settled() && self.gain.is_settled() && self.log_q.is_settled())
    }

    /// Nothing about the band is changing.
    fn still(&self) -> bool {
        !self.pending && self.amount.is_settled() && !self.controls_moving()
    }

    /// Whether the band is heard on the mid/side encoding now.
    fn runs_mid_side(&self) -> bool {
        self.active && !self.flat && self.place.mid_side()
    }
}

pub struct Eq {
    sample_rate: f64,
    params: ParamBank<{ param::COUNT }>,
    // Keep the per-band state off the caller’s stack when a project builds its graph.
    bands: Box<[Band]>,
    /// Each band's filters for the two channels of its signal (left and right, or mid and
    /// side).
    filters: [[[Svf; MAX_SECTIONS]; 2]; BANDS],
    output: Smoother,
    scale: Smoother,
    /// The band heard alone while it is auditioned (from 0), the filter that picks out the
    /// range it works on, and how much of the output is that range (0 is the whole EQ).
    audition_band: Option<usize>,
    /// Two filters in a row for each side: the range or the detector a band heard alone plays.
    audition_filters: [[Svf; 2]; 2],
    audition_mix: Smoother,
    /// The level a band heard alone plays at, as a gain, gliding.
    audition_level: Smoother,
    /// A band to listen to next: the output fades back to the whole EQ first, then over to it.
    audition_next: Option<usize>,
    /// The input as late as the device's delay makes the output: the band heard alone is read from
    /// it, so it stays in time with the other tracks, and in the Look-ahead way the bands run on
    /// it. The key as late, for a detector heard alone. What a band removes, as late as the Linear
    /// Phase way makes the output (Delta).
    audition_delay: Delay,
    key_delay: Delay,
    delta_delay: Delay,
    /// The band heard alone's filter at its set gain, for what its moving gain removes (Delta), and
    /// what it removed this frame, left and right.
    delta_filters: [[Svf; MAX_SECTIONS]; 2],
    delta_count: usize,
    delta: [f64; 2],
    /// The Spectral bands' short-time transform while a band in use is Spectral, made when the
    /// device is built ([`Device::built`]) at its resolution and way, since they set the delay the
    /// chain compensates: in the Linear Phase way run after the filters, in the filter ways on the
    /// input, its cuts made by each Spectral band's bells.
    spectral: Option<Box<SpectralDynamics>>,
    spectral_on: bool,
    /// Each band's bells for its two channels (the filter ways), which of them sound (a bit each),
    /// and the transform's hop they were set from.
    bells: [[[Svf; BELLS]; 2]; BANDS],
    bell_mask: [u8; BANDS],
    bells_fitted: [u32; BANDS],
    /// The values the automation lanes of the bands' In Use, Type and Mode reach, by parameter
    /// index ([`Device::reachable`]): a band one of them can make Spectral needs the transform from
    /// the start, as the delay is decided when the device is built (#1747).
    reached: Vec<(usize, Vec<f64>)>,
}

impl Default for Eq {
    fn default() -> Self {
        Self::new()
    }
}

impl Eq {
    pub fn new() -> Self {
        Self::at(DEFAULT_SAMPLE_RATE)
    }

    /// The same, made for `sample_rate` (ADR 0004 › Amendment: a device is made at its rate);
    /// fails for a rate a device cannot run at. Allocates.
    pub fn with_rate(sample_rate: f64) -> Result<Self, DeviceError> {
        check_sample_rate(sample_rate).map(Self::at)
    }

    /// Everything for `sample_rate`, which has been checked.
    fn at(sample_rate: f64) -> Self {
        let mut eq = Self {
            sample_rate,
            params: ParamBank::new(&PARAMS),
            bands: vec![Band::new(); BANDS].into_boxed_slice(),
            filters: [[[Svf::default(); MAX_SECTIONS]; 2]; BANDS],
            output: Smoother::new(1.0, 1),
            scale: Smoother::new(1.0, 1),
            audition_band: None,
            audition_filters: [[Svf::default(); 2]; 2],
            audition_mix: Smoother::new(0.0, 1),
            audition_level: Smoother::new(1.0, 1),
            audition_next: None,
            audition_delay: Delay::default(),
            key_delay: Delay::default(),
            delta_delay: Delay::default(),
            delta_filters: [[Svf::default(); MAX_SECTIONS]; 2],
            delta_count: 0,
            delta: [0.0; 2],
            spectral: None,
            spectral_on: false,
            bells: [[[Svf::default(); BELLS]; 2]; BANDS],
            bell_mask: [0; BANDS],
            bells_fitted: [0; BANDS],
            reached: Vec::new(),
        };
        eq.rebuild();
        eq
    }

    /// How the Spectral bands' cuts are made, from its parameter.
    fn way(&self) -> Way {
        match self.value(param::SPECTRAL_WAY).round() as usize {
            0 => Way::LowLatency,
            1 => Way::LookAhead,
            _ => Way::LinearPhase,
        }
    }

    /// The transform's length, from its parameter.
    fn resolution(&self) -> usize {
        RESOLUTIONS.get(self.value(param::SPECTRAL_RESOLUTION).round().max(0.0) as usize).copied().unwrap_or(2048)
    }

    /// Makes the transform for the way and resolution set, while a band may be Spectral (none
    /// otherwise), and the delay ring as long as the delay; then everything else again. Allocates:
    /// off the audio thread ([`Device::built`], [`Device::prepare`]).
    fn build_spectral(&mut self) {
        self.rebuild();
        let wanted = self.spectral_on.then(|| (self.resolution(), self.way()));
        match (wanted, self.spectral.as_ref()) {
            (Some((frame, way)), Some(block)) if block.frame() == frame && block.way() == way => {}
            (Some((frame, way)), _) => {
                self.spectral = Some(Box::new(SpectralDynamics::with(self.sample_rate, frame, way)))
            }
            (None, _) => self.spectral = None,
        }
        let delay = self.latency() as usize;
        if self.audition_delay.len() != delay {
            self.audition_delay = Delay::new(delay);
            self.key_delay = Delay::new(delay);
        }
        // What a band removes runs on the bands' time; only the Linear Phase way's output is later.
        let delta_delay = if self.running_way() == Some(Way::LinearPhase) { delay } else { 0 };
        if self.delta_delay.len() != delta_delay {
            self.delta_delay = Delay::new(delta_delay);
        }
        self.rebuild();
    }

    /// The transform's way while it runs, `None` while it does not.
    fn running_way(&self) -> Option<Way> {
        self.spectral.as_ref().filter(|_| self.spectral_on).map(|block| block.way())
    }

    /// Sets each Spectral band's bells from the transform's newest fit of it (once a hop, each at
    /// its own frame of the hop): a bell that starts to sound starts from silence, one that falls
    /// silent stops. A band no longer Spectral sounds none.
    fn follow_bells(&mut self) {
        let sr = self.sample_rate;
        let Some(block) = self.spectral.as_ref() else { return };
        for band in 0..BANDS {
            let spectral = self.bands.get(band).is_some_and(|b| b.active && b.mode == Mode::Spectral);
            let (Some(bells), Some(mask), Some(seen)) =
                (self.bells.get_mut(band), self.bell_mask.get_mut(band), self.bells_fitted.get_mut(band))
            else {
                continue;
            };
            if !spectral {
                *mask = 0;
                continue;
            }
            if block.fitted(band) == *seen {
                continue;
            }
            *seen = block.fitted(band);
            let fitted = block.bells(band);
            let mut sounding = 0u8;
            for (slot, bell) in fitted.iter().enumerate() {
                if bell.gain_db.abs() < 1e-6 {
                    continue;
                }
                sounding |= 1 << slot;
                let coefficients = SvfCoefficients::bell(sr, bell.frequency.min(sr * 0.45), bell.q, bell.gain_db);
                for side in bells.iter_mut() {
                    if let Some(filter) = side.get_mut(slot) {
                        if *mask & (1 << slot) == 0 {
                            filter.reset();
                        }
                        filter.set(coefficients);
                    }
                }
            }
            *mask = sounding;
        }
    }

    fn value(&self, index: usize) -> f64 {
        self.params.get(index)
    }

    /// The values band `band`'s `field` is set to or a lane of it reaches. Never allocates.
    fn values_of(&self, band: usize, field: usize) -> impl Iterator<Item = f64> + '_ {
        let index = param::band(band, field);
        let reached =
            self.reached.iter().filter(move |(i, _)| *i == index).flat_map(|(_, values)| values.iter().copied());
        std::iter::once(self.value(index)).chain(reached)
    }

    /// Whether band `band` is Spectral while in use now, or can be once its lanes play: some value
    /// of its In Use is on while some of its Mode and Type make it Spectral. Never allocates.
    fn may_be_spectral(&self, band: usize) -> bool {
        self.values_of(band, param::IN_USE).any(|in_use| in_use >= 0.5)
            && self.values_of(band, param::MODE).any(|mode| {
                self.values_of(band, param::TYPE)
                    .any(|kind| Mode::of(mode, Kind::of(kind, DEFAULT_SLOPE as f64)) == Mode::Spectral)
            })
    }

    fn band_value(&self, band: usize, field: usize) -> f64 {
        self.value(param::band(band, field))
    }

    /// The type band `band` is set to, a cut as steep as its Slope.
    fn kind_of(&self, band: usize) -> Kind {
        Kind::of(self.band_value(band, param::TYPE), self.band_value(band, param::SLOPE))
    }

    /// Whether the band should be heard: switched on, and its slot in use.
    fn band_wanted(&self, band: usize) -> bool {
        self.band_value(band, param::ON) >= 0.5 && self.band_value(band, param::IN_USE) >= 0.5
    }

    /// Sets the band's smoothers' targets from its parameters.
    fn target_band(&mut self, band: usize) {
        let octave = self.band_value(band, param::FREQUENCY).log2() as f32;
        let gain = self.band_value(band, param::GAIN) as f32;
        let log_q = self.band_value(band, param::Q).ln() as f32;
        if let Some(b) = self.bands.get_mut(band) {
            b.octave.set_target(octave);
            b.gain.set_target(gain);
            b.log_q.set_target(log_q);
        }
    }

    /// A band's dynamics settings from its parameters: range, threshold, Detail and the
    /// follower's times, for the band and its spectral parts.
    fn configure_dynamics(&mut self, band: usize) {
        let sr = self.sample_rate;
        let range = self.band_value(band, param::RANGE);
        let threshold = self.band_value(band, param::THRESHOLD);
        let detail = self.band_value(band, param::DETAIL);
        let keyed = self.band_value(band, param::TRIGGER) >= 0.5;
        let attack = self.band_value(band, param::ATTACK);
        let release = self.band_value(band, param::RELEASE);
        let auto_threshold = self.band_value(band, param::AUTO_THRESHOLD) >= 0.5;
        let auto_times = self.band_value(band, param::AUTO_TIMES) >= 0.5;
        // A free range given the wrong way round is read the right way round.
        let (low, high) = (self.band_value(band, param::DETECT_LOW), self.band_value(band, param::DETECT_HIGH));
        let free = (self.band_value(band, param::DETECTOR) >= 0.5).then(|| (low.min(high), low.max(high)));
        if let Some(b) = self.bands.get_mut(band) {
            b.range = range;
            b.threshold = threshold;
            b.detail = detail;
            b.keyed = keyed;
            b.auto_threshold = auto_threshold;
            b.auto_times = auto_times;
            b.free = free;
            b.dynamics.set_times(attack, release, sr);
        }
    }

    /// Points a band's detector, and its spectral parts, at the range it works on now: a band
    /// pass at a bell's frequency and Q, a low pass under a low shelf's frequency, a high pass
    /// over a high shelf's, a broad band pass for a tilt; or, with a free detector, a high pass at
    /// its low edge and a low pass at its high edge. The automatic times follow the frequency.
    fn aim_dynamics(&mut self, band: usize, frequency: f64, q: f64) {
        let sr = self.sample_rate;
        let Some(b) = self.bands.get_mut(band) else { return };
        if b.mode == Mode::Static {
            return;
        }
        let top = sr * 0.45;
        let frequency = frequency.min(top);
        match b.free {
            Some((low, high)) => b.dynamics.set_detectors(
                SvfCoefficients::highpass(sr, low.min(top), DEFAULT_Q),
                SvfCoefficients::lowpass(sr, high.min(top), DEFAULT_Q),
            ),
            None => b.dynamics.set_detector(match b.kind {
                Kind::LowShelf => SvfCoefficients::lowpass(sr, frequency, DEFAULT_Q),
                Kind::HighShelf => SvfCoefficients::highpass(sr, frequency, DEFAULT_Q),
                Kind::Bell => SvfCoefficients::bandpass(sr, frequency, q),
                _ => SvfCoefficients::bandpass(sr, frequency, 0.3),
            }),
        }
        let auto_times = b.auto_times.then_some(frequency);
        b.dynamics.set_auto(b.auto_threshold, auto_times);
    }

    /// Hands a Spectral band's settings to the transform (anything else is off there).
    fn give_spectral(&mut self, band: usize, frequency: f64, q: f64) {
        let scale = f64::from(self.scale.current());
        let Some(b) = self.bands.get(band) else { return };
        let shape = match b.kind {
            Kind::LowShelf => spectral_dynamics::Shape::LowShelf,
            Kind::HighShelf => spectral_dynamics::Shape::HighShelf,
            _ => spectral_dynamics::Shape::Bell,
        };
        let place = match b.place {
            Place::Stereo => spectral_dynamics::Place::Stereo,
            Place::Left => spectral_dynamics::Place::Left,
            Place::Right => spectral_dynamics::Place::Right,
            Place::Mid => spectral_dynamics::Place::Mid,
            Place::Side => spectral_dynamics::Place::Side,
        };
        let settings = spectral_dynamics::Settings {
            on: b.active && b.mode == Mode::Spectral,
            shape,
            frequency,
            q,
            // Scale multiplies the range as it does every gain.
            range: b.range * scale,
            threshold: b.threshold,
            attack: self.band_value(band, param::ATTACK),
            release: self.band_value(band, param::RELEASE),
            density: b.detail,
            tilt: self.band_value(band, param::TILT) >= 0.5,
            place,
            keyed: b.keyed,
            auto_threshold: b.auto_threshold,
            auto_times: b.auto_times,
            soft: self.band_value(band, param::SOFT) >= 0.5,
            detect: b.free,
        };
        if let Some(block) = self.spectral.as_mut() {
            block.set(band, settings);
        }
    }

    /// Recomputes a band's filters from its smoothed controls and gives them to its filters.
    fn tune(&mut self, band: usize) {
        let sr = self.sample_rate;
        let scale = f64::from(self.scale.current());
        let adaptive = self.value(param::ADAPTIVE_Q) >= 0.5;
        let Some(b) = self.bands.get_mut(band) else {
            return;
        };
        let frequency = 2f64.powf(f64::from(b.octave.current()));
        // A Dynamic band's gain moves by its gain change; any other band's change is 0.
        let gain = (f64::from(b.gain.current()) + b.dynamic_db) * scale;
        let q = f64::from(b.log_q.current()).exp();
        let (sections, count) = b.kind.sections(sr, frequency, gain, q, adaptive);
        let was_flat = b.flat;
        b.sections = sections;
        b.count = count;
        // A band with no gain passes the sound unchanged, unless its gain can still move.
        b.flat = b.kind.has_gain() && gain.abs() < 1e-9 && b.mode == Mode::Static;
        let wakes = was_flat && !b.flat;
        if let Some(filters) = self.filters.get_mut(band) {
            for side in filters.iter_mut() {
                for (filter, c) in side.iter_mut().zip(sections) {
                    filter.set(c);
                }
            }
            if wakes {
                // Skipped while flat, its state is stale: it starts from silence, as its gain
                // rises from nothing.
                filters.iter_mut().flatten().for_each(Svf::reset);
            }
        }
        if self.audition_band == Some(band) {
            self.tune_audition();
        }
        self.aim_dynamics(band, frequency, q);
        // Every band tells the transform whether it is Spectral now, so one that stopped being
        // Spectral (or stopped) is off there too.
        self.give_spectral(band, frequency, q);
    }

    /// The band [`param::AUDITION`] names, when it names one in use.
    fn auditioned(&self) -> Option<usize> {
        let value = self.value(param::AUDITION).round();
        (value >= 1.0)
            .then(|| value as usize - 1)
            .filter(|&band| band < BANDS && self.band_value(band, param::IN_USE) >= 0.5)
    }

    /// What the band heard alone plays (`AUDITION_KIND_NAMES`): a Static band, which has no
    /// detector and removes nothing, always plays its range.
    fn audition_kind(&self) -> usize {
        let asked = self.value(param::AUDITION_KIND).round().max(0.0) as usize;
        let moving = self.audition_band.and_then(|band| self.bands.get(band)).is_some_and(|b| b.mode != Mode::Static);
        if moving { asked.min(DELTA_KIND) } else { 0 }
    }

    /// Tunes the audition filters to what the auditioned band plays. Its range: a band pass at its
    /// frequency and Q for a bell, a notch, a shelf or a tilt (without its boost or cut); for a low
    /// cut what it removes (a low pass at its frequency), for a high cut a high pass. Its detector:
    /// the filter a Dynamic band's detector hears through (a band pass at a bell's frequency and Q,
    /// a low pass under a low shelf, a high pass over a high shelf, a broad band pass for a tilt),
    /// or a free range's high pass and low pass. Delta needs none. The band's filter at its set
    /// gain is tuned too, for Delta.
    fn tune_audition(&mut self) {
        let Some(band) = self.audition_band else { return };
        let kind = self.audition_kind();
        let Some(b) = self.bands.get(band) else { return };
        let sr = self.sample_rate;
        let top = sr * 0.45;
        let frequency = 2f64.powf(f64::from(b.octave.current())).min(sr * 0.49);
        let q = f64::from(b.log_q.current()).exp();
        let stages = if kind == DETECTOR_KIND {
            match b.free {
                Some((low, high)) => (
                    SvfCoefficients::highpass(sr, low.min(top), DEFAULT_Q),
                    SvfCoefficients::lowpass(sr, high.min(top), DEFAULT_Q),
                ),
                None => (
                    match b.kind {
                        Kind::LowShelf => SvfCoefficients::lowpass(sr, frequency.min(top), DEFAULT_Q),
                        Kind::HighShelf => SvfCoefficients::highpass(sr, frequency.min(top), DEFAULT_Q),
                        Kind::Bell => SvfCoefficients::bandpass(sr, frequency.min(top), q),
                        _ => SvfCoefficients::bandpass(sr, frequency.min(top), 0.3),
                    },
                    SvfCoefficients::IDENTITY,
                ),
            }
        } else {
            let range = match b.kind {
                Kind::LowCut(_) => SvfCoefficients::lowpass(sr, frequency, DEFAULT_Q),
                Kind::HighCut(_) => SvfCoefficients::highpass(sr, frequency, DEFAULT_Q),
                Kind::Bell | Kind::Notch => SvfCoefficients::bandpass(sr, frequency, q),
                _ => SvfCoefficients::bandpass(sr, frequency, DEFAULT_Q),
            };
            (range, SvfCoefficients::IDENTITY)
        };
        for [first, second] in &mut self.audition_filters {
            first.set(stages.0);
            if stages.0 == SvfCoefficients::IDENTITY {
                first.reset();
            }
            second.set(stages.1);
            if stages.1 == SvfCoefficients::IDENTITY {
                second.reset();
            }
        }
        // Delta: the band's filter at its set gain, beside the one that moves.
        let scale = f64::from(self.scale.current());
        let adaptive = self.value(param::ADAPTIVE_Q) >= 0.5;
        let gain = f64::from(b.gain.current()) * scale;
        let (sections, count) = b.kind.sections(sr, frequency, gain, q, adaptive);
        for side in &mut self.delta_filters {
            for (index, filter) in side.iter_mut().enumerate() {
                let coefficients = if index < count {
                    sections.get(index).copied().unwrap_or(SvfCoefficients::IDENTITY)
                } else {
                    SvfCoefficients::IDENTITY
                };
                filter.set(coefficients);
                if coefficients == SvfCoefficients::IDENTITY {
                    filter.reset();
                }
            }
        }
        self.delta_count = count;
        // A Spectral band's Delta in the Linear Phase way comes from the transform.
        let spectral_delta = (kind == DELTA_KIND && b.mode == Mode::Spectral).then_some(band);
        if let Some(block) = self.spectral.as_mut() {
            block.set_delta(spectral_delta);
        }
    }

    /// What the auditioned band plays, out of the input `[l, r]` (or, for a keyed band's detector,
    /// the key), on its placement: both sides for Stereo, one side for Left or Right (the other
    /// silent), or the mid or the side alone.
    fn audition(&mut self, [l, r]: [f64; 2], place: Place) -> [f64; 2] {
        let [[left, left_two], [right, right_two]] = &mut self.audition_filters;
        let mut left = |x: f64| left_two.process(left.process(x));
        let mut right = |x: f64| right_two.process(right.process(x));
        match place {
            Place::Stereo => [left(l), right(r)],
            Place::Left => [left(l), 0.0],
            Place::Right => [0.0, right(r)],
            Place::Mid => {
                let m = left((l + r) * 0.5);
                [m, m]
            }
            Place::Side => {
                let s = right((l - r) * 0.5);
                [s, -s]
            }
        }
    }

    /// Clears the state of a band's filters.
    fn clear(&mut self, band: usize) {
        if let Some(filters) = self.filters.get_mut(band) {
            filters.iter_mut().flatten().for_each(Svf::reset);
        }
    }

    /// Every smoother, band and filter for the current sample rate and parameters, the state
    /// cleared.
    fn rebuild(&mut self) {
        let sr = self.sample_rate;
        let ramp = Smoother::ramp_frames(RAMP_SECONDS, sr);
        let fade = Smoother::ramp_frames(FADE_SECONDS, sr);
        self.output = Smoother::new(db_to_gain(self.value(param::OUTPUT) as f32), ramp);
        self.scale = Smoother::new(self.value(param::SCALE) as f32, ramp);
        self.filters = [[[Svf::default(); MAX_SECTIONS]; 2]; BANDS];
        self.audition_band = self.auditioned();
        self.audition_next = None;
        self.spectral_on = (0..BANDS).any(|band| self.may_be_spectral(band));
        if let Some(block) = self.spectral.as_mut() {
            block.reset();
        }
        self.bells = [[[Svf::default(); BELLS]; 2]; BANDS];
        self.bell_mask = [0; BANDS];
        self.bells_fitted = [0; BANDS];
        self.audition_delay.clear();
        self.key_delay.clear();
        self.delta_delay.clear();
        self.delta_filters = [[Svf::default(); MAX_SECTIONS]; 2];
        self.delta = [0.0; 2];
        self.audition_filters = [[Svf::default(); 2]; 2];
        self.audition_mix = Smoother::new(if self.audition_band.is_some() { 1.0 } else { 0.0 }, fade);
        self.audition_level = Smoother::new(db_to_gain(self.value(param::AUDITION_LEVEL) as f32), ramp);
        for band in 0..BANDS {
            let on = self.band_wanted(band);
            let kind = self.kind_of(band);
            let place = Place::from_index(self.band_value(band, param::PLACE));
            let octave = self.band_value(band, param::FREQUENCY).log2() as f32;
            let gain = self.band_value(band, param::GAIN) as f32;
            let log_q = self.band_value(band, param::Q).ln() as f32;
            let mode = Mode::of(self.band_value(band, param::MODE), kind);
            if let Some(b) = self.bands.get_mut(band) {
                *b = Band {
                    kind,
                    place,
                    mode,
                    octave: Smoother::new(octave, ramp),
                    gain: Smoother::new(gain, ramp),
                    log_q: Smoother::new(log_q, ramp),
                    amount: Smoother::new(if on { 1.0 } else { 0.0 }, fade),
                    pending: false,
                    active: on,
                    ..Band::new()
                };
            }
            self.configure_dynamics(band);
            self.tune(band);
        }
    }

    /// After a band's On, In Use, Type, Slope or Placement changed: fade it to the new state.
    fn switch_band(&mut self, band: usize) {
        let on = self.band_wanted(band);
        let kind = self.kind_of(band);
        let place = Place::from_index(self.band_value(band, param::PLACE));
        let mode = Mode::of(self.band_value(band, param::MODE), kind);
        let Some(b) = self.bands.get_mut(band) else {
            return;
        };
        if kind != b.kind || place != b.place || mode != b.mode || !on {
            // Fade out first; the new type, placement or the stop comes when it is silent.
            b.pending = true;
            b.amount.set_target(0.0);
        } else {
            b.pending = false;
            // A band that was off was not retuned while it was silent (Scale may have moved
            // since): retune it before it fades in, so it never plays with stale coefficients.
            let wakes = !b.active;
            b.active = true;
            b.amount.set_target(1.0);
            if wakes {
                self.tune(band);
            }
        }
    }

    /// A band that has faded out: takes its new type and placement, and fades in again if it
    /// is on.
    fn settle_band(&mut self, band: usize) {
        let on = self.band_wanted(band);
        let kind = self.kind_of(band);
        let place = Place::from_index(self.band_value(band, param::PLACE));
        let mode = Mode::of(self.band_value(band, param::MODE), kind);
        if let Some(b) = self.bands.get_mut(band) {
            b.pending = false;
            b.kind = kind;
            b.place = place;
            // The band is silent here, after it stopped or before a new type, placement or mode:
            // its dynamics start again at rest, so a band never fades in already moving from
            // what it heard before.
            b.mode = mode;
            b.dynamic_db = 0.0;
            b.dynamics.reset();
            b.active = on;
            if on {
                b.amount.set_target(1.0);
            }
        }
        self.clear(band);
        self.tune(band);
    }

    /// Runs the bands of one signal (left and right, or mid and side when `mid_side`) on
    /// `sides`, in band order. A Dynamic band's detector hears the sound coming into it, and its
    /// gain change retunes it every [`RETUNE_FRAMES`]; a Spectral band's own filter runs here and
    /// its dynamics in the transform after the filters.
    fn run_bands(&mut self, sides: &mut [f64; 2], key: Option<[f64; 2]>, mid_side: bool) {
        let bells_on = matches!(self.running_way(), Some(Way::LowLatency | Way::LookAhead));
        let delta_band = self.audition_band.filter(|_| self.audition_kind() == DELTA_KIND);
        for band in 0..BANDS {
            let Some(b) = self.bands.get_mut(band) else { continue };
            if !b.active || b.flat || b.place.mid_side() != mid_side {
                continue;
            }
            let listen = [b.place.runs_on(0), b.place.runs_on(1)];
            let mut retune = false;
            if b.mode != Mode::Static {
                let due = b.dynamic_in == 0;
                b.dynamic_in = if due { RETUNE_FRAMES - 1 } else { b.dynamic_in - 1 };
                if b.mode == Mode::Dynamic {
                    // A keyed band's detector hears the key (on the same part of the signal).
                    let heard = if b.keyed { key.unwrap_or(*sides) } else { *sides };
                    let change = b.dynamics.process(heard, listen, b.threshold, b.range);
                    retune = due && (change - b.dynamic_db).abs() > 0.01;
                    if retune {
                        b.dynamic_db = change;
                    }
                }
            }
            if retune {
                self.tune(band);
            }
            let Some(b) = self.bands.get_mut(band) else { continue };
            let Some(filters) = self.filters.get_mut(band) else { continue };
            let (Some(bells), Some(&mask)) = (self.bells.get_mut(band), self.bell_mask.get(band)) else { continue };
            let mask = if bells_on && b.mode == Mode::Spectral { mask } else { 0 };
            let amount = f64::from(b.amount.current());
            let removes = delta_band == Some(band);
            let mut removed = [0.0f64; 2];
            for (((side, x), chain), bells) in
                sides.iter_mut().enumerate().zip(filters.iter_mut()).zip(bells.iter_mut())
            {
                if !b.place.runs_on(side) {
                    continue;
                }
                let own = chain.iter_mut().take(b.count).fold(*x, |v, f| f.process(v));
                // A Spectral band's cuts, in the filter ways: its bells after its own filter.
                let y = bells
                    .iter_mut()
                    .enumerate()
                    .filter(|(slot, _)| mask & (1 << slot) != 0)
                    .fold(own, |v, (_, f)| f.process(v));
                // What the band heard alone removes: a Dynamic band's filter at its set gain less
                // the one that moves, a Spectral band's own filter less it with its bells.
                if removes {
                    let set = match b.mode {
                        Mode::Dynamic => self
                            .delta_filters
                            .get_mut(side)
                            .map_or(own, |delta| delta.iter_mut().take(self.delta_count).fold(*x, |v, f| f.process(v))),
                        _ => own,
                    };
                    if let Some(cell) = removed.get_mut(side) {
                        *cell = amount * (set - y);
                    }
                }
                *x += amount * (y - *x);
            }
            if removes {
                // Left and right, from the mid and side for a band on them.
                self.delta = if mid_side { [removed[0] + removed[1], removed[0] - removed[1]] } else { removed };
            }
        }
    }

    /// Each band's gain change now, in dB: a Dynamic band's; a Spectral band's deepest; 0 for a
    /// Static band.
    /// `known` is one band's live cut already read, which it takes instead of reading it again.
    fn gain_changes(&self, known: Option<(usize, &[f32; SPECTRAL_READOUTS])>) -> [f32; BANDS] {
        let deepest = |live: &[f32]| live.iter().copied().fold(0.0f32, |m, g| if g.abs() > m.abs() { g } else { m });
        std::array::from_fn(|band| {
            self.bands.get(band).map_or(0.0, |b| match b.mode {
                Mode::Static => 0.0,
                Mode::Dynamic => b.dynamic_db as f32,
                Mode::Spectral => match known {
                    Some((at, live)) if at == band => deepest(live),
                    _ => self.spectral.as_ref().map_or(0.0, |block| deepest(&block.live(band))),
                },
            })
        })
    }
}

impl Device for Eq {
    fn info(&self) -> &DeviceInfo {
        &INFO
    }

    /// Each band's gain change now, in band order, for the panel's live curve.
    fn readouts(&self) -> Option<[f32; suhina_device_api::MAX_READOUTS]> {
        // After the 24 bands, the first Spectral band's live cut (`SPECTRAL_READOUTS`), read once
        // for both.
        let first = self.bands.iter().position(|b| b.active && b.mode == Mode::Spectral);
        let live = first.and_then(|band| Some((band, self.spectral.as_ref()?.live(band))));
        let changes = self.gain_changes(live.as_ref().map(|(band, points)| (*band, points)));
        Some(std::array::from_fn(|i| match i.checked_sub(BANDS) {
            None => changes.get(i).copied().unwrap_or(0.0),
            Some(point) => live.as_ref().and_then(|(_, l)| l.get(point).copied()).unwrap_or(0.0),
        }))
    }

    /// The Spectral bands' cuts now, summed by placement: for each of `PLACE_NAMES` in turn,
    /// [`LIVE_RESPONSE_POINTS`] values over 10 Hz – 22 kHz. None while no band in use is Spectral.
    fn live_response(&self, out: &mut [f32]) -> bool {
        let Some(block) = self.spectral.as_ref().filter(|_| self.spectral_on) else { return false };
        let mut any = false;
        for (band, b) in self.bands.iter().enumerate() {
            if !(b.active && b.mode == Mode::Spectral) {
                continue;
            }
            if !any {
                out.iter_mut().for_each(|v| *v = 0.0);
                any = true;
            }
            let start = b.place.index() * LIVE_RESPONSE_POINTS;
            if let Some(points) = out.get_mut(start..start + LIVE_RESPONSE_POINTS) {
                block.add_live(band, points);
            }
        }
        any
    }

    /// Keeps what a lane of a band's In Use, Type or Mode reaches, for [`Eq::may_be_spectral`].
    fn reachable(&mut self, index: usize, values: &[f64]) {
        let field = index % param::PER_BAND;
        if index < param::OUTPUT && [param::IN_USE, param::TYPE, param::MODE].contains(&field) {
            self.reached.retain(|(i, _)| *i != index);
            self.reached.push((index, values.to_vec()));
        }
    }

    /// Makes the transform for the way and resolution set, while a band may be Spectral.
    fn built(&mut self) {
        self.build_spectral();
    }

    /// The transform's delay while a band in use is Spectral, or a lane can make one Spectral:
    /// none, its analysis window's half-sum point or the frame, by its way; none otherwise.
    fn latency(&self) -> u32 {
        self.spectral.as_ref().filter(|_| self.spectral_on).map_or(0, |block| block.latency() as u32)
    }

    /// The transform it runs, if any: its way and its frame. A band made Spectral, or a
    /// resolution changed, needs a transform built for it, which a parameter set on a running EQ
    /// does not make; in the Low Latency way the delay is none either way, so the swap reads this.
    fn build_key(&self) -> u64 {
        self.spectral.as_ref().filter(|_| self.spectral_on).map_or(0, |block| {
            let way = match block.way() {
                Way::LowLatency => 1,
                Way::LookAhead => 2,
                Way::LinearPhase => 3,
            };
            ((block.frame() as u64) << 2) | way
        })
    }

    fn prepare(&mut self, sample_rate: f64) -> Result<(), DeviceError> {
        self.sample_rate = check_sample_rate(sample_rate)?;
        // A new rate needs a new transform.
        self.spectral = None;
        self.build_spectral();
        Ok(())
    }

    fn reset(&mut self) {
        self.rebuild();
    }

    fn set_param(&mut self, index: usize, value: f64) {
        if self.params.set(index, value).is_none() {
            return;
        }
        match index {
            param::OUTPUT => self.output.set_target(db_to_gain(self.value(param::OUTPUT) as f32)),
            param::SCALE => self.scale.set_target(self.value(param::SCALE) as f32),
            param::ADAPTIVE_Q => {
                for band in 0..BANDS {
                    self.tune(band);
                }
            }
            param::AUDITION_LEVEL => {
                self.audition_level.set_target(db_to_gain(self.value(param::AUDITION_LEVEL) as f32));
            }
            param::AUDITION => {
                // A new band to listen to starts its filter from silence and fades the output
                // over to it; letting go fades back to the whole EQ.
                // Another band while one is heard fades out first and swaps at silence.
                match self.auditioned() {
                    Some(band) if self.audition_band == Some(band) => {
                        self.audition_next = None;
                        self.audition_mix.set_target(1.0);
                    }
                    Some(band) if self.audition_band.is_none() || self.audition_mix.current() == 0.0 => {
                        self.audition_next = None;
                        self.audition_filters = [[Svf::default(); 2]; 2];
                        self.delta_filters = [[Svf::default(); MAX_SECTIONS]; 2];
                        self.audition_band = Some(band);
                        self.tune_audition();
                        self.audition_mix.set_target(1.0);
                    }
                    Some(band) => {
                        self.audition_next = Some(band);
                        self.audition_mix.set_target(0.0);
                    }
                    None => {
                        self.audition_next = None;
                        self.audition_mix.set_target(0.0);
                    }
                }
            }
            param::AUDITION_KIND => {
                // Another kind of listening for the band heard: its filters start from silence.
                self.audition_filters = [[Svf::default(); 2]; 2];
                self.delta_filters = [[Svf::default(); MAX_SECTIONS]; 2];
                self.tune_audition();
            }
            _ => {
                let (band, field) = (index / param::PER_BAND, index % param::PER_BAND);
                // Deleting the band being heard alone fades back to the whole EQ, and the
                // audition is let go so a rebuild cannot bring it back.
                if field == param::IN_USE && value < 0.5 && self.audition_band == Some(band) {
                    let _ = self.params.set(param::AUDITION, 0.0);
                    self.audition_next = None;
                    self.audition_mix.set_target(0.0);
                }
                match field {
                    param::ON | param::TYPE | param::SLOPE | param::IN_USE | param::PLACE | param::MODE => {
                        self.switch_band(band)
                    }
                    param::RANGE
                    | param::THRESHOLD
                    | param::ATTACK
                    | param::RELEASE
                    | param::DETAIL
                    | param::TRIGGER
                    | param::AUTO_THRESHOLD
                    | param::AUTO_TIMES
                    | param::DETECTOR
                    | param::DETECT_LOW
                    | param::DETECT_HIGH
                    | param::TILT
                    | param::SOFT => {
                        self.configure_dynamics(band);
                        self.tune(band);
                    }
                    _ => self.target_band(band),
                }
            }
        }
    }

    fn param(&self, index: usize) -> Option<f64> {
        self.params.param(index)
    }

    fn process(&mut self, _context: &ProcessContext, buffer: &mut [f32]) {
        self.run(buffer, None);
    }

    /// The same, with the device's key: a band whose Trigger is Key hears it (a frame the key does
    /// not cover is silence, as the compressor reads it).
    fn process_keyed(&mut self, _context: &ProcessContext, key: &[f32], buffer: &mut [f32]) {
        self.run(buffer, Some(key));
    }
}

impl Eq {
    /// Every frame of `buffer`, with the device's key when it has one. Never allocates.
    fn run(&mut self, buffer: &mut [f32], key: Option<&[f32]>) {
        let keys = key.map(|k| k.as_chunks::<2>().0);
        for (index, frame) in buffer.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            let key_frame = keys.map(|k| k.get(index).map_or([0.0, 0.0], |f| [f64::from(f[0]), f64::from(f[1])]));
            // Controls: glide, retune what moved, and finish fades.
            let scale_moving = !self.scale.is_settled();
            self.scale.next_value();
            let mut mid_side = false;
            for band in 0..BANDS {
                let Some(b) = self.bands.get_mut(band) else {
                    continue;
                };
                if b.still() && !(scale_moving && b.active) {
                    mid_side |= b.runs_mid_side();
                    continue;
                }
                let moving = b.controls_moving() || (scale_moving && b.active);
                b.octave.next_value();
                b.gain.next_value();
                b.log_q.next_value();
                b.amount.next_value();
                let finished = b.pending && b.amount.is_settled() && b.amount.current() == 0.0;
                let retune = if moving {
                    let due = b.retune_in == 0;
                    b.retune_in = if due { RETUNE_FRAMES - 1 } else { b.retune_in - 1 };
                    // The last step of a glide lands on the target.
                    due || !b.controls_moving()
                } else {
                    false
                };
                if finished {
                    self.settle_band(band);
                } else if retune {
                    self.tune(band);
                }
                mid_side |= self.bands.get(band).is_some_and(Band::runs_mid_side);
            }
            let level = f64::from(self.output.next_value());
            let mix = f64::from(self.audition_mix.next_value());
            let heard_level = f64::from(self.audition_level.next_value());
            // While the transform runs the output is its delay late: the band heard alone comes
            // from the input as late, so it stays in time with the rest of the mix; in the
            // Look-ahead way the bands run on it too, while the transform hears the input as it
            // comes, so the cuts are in place when what they answer arrives.
            let way = self.running_way();
            let now = frame.map(f64::from);
            let input = self.audition_delay.step(now);
            let key_late = key_frame.map(|key| self.key_delay.step(key));
            self.delta = [0.0; 2];
            if matches!(way, Some(Way::LowLatency | Way::LookAhead)) {
                if let Some(block) = self.spectral.as_mut() {
                    block.process(now, key_frame);
                }
                self.follow_bells();
            }

            // Audio: the bands on left and right first, then, only while a mid or side band
            // runs, the mid/side encoding with its bands, decoded again.
            let mut sides = if way == Some(Way::LookAhead) { input } else { now };
            self.run_bands(&mut sides, key_frame, false);
            if mid_side {
                let [l, r] = sides;
                let mut encoded = [(l + r) * 0.5, (l - r) * 0.5];
                let key_encoded = key_frame.map(|[kl, kr]| [(kl + kr) * 0.5, (kl - kr) * 0.5]);
                self.run_bands(&mut encoded, key_encoded, true);
                let [m, s] = encoded;
                sides = [m + s, m - s];
            }
            if way == Some(Way::LinearPhase)
                && let Some(block) = self.spectral.as_mut()
            {
                sides = block.process(sides, key_frame);
            }
            let mut out = [sides[0] * level, sides[1] * level];
            // What a band removes, in time with the output: the transform's for a Spectral band in
            // the Linear Phase way, the bands' own (late as the Linear Phase output) otherwise.
            let auditioned = self.audition_band.and_then(|band| self.bands.get(band)).copied();
            let removed = self.delta_delay.step(self.delta);
            let removed = match (way, auditioned.map(|b| b.mode)) {
                (Some(Way::LinearPhase), Some(Mode::Spectral)) => {
                    self.spectral.as_ref().map_or([0.0; 2], |b| b.delta())
                }
                _ => removed,
            };
            if mix > 0.0
                && let Some(b) = auditioned
            {
                let kind = self.audition_kind();
                let heard = match kind {
                    DELTA_KIND => removed,
                    DETECTOR_KIND if b.keyed && key_late.is_some() => {
                        self.audition(key_late.unwrap_or_default(), b.place)
                    }
                    _ => self.audition(input, b.place),
                };
                for (o, h) in out.iter_mut().zip(heard) {
                    *o += mix * (h * heard_level - *o);
                }
            } else if self.audition_mix.is_settled() && mix == 0.0 {
                match self.audition_next.take() {
                    Some(band) => {
                        self.audition_filters = [[Svf::default(); 2]; 2];
                        self.delta_filters = [[Svf::default(); MAX_SECTIONS]; 2];
                        self.audition_band = Some(band);
                        self.tune_audition();
                        self.audition_mix.set_target(1.0);
                    }
                    None => {
                        self.audition_band = None;
                        if let Some(block) = self.spectral.as_mut() {
                            block.set_delta(None);
                        }
                    }
                }
            }
            frame[0] = out[0] as f32;
            frame[1] = out[1] as f32;
        }
    }
}

#[cfg(test)]
mod golden_tests;
pub mod panel;
#[cfg(test)]
mod tests;
