// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Every built-in effect or instrument by its stable id (ADR 0004): what the model stores as
//! `DeviceKind::Builtin(id)` turns into a running device here. The engine builds device chains
//! through this crate; front ends list what can be added.

use std::any::Any;
use std::collections::{HashMap, HashSet};
use std::path::Path;
#[cfg(test)]
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};

use suhina_device_api::{Device, DeviceError, DeviceInfo, ParamInfo, ParamKind};
use suhina_device_sdk::DeviceSdkError;
use suhina_device_sdk::builtin::{self, Layout, Panel};
use suhina_device_sdk::ui::{UiExpression, UiValue, Widget};

mod instrument_preset;
pub use instrument_preset::{
    InstrumentPreset, MAX_PRESET_MODEL_BYTES, MAX_PRESET_SAMPLE_BYTES, PRESET_MODEL_FILE, PresetModel, PresetSample,
    PresetSourceScope, portable_relative_path,
};
pub use suhina_dsp::modal::profile::ModalProfile;

/// One built-in device: everything the rest of Suhina asks the registry about it, in one row
/// (#764 › 9). [`DEVICES`], [`create`], [`layout`], [`panel`] and [`is_file_device`] read this
/// table, so a new device is one row here.
pub struct Entry {
    pub info: &'static DeviceInfo,
    /// A new device at its defaults, made for a sample rate.
    make: fn(f64) -> Result<Box<dyn Device>, DeviceError>,
    /// Where its panel's layout comes from.
    layout: LayoutSource,
    /// The file it runs, whose path its `Device::state` holds (docs/spec/nam-amp-and-cab.md), and
    /// how it is read: the rest of Suhina loads a device's file through this, never by the
    /// device's id (#763 › 5).
    pub file: Option<FileKind>,
}

/// A file as its device read it: only that device knows what it holds.
type AssetData = dyn Any + Send + Sync;

/// What a device that runs a file reads, and how. Every function runs off the audio thread.
pub struct FileKind {
    /// The file's extension, lower case and without the dot. A path with another extension is
    /// refused before it is read, so a project cannot point the device at some other file.
    pub extension: &'static str,
    /// Reads and checks the file at `path` for an engine running at `rate` Hz.
    read: fn(&Path, u32) -> Result<Arc<AssetData>, String>,
    /// Reads and checks the pack's bytes ([ADR 0036] › the starter pack), the same parse the
    /// path form gave them.
    read_bytes: fn(&[u8], u32) -> Result<Arc<AssetData>, String>,
    /// The library folder the pack unpacks beside ([ADR 0036] › the library): "Amp models" for
    /// the Amp Modeler, "Cabinets" for the Cab Loader.
    pub library_folder: &'static str,
    /// The old defaults' folder the device's files may still be named by, before the library's
    /// move emptied it into `library_folder` ([ADR 0036] › 4): "NAM models" for the Amp
    /// Modeler, "IRs" for the Cab Loader, none for a device that ran no files then.
    pub legacy_folder: Option<&'static str>,
    /// What a panel calls the loaded file at `path`.
    name: fn(&Path, &AssetData) -> Option<String>,
    /// A new device at its defaults, running the file, made for a sample rate.
    make: fn(&AssetData, f64) -> Option<Box<dyn Device>>,
}

/// Where a device's panel layout comes from (ADR 0021 › Amendment: device panels).
enum LayoutSource {
    /// None: the generated parameter list.
    Generated,
    /// `devices/<name>/panel.json`.
    Json(&'static str),
    /// `devices/<name>/panel.json` with the image files its compact canvas draws, by asset id:
    /// kept as files beside it (with their provenance) rather than as base64 in the JSON, and
    /// embedded into the canvas's assets as the layout loads.
    JsonWithImages(&'static str, &'static [(&'static str, &'static [u8])]),
    /// Built in Rust by the device crate.
    Rust(fn() -> Layout),
}

/// The built-in effects, instruments and MIDI effects, in the order a device browser lists them.
pub const ENTRIES: [Entry; 28] = [
    Entry {
        info: &suhina_device_instrument::INFO,
        make: |rate| boxed(suhina_device_instrument::Instrument::with_rate(rate)),
        layout: LayoutSource::Rust(suhina_device_instrument::panel::layout),
        file: None,
    },
    Entry {
        info: &suhina_device_fm_synth::INFO,
        make: |rate| boxed(suhina_device_fm_synth::FmSynth::with_rate(rate)),
        layout: LayoutSource::Json(include_str!("../../../devices/fm-synth/panel.json")),
        file: None,
    },
    Entry {
        info: &suhina_device_subtractive::INFO,
        make: |rate| boxed(suhina_device_subtractive::Subtractive::with_rate(rate)),
        layout: LayoutSource::Rust(suhina_device_subtractive::layout),
        file: None,
    },
    Entry {
        info: &suhina_device_violin::INFO,
        make: |rate| boxed(suhina_device_violin::Violin::with_rate(rate)),
        layout: LayoutSource::Rust(suhina_device_violin::layout),
        file: None,
    },
    Entry {
        info: &suhina_device_viola::INFO,
        make: |rate| boxed(suhina_device_viola::Viola::with_rate(rate)),
        layout: LayoutSource::Rust(suhina_device_viola::layout),
        file: None,
    },
    Entry {
        info: &suhina_device_cello::INFO,
        make: |rate| boxed(suhina_device_cello::Cello::with_rate(rate)),
        layout: LayoutSource::Rust(suhina_device_cello::layout),
        file: None,
    },
    Entry {
        info: &suhina_device_double_bass::INFO,
        make: |rate| boxed(suhina_device_double_bass::DoubleBass::with_rate(rate)),
        layout: LayoutSource::Rust(suhina_device_double_bass::layout),
        file: None,
    },
    Entry {
        info: &suhina_device_sampler::INFO,
        make: |rate| boxed(suhina_device_sampler::Sampler::with_rate(rate)),
        layout: LayoutSource::Rust(suhina_device_sampler::layout),
        file: None,
    },
    Entry {
        info: &suhina_device_drum_synth::INFO,
        make: |rate| boxed(suhina_device_drum_synth::DrumSynth::with_rate(rate)),
        layout: LayoutSource::Rust(suhina_device_drum_synth::layout),
        file: None,
    },
    Entry {
        info: &suhina_device_utility::INFO,
        make: |rate| boxed(suhina_device_utility::Utility::with_rate(rate)),
        layout: LayoutSource::Json(include_str!("../../../devices/utility/panel.json")),
        file: None,
    },
    Entry {
        info: &suhina_device_auto_pan::INFO,
        make: |rate| boxed(suhina_device_auto_pan::AutoPan::with_rate(rate)),
        layout: LayoutSource::Json(include_str!("../../../devices/auto-pan/panel.json")),
        file: None,
    },
    Entry {
        info: &suhina_device_lfo::INFO,
        make: |rate| boxed(suhina_device_lfo::LfoDevice::with_rate(rate)),
        layout: LayoutSource::Json(include_str!("../../../devices/lfo/panel.json")),
        file: None,
    },
    Entry {
        info: &suhina_device_dj_eq::INFO,
        make: |rate| boxed(suhina_device_dj_eq::DjEq::with_rate(rate)),
        layout: LayoutSource::Json(include_str!("../../../devices/dj-eq/panel.json")),
        file: None,
    },
    Entry {
        info: &suhina_device_eq::INFO,
        make: |rate| boxed(suhina_device_eq::Eq::with_rate(rate)),
        layout: LayoutSource::Rust(suhina_device_eq::panel::layout),
        file: None,
    },
    Entry {
        info: &suhina_device_vinyl_distortion::INFO,
        make: |rate| boxed(suhina_device_vinyl_distortion::VinylDistortion::with_rate(rate)),
        layout: LayoutSource::Json(include_str!("../../../devices/vinyl-distortion/panel.json")),
        file: None,
    },
    Entry {
        info: &suhina_device_overdrive::INFO,
        make: |rate| boxed(suhina_device_overdrive::Overdrive::with_rate(rate)),
        layout: LayoutSource::Json(include_str!("../../../devices/overdrive/panel.json")),
        file: None,
    },
    Entry {
        info: &suhina_device_saturator::INFO,
        make: |rate| boxed(suhina_device_saturator::Saturator::with_rate(rate)),
        layout: LayoutSource::Generated,
        file: None,
    },
    Entry {
        info: &suhina_device_lion::INFO,
        make: |rate| boxed(suhina_device_lion::Lion::with_rate(rate)),
        layout: LayoutSource::Rust(suhina_device_lion::panel::layout),
        file: None,
    },
    Entry {
        info: &suhina_device_drum_enhancer::INFO,
        make: |rate| boxed(suhina_device_drum_enhancer::DrumEnhancer::with_rate(rate)),
        layout: LayoutSource::Rust(suhina_device_drum_enhancer::panel::layout),
        file: None,
    },
    Entry {
        info: &suhina_device_compressor::INFO,
        make: |rate| boxed(suhina_device_compressor::Compressor::with_rate(rate)),
        layout: LayoutSource::Rust(suhina_device_compressor::panel::layout),
        file: None,
    },
    Entry {
        info: &suhina_device_bus_compressor::INFO,
        make: |rate| boxed(suhina_device_bus_compressor::BusCompressor::with_rate(rate)),
        layout: LayoutSource::Rust(suhina_device_bus_compressor::layout),
        file: None,
    },
    Entry {
        info: &suhina_device_multiband::INFO,
        make: |rate| boxed(suhina_device_multiband::Multiband::with_rate(rate)),
        layout: LayoutSource::Json(include_str!("../../../devices/multiband/panel.json")),
        file: None,
    },
    Entry {
        info: &suhina_device_limiter::INFO,
        make: |rate| boxed(suhina_device_limiter::Limiter::with_rate(rate)),
        layout: LayoutSource::Json(include_str!("../../../devices/limiter/panel.json")),
        file: None,
    },
    Entry {
        info: &suhina_device_nam_amp_modeler::INFO,
        make: |rate| boxed(suhina_device_nam_amp_modeler::NamAmp::with_rate(rate)),
        layout: LayoutSource::JsonWithImages(
            include_str!("../../../devices/nam-amp-modeler/panel.json"),
            &[
                ("background-dark", include_bytes!("../../../devices/nam-amp-modeler/panel/background-dark.jpg")),
                ("background-light", include_bytes!("../../../devices/nam-amp-modeler/panel/background-light.jpg")),
                ("knob", include_bytes!("../../../devices/nam-amp-modeler/panel/knob.png")),
            ],
        ),
        file: Some(FileKind {
            extension: "nam",
            read: read_nam,
            read_bytes: read_nam_bytes,
            library_folder: "Amp models",
            legacy_folder: Some("NAM models"),
            name: nam_name,
            make: make_nam,
        }),
    },
    Entry {
        info: &suhina_device_nam_cab_loader::INFO,
        make: |rate| boxed(suhina_device_nam_cab_loader::CabLoader::with_rate(rate)),
        layout: LayoutSource::JsonWithImages(
            include_str!("../../../devices/nam-cab-loader/panel.json"),
            &[
                ("background-dark", include_bytes!("../../../devices/nam-cab-loader/panel/background-dark.jpg")),
                ("background-light", include_bytes!("../../../devices/nam-cab-loader/panel/background-light.jpg")),
                ("knob", include_bytes!("../../../devices/nam-cab-loader/panel/knob.png")),
            ],
        ),
        file: Some(FileKind {
            extension: "wav",
            read: read_ir,
            read_bytes: read_ir_bytes,
            library_folder: "Cabinets",
            legacy_folder: Some("IRs"),
            name: ir_name,
            make: make_cab,
        }),
    },
    Entry {
        info: &suhina_device_delay::INFO,
        make: |rate| boxed(suhina_device_delay::Delay::with_rate(rate)),
        layout: LayoutSource::Json(include_str!("../../../devices/delay/panel.json")),
        file: None,
    },
    Entry {
        info: &suhina_device_reverb::INFO,
        make: |rate| boxed(suhina_device_reverb::Reverb::with_rate(rate)),
        layout: LayoutSource::Json(include_str!("../../../devices/reverb/panel.json")),
        file: None,
    },
    Entry {
        info: &suhina_device_pitch::INFO,
        make: |rate| boxed(suhina_device_pitch::Pitch::with_rate(rate)),
        layout: LayoutSource::Json(include_str!("../../../devices/pitch/panel.json")),
        file: None,
    },
];

/// What each entry is, in the order of [`ENTRIES`].
pub const DEVICES: [&DeviceInfo; ENTRIES.len()] = {
    let mut out = [ENTRIES[0].info; ENTRIES.len()];
    let mut i = 0;
    while i < ENTRIES.len() {
        out[i] = ENTRIES[i].info;
        i += 1;
    }
    out
};

fn entry(id: &str) -> Option<&'static Entry> {
    ENTRIES.iter().find(|entry| entry.info.id == id)
}

/// What the device with this id is, or `None` for an unknown id.
pub fn info(id: &str) -> Option<&'static DeviceInfo> {
    entry(id).map(|entry| entry.info)
}

/// One device's layout and dial plan, each worked out on its first read.
struct CachedDevice {
    layout: OnceLock<Option<Result<Layout, DeviceSdkError>>>,
    plan: OnceLock<DialPlan>,
}

impl CachedDevice {
    const fn new() -> Self {
        Self { layout: OnceLock::new(), plan: OnceLock::new() }
    }
}

/// What a device's panel gives a controller, worked out once per id: its native dials in the
/// panel's order, and the continuous parameters the panel does not place, in parameter order.
struct DialPlan {
    controls: Vec<DialControl>,
    /// The continuous and whole-number parameters no native dial names, in parameter order.
    unplaced: Vec<&'static str>,
    /// Every parameter by id, for a reading's own values and for the defaults it leaves out.
    params: HashMap<&'static str, &'static ParamInfo>,
}

/// A page dial's place in its panel: its top, height and left, with its index in the plan.
type PlacedDial = (f32, f32, f32, usize);

/// One native dial control, with what a reading needs from it.
struct DialControl {
    id: &'static str,
    visible_when: Option<UiValue>,
    /// Its place among the page's dials in reading order; `None` for every other control.
    page_rank: Option<usize>,
}

/// Every layout and dial plan, worked out once while Suhina runs: a controller's subscription
/// reads a device's dials on every look, and the FM Synth's panel is 4.4 MB. What a reading
/// changes — the page and operator a panel shows — stays outside the plan.
struct LayoutCache {
    cells: OnceLock<Vec<CachedDevice>>,
    #[cfg(test)]
    parses: AtomicUsize,
    #[cfg(test)]
    computes: AtomicUsize,
}

impl LayoutCache {
    const fn new() -> Self {
        Self {
            cells: OnceLock::new(),
            #[cfg(test)]
            parses: AtomicUsize::new(0),
            #[cfg(test)]
            computes: AtomicUsize::new(0),
        }
    }

    /// The entry and cache cell of `id`, made on the first call; `None` for an unknown id.
    fn row(&self, id: &str) -> Option<(&'static Entry, &CachedDevice)> {
        let index = ENTRIES.iter().position(|entry| entry.info.id == id)?;
        let entry = ENTRIES.get(index)?;
        let cells = self.cells.get_or_init(|| (0..ENTRIES.len()).map(|_| CachedDevice::new()).collect());
        Some((entry, cells.get(index)?))
    }

    /// The layout of `id`, parsed on its first call and borrowed afterwards; `None` for an
    /// unknown id or a device whose panel is generated.
    fn get(&self, id: &str) -> Option<&Result<Layout, DeviceSdkError>> {
        let (entry, cached) = self.row(id)?;
        cached
            .layout
            .get_or_init(|| {
                #[cfg(test)]
                self.parses.fetch_add(1, Ordering::Relaxed);
                parse_layout(entry)
            })
            .as_ref()
    }

    /// The dial plan of `id`, worked out on its first call beside the layout.
    fn plan(&self, id: &str) -> Option<&DialPlan> {
        let (entry, cached) = self.row(id)?;
        Some(cached.plan.get_or_init(|| {
            #[cfg(test)]
            self.computes.fetch_add(1, Ordering::Relaxed);
            dial_plan(self, entry)
        }))
    }

    #[cfg(test)]
    fn parses(&self) -> usize {
        self.parses.load(Ordering::Relaxed)
    }

    #[cfg(test)]
    fn computes(&self) -> usize {
        self.computes.load(Ordering::Relaxed)
    }
}

/// The layout `entry` names, from its own source.
fn parse_layout(entry: &'static Entry) -> Option<Result<Layout, DeviceSdkError>> {
    match entry.layout {
        LayoutSource::Generated => None,
        LayoutSource::Json(text) => Some(Layout::from_json(text)),
        LayoutSource::JsonWithImages(text, images) => Some(with_images(text, images)),
        LayoutSource::Rust(make) => Some(Ok(make())),
    }
}

static LAYOUTS: LayoutCache = LayoutCache::new();

/// The layout of the device with this id, when it has one (ADR 0021 › Amendment: device panels
/// for built-in devices): the `.sd` UI part only, its parameters named by id. A device crate
/// gives it in Rust, or as `devices/<name>/panel.json`. Parsed once per id while Suhina runs;
/// the reference is shared, so a reading does not parse it again.
pub fn layout(id: &str) -> Option<&'static Result<Layout, DeviceSdkError>> {
    LAYOUTS.get(id)
}

/// A built-in device's dials as parameter ids, in its panel's reading order: the compact panel's
/// `Knob` and `Dial` controls bound to a continuous or whole-number parameter, left to right and
/// top to bottom, then every continuous or whole-number parameter the panel does not place, in
/// parameter order (the panel's own `panel.page` and `panel.op` are not dials). For Subtractive
/// the unplaced parameters are instead taken from its expanded panel: the remaining dial and
/// numeric controls in its ten quadrants (five columns by two rows), top row left to right then
/// bottom row left to right, row-major inside each quadrant, in one fixed order. A device with no
/// layout follows its parameter order alone. The selection reading gives this to a controller, so
/// its knobs follow the panel's layout, not the parameter order. Worked out once per id while
/// Suhina runs, beside the cached layout.
pub fn dials(id: &str) -> Vec<String> {
    dials_with(id, &[])
}

/// [`dials`] with the reading's values: the page and operator the panel shows (the hidden
/// `panel.page` and `panel.op` parameters) and the model a page's dials follow (the FM Synth's
/// ADSR or Rates envelope) choose which dials come first. The other pages' dials follow in the
/// panel's order, then the parameters the panel does not place. A controller follows the
/// reading, so a page or operator change in the window moves its dials with it.
pub fn dials_with(id: &str, values: &[(String, f64)]) -> Vec<String> {
    dials_in(&LAYOUTS, id, values)
}

/// Whether the built-in device with this id supports mapping its controller dials: a persisted
/// order of enabled parameters edited on the device. Subtractive is the first device with it.
pub fn parameter_map_supported(id: &str) -> bool {
    id == suhina_device_subtractive::INFO.id
}

/// The dial-capable parameters of a built-in device, in its default panel order, for editing its
/// parameter map. Empty for a device that does not support parameter maps.
pub fn dial_candidates(id: &str) -> Vec<String> {
    if parameter_map_supported(id) { dials(id) } else { Vec::new() }
}

/// Applies a persisted parameter map to a device's default `candidates`: only the mapped ids are
/// kept, in map order, and ids outside the candidates or repeated are ignored.
pub fn mapped_dials(candidates: &[String], map: &[String]) -> Vec<String> {
    let mut seen = HashSet::new();
    map.iter()
        .filter(|id| candidates.iter().any(|candidate| candidate == *id) && seen.insert(id.as_str()))
        .cloned()
        .collect()
}

/// [`dials_with`] with a device's persisted parameter map, when it has one: the mapped enabled
/// parameters in their map order, limited to the device's dial candidates. Devices without a map
/// (or that do not support one) keep the panel's own order.
pub fn dials_with_map(id: &str, values: &[(String, f64)], map: Option<&[String]>) -> Vec<String> {
    let dials = dials_with(id, values);
    match map.filter(|_| parameter_map_supported(id)) {
        Some(map) => mapped_dials(&dials, map),
        None => dials,
    }
}

/// [`dials_with`] against a cache: a test passes its own, so the parse and compute counters
/// cannot be warmed by another test.
fn dials_in(cache: &LayoutCache, id: &str, values: &[(String, f64)]) -> Vec<String> {
    let Some(plan) = cache.plan(id) else { return Vec::new() };
    // The reading repeats a parameter's value at the end when it changed, so the last one wins.
    let reading: HashMap<&str, f64> = values.iter().map(|(key, value)| (key.as_str(), *value)).collect();
    let value = |id: &str| -> f64 {
        reading.get(id).copied().or_else(|| plan.params.get(id).map(|param| param.default)).unwrap_or(0.0)
    };
    let parameter = |id: &str, normalized: bool| -> f64 {
        let Some(param) = plan.params.get(id) else { return 0.0 };
        if normalized { param.to_normalized(value(id)) } else { value(id) }
    };
    let (page, op) = (value("panel.page"), value("panel.op"));
    let visible = |control: &DialControl| -> bool {
        control.visible_when.as_ref().is_none_or(|condition| {
            condition.evaluate(&|id, normalized, _log| {
                if id == "panel.page" {
                    page
                } else if id == "panel.op" {
                    op
                } else {
                    parameter(id, normalized)
                }
            }) > 0.0
        })
    };
    let mut page_dials: Vec<(usize, &'static str)> = Vec::new();
    let mut always: Vec<&'static str> = Vec::new();
    let mut rest: Vec<&'static str> = Vec::new();
    for control in &plan.controls {
        if visible(control) {
            if let Some(rank) = control.page_rank {
                page_dials.push((rank, control.id));
            } else {
                always.push(control.id);
            }
        } else {
            rest.push(control.id);
        }
    }
    page_dials.sort_by_key(|(rank, _)| *rank);
    let mut dials = Vec::new();
    let mut seen = HashSet::new();
    for (_, id) in page_dials {
        if seen.insert(id) {
            dials.push(id.to_string());
        }
    }
    for id in always.into_iter().chain(rest).chain(plan.unplaced.iter().copied()) {
        if seen.insert(id) {
            dials.push(id.to_string());
        }
    }
    dials
}

/// Whether `entry` takes its controller dials beyond the compact panel from the expanded panel's
/// leftover controls, quadrant by quadrant (row-major inside each). Subtractive is the first
/// device to use this order; the other built-ins keep their compact dials followed by unplaced
/// parameters in parameter order.
fn expanded_dial_order(entry: &'static Entry) -> bool {
    entry.info.id == "subtractive"
}

/// Orders `placed` controls row-major across one canvas: top to bottom, then left to right within
/// a row. A row is the controls whose tops lie within the height of its first, so a short field
/// beside a tall dial is read with it.
fn row_major<T>(mut placed: Vec<(f32, f32, f32, T)>) -> Vec<T> {
    struct Row<T> {
        top: f32,
        height: f32,
        cells: Vec<(f32, T)>,
    }
    placed.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.2.total_cmp(&b.2)));
    let mut rows: Vec<Row<T>> = Vec::new();
    for (top, height, left, item) in placed {
        match rows.last_mut() {
            Some(row) if top - row.top <= row.height => row.cells.push((left, item)),
            _ => rows.push(Row { top, height, cells: vec![(left, item)] }),
        }
    }
    let mut out = Vec::new();
    for mut row in rows {
        row.cells.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (_, item) in row.cells {
            out.push(item);
        }
    }
    out
}

/// The plan `entry`'s panel gives a reading: its native dials, the page's in reading order, then
/// Subtractive's expanded leftover controls in row-major order, and any continuous parameters not
/// placed, in parameter order ([`dials`]).
fn dial_plan(cache: &LayoutCache, entry: &'static Entry) -> DialPlan {
    let info = entry.info;
    let params = info.params.iter().map(|param| (param.id.as_ref(), param)).collect();
    let mut controls = Vec::new();
    let mut page: Vec<PlacedDial> = Vec::new();
    if let Some(Ok(layout)) = cache.get(&info.id)
        && let Some(ui) = &layout.ui
    {
        for control in &ui.controls {
            // Only the native dial widgets are a controller's dials; a host-drawn bar or number
            // field is the panel's own, and the operator table's cells are not dials.
            if !matches!(control.widget, Some(Widget::Knob { .. } | Widget::Dial { .. })) {
                continue;
            }
            let Some(id) = control.x.as_ref().or(control.y.as_ref()).map(|binding| binding.parameter.as_str()) else {
                continue;
            };
            let Some(param) = info.params.iter().find(|p| p.id == id) else { continue };
            if !matches!(param.kind, ParamKind::Continuous(_) | ParamKind::Integer) {
                continue;
            }
            let mut visible_when = control.visible_when.clone();
            if expanded_dial_order(entry)
                && let Some(condition) = &visible_when
            {
                // Subtractive's compact controls show only the active rate-mode field by default;
                // keep only the default-visible one here and leave the others to the expanded
                // panel's fixed quadrant order, so this device's dials never reorder with a mode.
                let defaults =
                    |id: &str, _: bool, _: bool| info.params.iter().find(|p| p.id == id).map_or(0.0, |p| p.default);
                if condition.evaluate(&defaults) <= 0.0 {
                    continue;
                }
                visible_when = None;
            }
            // A control whose visibility reads the page or the operator is the page's own; one
            // that stays on every page (the LFO, filter, Spread and Volume dials) follows it.
            let page_only = visible_when.as_ref().is_some_and(reads_panel_state);
            if page_only {
                page.push((control.bounds[1], control.bounds[3], control.bounds[0], controls.len()));
            }
            controls.push(DialControl { id: param.id.as_ref(), visible_when, page_rank: None });
        }
    }
    // The page's dials read left to right and top to bottom.
    for (rank, index) in row_major(page).into_iter().enumerate() {
        if let Some(control) = controls.get_mut(index) {
            control.page_rank = Some(rank);
        }
    }
    if expanded_dial_order(entry)
        && let Some(Ok(layout)) = cache.get(&info.id)
        && let Some(expanded) = &layout.expanded
    {
        let mut seen: HashSet<&str> = controls.iter().map(|control| control.id).collect();
        // Subtractive's expanded panel is ten quadrants: five sections across each of two rows.
        // Keep every quadrant together before moving to the next.
        let cell_width = (expanded.size[0] / 5.0).max(1.0);
        let cell_height = (expanded.size[1] / 2.0).max(1.0);
        let mut quadrants: [Vec<(f32, f32, f32, &'static str)>; 10] = std::array::from_fn(|_| Vec::new());
        for control in &expanded.controls {
            if !matches!(
                control.widget,
                Some(Widget::Knob { .. } | Widget::Dial { .. } | Widget::Number { .. } | Widget::Stepper { .. })
            ) {
                continue;
            }
            let Some(id) = control.x.as_ref().or(control.y.as_ref()).map(|binding| binding.parameter.as_str()) else {
                continue;
            };
            let Some(param) = info.params.iter().find(|p| p.id == id) else { continue };
            if !matches!(param.kind, ParamKind::Continuous(_) | ParamKind::Integer) {
                continue;
            }
            if !seen.insert(param.id.as_ref()) {
                continue;
            }
            let [x, y, w, h] = control.bounds;
            let column = ((x + w * 0.5) / cell_width).floor().clamp(0.0, 4.0) as usize;
            let row = ((y + h * 0.5) / cell_height).floor().clamp(0.0, 1.0) as usize;
            if let Some(quadrant) = quadrants.get_mut(row * 5 + column) {
                quadrant.push((y, h, x, param.id.as_ref()));
            }
        }
        // The expanded leftovers keep one fixed order regardless of the mode fields they show.
        for quadrant in quadrants {
            for id in row_major(quadrant) {
                controls.push(DialControl { id, visible_when: None, page_rank: None });
            }
        }
    }
    let unplaced = info
        .params
        .iter()
        .filter(|param| matches!(param.kind, ParamKind::Continuous(_) | ParamKind::Integer))
        .map(|param| param.id.as_ref())
        .filter(|id| *id != "panel.page" && *id != "panel.op")
        .filter(|id| !controls.iter().any(|control| control.id == *id))
        .collect();
    DialPlan { controls, unplaced, params }
}

/// Whether a visibility condition reads the page the panel shows or the selected operator:
/// such a control is the page's own rather than one that stays on every page.
fn reads_panel_state(value: &UiValue) -> bool {
    match value {
        UiValue::Number(_) => false,
        UiValue::Expression(expression) => match expression.as_ref() {
            UiExpression::Parameter { parameter, .. } => parameter == "panel.page" || parameter == "panel.op",
            UiExpression::Add { a, b }
            | UiExpression::Multiply { a, b }
            | UiExpression::Equal { a, b }
            | UiExpression::Min { a, b }
            | UiExpression::Max { a, b }
            | UiExpression::Wave { shape: a, cycles: b } => reads_panel_state(a) || reads_panel_state(b),
            UiExpression::Readout { .. } => false,
            UiExpression::Exp { value }
            | UiExpression::Log { value }
            | UiExpression::Sin { value }
            | UiExpression::Cos { value } => reads_panel_state(value),
        },
    }
}

/// The layout in `text` with `images` added to its compact canvas's assets.
fn with_images(text: &str, images: &[(&str, &[u8])]) -> Result<Layout, DeviceSdkError> {
    let mut layout = Layout::from_json(text)?;
    let Some(ui) = layout.ui.as_mut() else {
        return Err(DeviceSdkError("a layout's images need its compact canvas".into()));
    };
    for (id, bytes) in images {
        ui.assets.push(suhina_device_sdk::ui::ImageAsset::from_bytes(*id, bytes)?);
    }
    Ok(layout)
}

/// The ids of the devices whose layout is a `panel.json`, with its text.
pub fn layout_files() -> impl Iterator<Item = (&'static str, &'static str)> {
    ENTRIES.iter().filter_map(|entry| match entry.layout {
        LayoutSource::Json(text) | LayoutSource::JsonWithImages(text, _) => Some((&*entry.info.id, text)),
        LayoutSource::Generated | LayoutSource::Rust(_) => None,
    })
}

/// What a device just added to a project starts with beside its parameters' defaults.
pub fn new_device_params(id: &str) -> &'static [(&'static str, f64)] {
    if id == suhina_device_fm_synth::INFO.id {
        &suhina_device_fm_synth::params::NEW_DEVICE
    } else if id == suhina_device_eq::INFO.id {
        &suhina_device_eq::NEW_DEVICE
    } else if id == suhina_device_instrument::INFO.id {
        &[("model_revision", suhina_device_instrument::MODEL_REVISION as f64)]
    } else if id == suhina_device_violin::INFO.id {
        &suhina_device_violin::params::NEW_DEVICE
    } else if id == suhina_device_cello::INFO.id {
        &suhina_device_cello::params::NEW_DEVICE
    } else if id == suhina_device_viola::INFO.id {
        &suhina_device_viola::params::NEW_DEVICE
    } else if id == suhina_device_double_bass::INFO.id {
        &suhina_device_double_bass::params::NEW_DEVICE
    } else {
        &[]
    }
}

/// New values for a device's randomizer from its current `values`, in parameter order: which
/// parameters change and to what. `None` for a device without a randomizer.
pub fn randomize(id: &str, values: &[f64], seed: Option<u32>, amount: Option<f64>) -> Option<Vec<(usize, f64)>> {
    (id == suhina_device_fm_synth::INFO.id).then(|| suhina_device_fm_synth::random::randomize(values, seed, amount))
}

/// The layouts that do not load, by device id with the reason: such a device shows the generated
/// parameter list instead, so the app writes these to its log at start.
pub fn layout_errors() -> Vec<(&'static str, String)> {
    DEVICES
        .iter()
        .filter_map(|info| {
            let id: &'static str = &info.id;
            match layout(id)? {
                Err(e) => Some((id, e.to_string())),
                Ok(layout) => layout.panel(info).err().map(|e| (id, e.to_string())),
            }
        })
        .collect()
}

/// The panel of the device with this id: its parameters from its `DeviceInfo`, laid out by its
/// layout, or the generated parameter list when it has none or its layout does not load.
/// Made once per id while Suhina runs, off the audio thread. `None` for an unknown id.
pub fn panel(id: &str) -> Option<&'static Panel> {
    /// Every device's panel, in the order of [`DEVICES`].
    static PANELS: OnceLock<Vec<Panel>> = OnceLock::new();
    let index = DEVICES.iter().position(|info| info.id == id)?;
    PANELS
        .get_or_init(|| {
            DEVICES
                .iter()
                .map(|info| {
                    layout(&info.id)
                        .and_then(|result| result.as_ref().ok())
                        .and_then(|layout| layout.panel(info).ok())
                        .unwrap_or_else(|| builtin::generated(info))
                })
                .collect()
        })
        .get(index)
}

/// A new device with this id at its defaults, made for `rate` (ADR 0004 › Amendment: a device
/// is made at its rate), or `None` for an unknown id or a rate a device cannot run at.
/// Allocates: call it off the audio thread.
pub fn create(id: &str, rate: f64) -> Option<Box<dyn Device>> {
    entry(id).and_then(|entry| (entry.make)(rate).ok())
}

/// A device a crate's `with_rate` made, as the registry hands it out.
fn boxed<D: Device + 'static>(made: Result<D, DeviceError>) -> Result<Box<dyn Device>, DeviceError> {
    made.map(|device| Box::new(device) as Box<dyn Device>)
}

pub use suhina_device_sdk::{DeviceAsset, DeviceFactory, Devices};

/// What a panel calls the file `asset` holds, read from `path`: a NAM model's own name (its
/// metadata), an IR's file stem.
pub fn asset_name(asset: &DeviceAsset, path: &Path) -> Option<String> {
    file_kind(asset.device()).and_then(|file| (file.name)(path, asset.data()))
}

/// A shipped file's key's two parts, as [`builtin_file_key`] writes them: the device id and
/// the file name (`builtin:<device id>/<file name>`, [ADR 0036]). `None` for any other text —
/// a path, or a `builtin:` key without the `/` — so a caller cannot take a path for a key.
/// The one parser the loader, the commands and the panels share, so the key's shape is read
/// one way.
pub fn builtin_file_key_parts(key: &str) -> Option<(&str, &str)> {
    let rest = key.strip_prefix("builtin:")?;
    rest.split_once('/')
}

/// Every built-in device, as the factory the engine builds with (#1147).
pub struct Registry;

impl DeviceFactory for Registry {
    fn create(&self, id: &str, rate: f64, asset: Option<&DeviceAsset>) -> Option<Box<dyn Device>> {
        create_with(id, rate, asset)
    }

    fn graph_device(
        &self,
        graph: &suhina_device_sdk::DeviceGraph,
        rate: f64,
        samples: suhina_device_sdk::sample_resource::PreparedSamples,
    ) -> Result<suhina_device_sdk::GraphDevice, suhina_device_sdk::DeviceSdkError> {
        graph_device(graph, rate, samples)
    }

    fn runs_a_file(&self, id: &str) -> bool {
        is_file_device(id)
    }

    /// The FM synth, which plays a previewed note on a track with no instrument.
    fn preview_instrument(&self, rate: f64) -> Option<Box<dyn Device>> {
        create("fm-synth", rate)
    }
}

/// The registry as the engine's device factory: one value, shared.
pub fn factory() -> Devices {
    static FACTORY: OnceLock<Devices> = OnceLock::new();
    Arc::clone(FACTORY.get_or_init(|| Arc::new(Registry)))
}

/// The ids whose devices run a file stored in `Device::state` (docs/spec/nam-amp-and-cab.md).
pub fn is_file_device(id: &str) -> bool {
    file_kind(id).is_some()
}

fn file_kind(id: &str) -> Option<&'static FileKind> {
    entry(id).and_then(|entry| entry.file.as_ref())
}

/// The extension of the file the device `id` runs, or `None` for a device that runs no file.
/// The old defaults' folder a file device's files may still be named by, before the library's
/// move emptied it into the device's library folder ([ADR 0036] › 4): `None` for a device
/// that ran no files then.
pub fn legacy_folder(id: &str) -> Option<&'static str> {
    file_kind(id).and_then(|file| file.legacy_folder)
}

/// The library folder a file device's pack unpacks beside ([ADR 0036] › the library):
/// "Amp models" for the Amp Modeler, "Cabinets" for the Cab Loader.
pub fn library_folder(id: &str) -> Option<&'static str> {
    file_kind(id).map(|file| file.library_folder)
}

pub fn file_extension(id: &str) -> Option<&'static str> {
    file_kind(id).map(|file| file.extension)
}

/// Reads the file at `path` for the device `id`, for an engine running at `rate` Hz. Fails for a
/// device that runs no file, for a path without the device's extension, and for a file the
/// device cannot run, saying why. Reads and allocates: call it off the audio thread.
pub fn load_file(id: &str, path: &Path, rate: u32) -> Result<DeviceAsset, String> {
    let Some((entry, file)) = entry(id).and_then(|entry| Some((entry, entry.file.as_ref()?))) else {
        return Err(format!("{id:?} does not run a file"));
    };
    let extension = path.extension().map(|e| e.to_string_lossy().to_lowercase());
    if extension.as_deref() != Some(file.extension) {
        return Err(format!("a {id} runs a .{} file", file.extension));
    }
    Ok(DeviceAsset::new(&entry.info.id, (file.read)(path, rate)?))
}

/// Every shipped file ([ADR 0036] › the starter pack): the device's id, the file's library
/// name, and its bytes — `include_bytes!` puts the raw pack inside the executable, so the
/// devices work at once and offline, with nothing on disk. Keep the pack small: the ADR caps
/// the whole thing, and a test here keeps the rows honest.
const PACK_FILES: &[(&str, &str, &[u8])] = &[
    (
        "nam-amp-modeler",
        "Helga B 5150 BlockLetter - NoBoost.nam",
        include_bytes!("../../../packs/nam-amp-modeler/Helga B 5150 BlockLetter - NoBoost.nam"),
    ),
    (
        "nam-amp-modeler",
        "Jason Z KSR CERES - light blue channel - all noon EQ.nam",
        include_bytes!("../../../packs/nam-amp-modeler/Jason Z KSR CERES - light blue channel - all noon EQ.nam"),
    ),
    (
        "nam-amp-modeler",
        "Mikhail K Sovtek MIG50.nam",
        include_bytes!("../../../packs/nam-amp-modeler/Mikhail K Sovtek MIG50.nam"),
    ),
    (
        "nam-amp-modeler",
        "Peter N HM-2_V5_L10_H10_D0_Std_ESR-0.0004.nam",
        include_bytes!("../../../packs/nam-amp-modeler/Peter N HM-2_V5_L10_H10_D0_Std_ESR-0.0004.nam"),
    ),
    (
        "nam-amp-modeler",
        "Phillipe P Bug333-Clean-ESR0,002.nam",
        include_bytes!("../../../packs/nam-amp-modeler/Phillipe P Bug333-Clean-ESR0,002.nam"),
    ),
    (
        "nam-amp-modeler",
        "Phillipe P Bug333-Crunch-NoDrive-ESR0,002.nam",
        include_bytes!("../../../packs/nam-amp-modeler/Phillipe P Bug333-Crunch-NoDrive-ESR0,002.nam"),
    ),
    (
        "nam-amp-modeler",
        "Phillipe P LaneyGH100S-Lo-CrunchGain-ESR0,024.nam",
        include_bytes!("../../../packs/nam-amp-modeler/Phillipe P LaneyGH100S-Lo-CrunchGain-ESR0,024.nam"),
    ),
    (
        "nam-amp-modeler",
        "Roman A LT_MESA_MARKIV_1.nam",
        include_bytes!("../../../packs/nam-amp-modeler/Roman A LT_MESA_MARKIV_1.nam"),
    ),
    (
        "nam-amp-modeler",
        "Roman A YERASOV_MESHUGGAH.nam",
        include_bytes!("../../../packs/nam-amp-modeler/Roman A YERASOV_MESHUGGAH.nam"),
    ),
    (
        "nam-amp-modeler",
        "Sascha S DirtyShirleyMini_Clean_B1_M6_T7_MV10_G4.nam",
        include_bytes!("../../../packs/nam-amp-modeler/Sascha S DirtyShirleyMini_Clean_B1_M6_T7_MV10_G4.nam"),
    ),
    (
        "nam-amp-modeler",
        "Sascha S DirtyShirleyMini_crunch_G6.nam",
        include_bytes!("../../../packs/nam-amp-modeler/Sascha S DirtyShirleyMini_crunch_G6.nam"),
    ),
    ("nam-amp-modeler", "Suhina Overdrive.nam", include_bytes!("../../../packs/nam-amp-modeler/Suhina Overdrive.nam")),
    ("nam-amp-modeler", "Suhina Clean.nam", include_bytes!("../../../packs/nam-amp-modeler/Suhina Clean.nam")),
    (
        "nam-amp-modeler",
        "Tim R Fender TwinVerb Vibrato Bright.nam",
        include_bytes!("../../../packs/nam-amp-modeler/Tim R Fender TwinVerb Vibrato Bright.nam"),
    ),
    (
        "nam-amp-modeler",
        "Tim R JCM2000 Crunch.nam",
        include_bytes!("../../../packs/nam-amp-modeler/Tim R JCM2000 Crunch.nam"),
    ),
    (
        "nam-amp-modeler",
        "Tim R Splawn Pro Mod 2nd Gear - G12.nam",
        include_bytes!("../../../packs/nam-amp-modeler/Tim R Splawn Pro Mod 2nd Gear - G12.nam"),
    ),
    ("nam-amp-modeler", "Tim R TS9.nam", include_bytes!("../../../packs/nam-amp-modeler/Tim R TS9.nam")),
    (
        "nam-amp-modeler",
        "Tudor N Driftwood Low Gain.nam",
        include_bytes!("../../../packs/nam-amp-modeler/Tudor N Driftwood Low Gain.nam"),
    ),
    ("nam-cab-loader", "Blackat Leon S7.wav", include_bytes!("../../../packs/nam-cab-loader/Blackat Leon S7.wav")),
    (
        "nam-cab-loader",
        "Cicognani Imperivm Luxury.wav",
        include_bytes!("../../../packs/nam-cab-loader/Cicognani Imperivm Luxury.wav"),
    ),
    ("nam-cab-loader", "DV Mark Triple 6.wav", include_bytes!("../../../packs/nam-cab-loader/DV Mark Triple 6.wav")),
    ("nam-cab-loader", "EVH 5150 III.wav", include_bytes!("../../../packs/nam-cab-loader/EVH 5150 III.wav")),
    ("nam-cab-loader", "Engl Retro Tube.wav", include_bytes!("../../../packs/nam-cab-loader/Engl Retro Tube.wav")),
    (
        "nam-cab-loader",
        "Engl Special Edition.wav",
        include_bytes!("../../../packs/nam-cab-loader/Engl Special Edition.wav"),
    ),
    ("nam-cab-loader", "Fortin Natas.wav", include_bytes!("../../../packs/nam-cab-loader/Fortin Natas.wav")),
    ("nam-cab-loader", "Kaos Sludge 15.wav", include_bytes!("../../../packs/nam-cab-loader/Kaos Sludge 15.wav")),
    (
        "nam-cab-loader",
        "Krank Krankenstein.wav",
        include_bytes!("../../../packs/nam-cab-loader/Krank Krankenstein.wav"),
    ),
    ("nam-cab-loader", "Laney ironheart.wav", include_bytes!("../../../packs/nam-cab-loader/Laney ironheart.wav")),
    (
        "nam-cab-loader",
        "MakosampCustomHatred.wav",
        include_bytes!("../../../packs/nam-cab-loader/MakosampCustomHatred.wav"),
    ),
    (
        "nam-cab-loader",
        "Marshall JMP 2203  Jose Arredondo mod.wav",
        include_bytes!("../../../packs/nam-cab-loader/Marshall JMP 2203  Jose Arredondo mod.wav"),
    ),
    ("nam-cab-loader", "Marshall MG 15.wav", include_bytes!("../../../packs/nam-cab-loader/Marshall MG 15.wav")),
    (
        "nam-cab-loader",
        "Mesa Boogie Mark V.wav",
        include_bytes!("../../../packs/nam-cab-loader/Mesa Boogie Mark V.wav"),
    ),
    ("nam-cab-loader", "Peavey Vypyr 15.wav", include_bytes!("../../../packs/nam-cab-loader/Peavey Vypyr 15.wav")),
    ("nam-cab-loader", "Randall Satan.wav", include_bytes!("../../../packs/nam-cab-loader/Randall Satan.wav")),
    ("nam-cab-loader", "Randall thrasher.wav", include_bytes!("../../../packs/nam-cab-loader/Randall thrasher.wav")),
    ("nam-cab-loader", "Splawn Nitro.wav", include_bytes!("../../../packs/nam-cab-loader/Splawn Nitro.wav")),
    ("nam-cab-loader", "Splawn Quick Rod.wav", include_bytes!("../../../packs/nam-cab-loader/Splawn Quick Rod.wav")),
    (
        "nam-cab-loader",
        "Synthetic Cabinet Bright.wav",
        include_bytes!("../../../packs/nam-cab-loader/Synthetic Cabinet Bright.wav"),
    ),
    (
        "nam-cab-loader",
        "Synthetic Cabinet Dark.wav",
        include_bytes!("../../../packs/nam-cab-loader/Synthetic Cabinet Dark.wav"),
    ),
    (
        "nam-cab-loader",
        "Synthetic Cabinet Off Axis.wav",
        include_bytes!("../../../packs/nam-cab-loader/Synthetic Cabinet Off Axis.wav"),
    ),
    (
        "nam-cab-loader",
        "Synthetic Cabinet Plain.wav",
        include_bytes!("../../../packs/nam-cab-loader/Synthetic Cabinet Plain.wav"),
    ),
    (
        "nam-cab-loader",
        "Synthetic Cabinet Room.wav",
        include_bytes!("../../../packs/nam-cab-loader/Synthetic Cabinet Room.wav"),
    ),
    (
        "nam-cab-loader",
        "Synthetic Cabinet Worse.wav",
        include_bytes!("../../../packs/nam-cab-loader/Synthetic Cabinet Worse.wav"),
    ),
    ("nam-cab-loader", "Taurus Stomphead.wav", include_bytes!("../../../packs/nam-cab-loader/Taurus Stomphead.wav")),
];

/// The shipped file in the pack's state key ([ADR 0036] · `builtin:<device id>/<file name>`).
pub fn builtin_file_key(id: &str, name: &str) -> String {
    format!("builtin:{id}/{name}")
}

/// The shipped pack's folder inside each device's library folder ([ADR 0036] › the library).
pub const SHIPPED_PACK: &str = "Suhina";

/// Every shipped file, flat: `(device id, library folder, pack folder, file name, bytes)`.
/// The device's own library folder and the pack's own folder inside it compose the unpack
/// path ([ADR 0036] › the library), so an installer or the app unpacks the pack without
/// naming device ids itself.
pub fn pack_files_flat() -> Vec<(&'static str, &'static str, &'static str, &'static str, &'static [u8])> {
    PACK_FILES
        .iter()
        .filter_map(|(device, name, bytes)| {
            file_kind(device).map(|file| (*device, file.library_folder, SHIPPED_PACK, *name, *bytes))
        })
        .collect()
}

/// A device's shipped files, `(name, bytes)`, the pack the panels list first ([ADR 0036]).
/// An empty list for a device that runs no file or carries none.
pub fn pack_files(id: &str) -> Vec<(&'static str, &'static [u8])> {
    PACK_FILES.iter().filter_map(|(device, name, bytes)| (*device == id).then_some((*name, *bytes))).collect()
}

/// Sizes every shipped file, all of them together (the ADR's ceiling, a test's bound).
pub fn pack_bytes() -> usize {
    PACK_FILES.iter().map(|(_, _, bytes)| bytes.len()).sum()
}

/// The pack's provenance and license records, `(library folder, pack folder, file name,
/// bytes)`, written beside the installed files at unpack: the README that says where every
/// file came from and under what license, and the license texts the collected IRs were
/// published under — a redistribution keeps them beside the files ([ADR 0036] › 6). A record
/// the user already carries is never overwritten, like a pack file's.
pub fn pack_records() -> Vec<(&'static str, &'static str, &'static str, &'static [u8])> {
    vec![
        ("Amp models", SHIPPED_PACK, "README.md", include_bytes!("../../../packs/README.md")),
        ("Cabinets", SHIPPED_PACK, "README.md", include_bytes!("../../../packs/README.md")),
        (
            "Cabinets",
            SHIPPED_PACK,
            "LICENSE.BestPlugins-Amps.txt",
            include_bytes!("../../../packs/nam-cab-loader/LICENSE.BestPlugins-Amps.txt"),
        ),
        (
            "Cabinets",
            SHIPPED_PACK,
            "LICENSE.BestPlugins-Bands.txt",
            include_bytes!("../../../packs/nam-cab-loader/LICENSE.BestPlugins-Bands.txt"),
        ),
    ]
}

/// Runs the device `id` over the shipped file named `name`, for an engine at `rate` Hz — the
/// same readers, gates and failure messages as [`load_file`] gave a path, at the pack's bytes
/// ([ADR 0036]). Reads and allocates: call it off the audio thread.
pub fn load_builtin_file(id: &str, name: &str, rate: u32) -> Result<DeviceAsset, String> {
    let Some((entry, file)) = entry(id).and_then(|entry| Some((entry, entry.file.as_ref()?))) else {
        return Err(format!("{id:?} does not run a file"));
    };
    if !name.ends_with(&format!(".{}", file.extension)) {
        return Err(format!("a {id} runs a .{} file", file.extension));
    }
    let Some((_, bytes)) = pack_files(id).into_iter().find(|(file_name, _)| *file_name == name) else {
        return Err(format!("no shipped file {name:?} for {id:?}; pack_files lists them"));
    };
    Ok(DeviceAsset::new(&entry.info.id, (file.read_bytes)(bytes, rate)?))
}

/// A new device with this id, its defaults, and `asset` already loaded, made for `rate` —
/// `None` for an unknown id or a rate a device cannot run at. An asset another device read is
/// ignored. Allocation: off the audio thread.
pub fn create_with(id: &str, rate: f64, asset: Option<&DeviceAsset>) -> Option<Box<dyn Device>> {
    let loaded = asset
        .filter(|asset| asset.device() == id)
        .and_then(|asset| file_kind(id).and_then(|file| (file.make)(asset.data(), rate)));
    loaded.or_else(|| create(id, rate))
}

fn read_nam(path: &Path, rate: u32) -> Result<Arc<AssetData>, String> {
    let model = suhina_device_nam_amp_modeler::model::read(path)?;
    // The verdicts the panel can say why a file is silent: what the model's runtime will
    // not run, and a rate too far from the project's to resample. The device checks the
    // rate again at every prepare, so a project's rate changing later is as safe as this.
    if let Err(e) = nam_rs::Model::from_nam(&model) {
        return Err(format!("the model does not run: {e}"));
    }
    suhina_device_nam_amp_modeler::model::runnable_rate(f64::from(rate), model.expected_sample_rate())?;
    Ok(Arc::new(Arc::new(model)))
}

fn nam_name(_path: &Path, data: &AssetData) -> Option<String> {
    data.downcast_ref::<Arc<suhina_device_nam_amp_modeler::NamModel>>()
        .and_then(|model| suhina_device_nam_amp_modeler::model::display_name(model))
}

fn make_nam(data: &AssetData, rate: f64) -> Option<Box<dyn Device>> {
    let model = data.downcast_ref::<Arc<suhina_device_nam_amp_modeler::NamModel>>()?;
    boxed(suhina_device_nam_amp_modeler::NamAmp::with_model(Arc::clone(model), rate)).ok()
}

fn read_ir(path: &Path, rate: u32) -> Result<Arc<AssetData>, String> {
    Ok(Arc::new(suhina_device_nam_cab_loader::ir::read(path, rate)?))
}

fn read_nam_bytes(bytes: &[u8], rate: u32) -> Result<Arc<AssetData>, String> {
    let model = suhina_device_nam_amp_modeler::model::read_bytes(bytes)?;
    // The same gates as the path form: what the runtime will not run, and a rate the device
    // would refuse again at prepare. Read at command or project-load time, off the audio
    // thread.
    if let Err(e) = nam_rs::Model::from_nam(&model) {
        return Err(format!("the model does not run: {e}"));
    }
    suhina_device_nam_amp_modeler::model::runnable_rate(f64::from(rate), model.expected_sample_rate())?;
    Ok(Arc::new(Arc::new(model)))
}

fn read_ir_bytes(bytes: &[u8], rate: u32) -> Result<Arc<AssetData>, String> {
    Ok(Arc::new(suhina_device_nam_cab_loader::ir::read_bytes(bytes, rate)?))
}

fn ir_name(path: &Path, _data: &AssetData) -> Option<String> {
    // The file's own name without its extension, never the folder's: the pack row already
    // reads the folder, and a file whose name shares its folder's made the two pickers look
    // alike (~issue 1289).
    path.file_stem().map(|stem| stem.to_string_lossy().into_owned())
}

fn make_cab(data: &AssetData, rate: f64) -> Option<Box<dyn Device>> {
    let ir = data.downcast_ref::<suhina_dsp::Ir>()?;
    boxed(suhina_device_nam_cab_loader::CabLoader::with_ir(ir.clone(), rate)).ok()
}

/// Largest preset file read.
pub const MAX_PRESET_BYTES: usize = 64 * 1024;

/// The file names Windows reserves for its devices, which a preset file's name may not be:
/// the stem before any dots, any case ([ADR 0014] › 5, the review).
const RESERVED_FILE_NAMES: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9", "LPT1", "LPT2",
    "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// A device's values from a preset file (`docs/spec/browser.md` › Built-in effects and instruments, presets
/// and plug-ins).
#[derive(Debug, Clone, PartialEq)]
pub struct Preset {
    /// The device it is for.
    pub device: &'static str,
    /// The preset's own name (a DX7 voice's name).
    pub name: String,
    /// Every parameter by its id, with the preset's value.
    pub params: Vec<(&'static str, f64)>,
    /// The file the preset's device selects, for a device that runs one: a shipped file's
    /// `builtin:<device id>/<file name>` key, or the file's path as the project carries it
    /// (`device.setNamFile`; the library-relative one is portable, an absolute one opens where
    /// the file sits). Left out for a device that runs none.
    pub file: Option<String>,
    /// Native Instrument's canonical model and verified source, in version-2 presets.
    pub instrument: Option<InstrumentPreset>,
}

/// A preset that ships with Suhina (ADR 0014): a file of `presets/` built into the executable.
#[derive(Debug, Clone, PartialEq)]
pub struct StockPreset {
    /// What names it in a browser item, `stock:<key>`, and in `device.add`: `<device id>/<name>`. It
    /// stays when the shown name changes, as pins and recent items keep it.
    pub key: &'static str,
    pub tags: Vec<String>,
    pub preset: Preset,
}

/// Every stock preset's key and file.
const STOCK_FILES: &[(&str, &str)] = &[
    ("eq/vocal-clean-up", include_str!("../../../presets/eq/Vocal Clean-Up.eq.preset.suhina")),
    ("eq/kick-punch", include_str!("../../../presets/eq/Kick Punch.eq.preset.suhina")),
    ("eq/bass-room", include_str!("../../../presets/eq/Bass Room.eq.preset.suhina")),
    ("eq/mid-side-widening", include_str!("../../../presets/eq/Mid-Side Widening.eq.preset.suhina")),
    ("eq/gentle-master-tilt", include_str!("../../../presets/eq/Gentle Master Tilt.eq.preset.suhina")),
    ("eq/de-esser", include_str!("../../../presets/eq/De-Esser.eq.preset.suhina")),
    ("eq/resonance-tamer", include_str!("../../../presets/eq/Resonance Tamer.eq.preset.suhina")),
    ("eq/telephone", include_str!("../../../presets/eq/Telephone.eq.preset.suhina")),
    ("multiband/ott", include_str!("../../../presets/multiband/OTT.multiband.preset.suhina")),
    ("multiband/gentle-glue", include_str!("../../../presets/multiband/Gentle Glue.multiband.preset.suhina")),
    ("multiband/drum-punch", include_str!("../../../presets/multiband/Drum Punch.multiband.preset.suhina")),
    ("multiband/bass-anchor", include_str!("../../../presets/multiband/Bass Anchor.multiband.preset.suhina")),
    ("multiband/voice-forward", include_str!("../../../presets/multiband/Voice Forward.multiband.preset.suhina")),
    ("multiband/sibilance-guard", include_str!("../../../presets/multiband/Sibilance Guard.multiband.preset.suhina")),
    ("multiband/upward-lift", include_str!("../../../presets/multiband/Upward Lift.multiband.preset.suhina")),
    ("multiband/tight-tails", include_str!("../../../presets/multiband/Tight Tails.multiband.preset.suhina")),
    ("multiband/peak-catch", include_str!("../../../presets/multiband/Peak Catch.multiband.preset.suhina")),
    (
        "multiband/broadcast-leveler",
        include_str!("../../../presets/multiband/Broadcast Leveler.multiband.preset.suhina"),
    ),
    ("fm-synth/warm-fm-bass", include_str!("../../../presets/fm-synth/Warm FM Bass.fm-synth.preset.suhina")),
    ("fm-synth/drawbar-organ", include_str!("../../../presets/fm-synth/Drawbar Organ.fm-synth.preset.suhina")),
    ("fm-synth/struck-fm-keys", include_str!("../../../presets/fm-synth/Struck FM Keys.fm-synth.preset.suhina")),
    ("fm-synth/wide-trance-pad", include_str!("../../../presets/fm-synth/Wide Trance Pad.fm-synth.preset.suhina")),
    ("fm-synth/slow-warm-pad", include_str!("../../../presets/fm-synth/Slow Warm Pad.fm-synth.preset.suhina")),
    ("subtractive/warm-poly-pad", include_str!("../../../presets/subtractive/Warm Poly Pad.subtractive.preset.suhina")),
    ("subtractive/round-bass", include_str!("../../../presets/subtractive/Round Bass.subtractive.preset.suhina")),
    ("subtractive/glass-keys", include_str!("../../../presets/subtractive/Glass Keys.subtractive.preset.suhina")),
    (
        "subtractive/wide-unison-lead",
        include_str!("../../../presets/subtractive/Wide Unison Lead.subtractive.preset.suhina"),
    ),
    (
        "subtractive/crisp-stereo-pluck",
        include_str!("../../../presets/subtractive/Crisp Stereo Pluck.subtractive.preset.suhina"),
    ),
    (
        "nam-amp-modeler/bright-clean",
        include_str!("../../../presets/nam-amp-modeler/Bright Clean.nam-amp-modeler.preset.suhina"),
    ),
    (
        "nam-amp-modeler/tight-high-gain",
        include_str!("../../../presets/nam-amp-modeler/Tight High Gain.nam-amp-modeler.preset.suhina"),
    ),
    (
        "nam-amp-modeler/warm-crunch",
        include_str!("../../../presets/nam-amp-modeler/Warm Crunch.nam-amp-modeler.preset.suhina"),
    ),
    (
        "nam-amp-modeler/dark-lead",
        include_str!("../../../presets/nam-amp-modeler/Dark Lead.nam-amp-modeler.preset.suhina"),
    ),
    (
        "nam-amp-modeler/clean-boost",
        include_str!("../../../presets/nam-amp-modeler/Clean Boost.nam-amp-modeler.preset.suhina"),
    ),
    (
        "nam-cab-loader/rumble-cut",
        include_str!("../../../presets/nam-cab-loader/Rumble Cut.nam-cab-loader.preset.suhina"),
    ),
    (
        "nam-cab-loader/dark-cabinet",
        include_str!("../../../presets/nam-cab-loader/Dark Cabinet.nam-cab-loader.preset.suhina"),
    ),
    (
        "nam-cab-loader/bright-cabinet",
        include_str!("../../../presets/nam-cab-loader/Bright Cabinet.nam-cab-loader.preset.suhina"),
    ),
    ("nam-cab-loader/mid-dip", include_str!("../../../presets/nam-cab-loader/Mid Dip.nam-cab-loader.preset.suhina")),
    (
        "nam-cab-loader/second-cab",
        include_str!("../../../presets/nam-cab-loader/Second Cab.nam-cab-loader.preset.suhina"),
    ),
    ("lion/gentle-glue", include_str!("../../../presets/lion/Gentle Glue.lion.preset.suhina")),
    ("lion/tube-warmth", include_str!("../../../presets/lion/Tube Warmth.lion.preset.suhina")),
    ("lion/parallel-crunch", include_str!("../../../presets/lion/Parallel Crunch.lion.preset.suhina")),
    ("lion/three-band-lift", include_str!("../../../presets/lion/Three-Band Lift.lion.preset.suhina")),
    ("lion/wide-air", include_str!("../../../presets/lion/Wide Air.lion.preset.suhina")),
    ("lion/echo-throw", include_str!("../../../presets/lion/Echo Throw.lion.preset.suhina")),
    ("lion/resonant-loop", include_str!("../../../presets/lion/Resonant Loop.lion.preset.suhina")),
    ("lion/crushed-circuit", include_str!("../../../presets/lion/Crushed Circuit.lion.preset.suhina")),
    ("lion/moving-filter", include_str!("../../../presets/lion/Moving Filter.lion.preset.suhina")),
    ("lion/static-storm", include_str!("../../../presets/lion/Static Storm.lion.preset.suhina")),
    ("lion/octave-spark", include_str!("../../../presets/lion/Octave Spark.lion.preset.suhina")),
    ("lion/megaphone", include_str!("../../../presets/lion/Megaphone.lion.preset.suhina")),
    ("lion/polynomial-bass", include_str!("../../../presets/lion/Polynomial Bass.lion.preset.suhina")),
    ("lion/fractal-chimes", include_str!("../../../presets/lion/Fractal Chimes.lion.preset.suhina")),
    ("lion/folded-lead", include_str!("../../../presets/lion/Folded Lead.lion.preset.suhina")),
    ("lion/pluck-bloom", include_str!("../../../presets/lion/Pluck Bloom.lion.preset.suhina")),
    ("lion/hollow-sweep", include_str!("../../../presets/lion/Hollow Sweep.lion.preset.suhina")),
    ("lion/tuned-chamber", include_str!("../../../presets/lion/Tuned Chamber.lion.preset.suhina")),
    ("lion/pulse-gate", include_str!("../../../presets/lion/Pulse Gate.lion.preset.suhina")),
    ("lion/solid-center", include_str!("../../../presets/lion/Solid Center.lion.preset.suhina")),
];

/// The stock presets, read once. A file that does not read is left out; a test keeps there being none.
pub fn stock_presets() -> &'static [StockPreset] {
    static STOCK: OnceLock<Vec<StockPreset>> = OnceLock::new();
    STOCK.get_or_init(|| {
        STOCK_FILES
            .iter()
            .filter_map(|&(key, text)| {
                let (preset, tags) = read_preset_file(text.as_bytes()).ok()?;
                Some(StockPreset { key, tags, preset })
            })
            .collect()
    })
}

/// The stock preset with this key.
pub fn stock_preset(key: &str) -> Option<&'static StockPreset> {
    stock_presets().iter().find(|stock| stock.key == key)
}

/// The file text a preset carries, checked as both the read and the write check it
/// ([ADR 0014] › Amendment): a shipped key of the preset's own device, or a library-relative
/// path — an absolute, a UNC, a root-anchored or a `..`-carrying text is refused, so a device
/// added from the preset would read another machine's (or another share's) file the moment it
/// landed. The root-anchored form (`/etc/…`) is absolute on Unix and `is_absolute()` there;
/// Windows' `is_absolute()` wants a drive prefix, so the root component is matched itself.
/// One check, so the reader and the writer cannot drift apart.
fn check_preset_file(file: &str, info: &DeviceInfo) -> Result<(), String> {
    if let Some((packed_id, _)) = builtin_file_key_parts(file)
        && packed_id != info.id.as_ref()
    {
        return Err(format!("{} runs a shipped file of its own kind, not {packed_id:?}", info.name));
    }
    if !file.starts_with("builtin:") {
        let given = std::path::Path::new(file);
        if given.is_absolute()
            || given.components().any(|component| {
                matches!(
                    component,
                    std::path::Component::ParentDir | std::path::Component::Prefix(_) | std::path::Component::RootDir
                )
            })
        {
            return Err(format!(
                "{file:?} is not a preset's file: a preset names a shipped file's key or a library-relative path"
            ));
        }
    }
    Ok(())
}

/// The version every preset file is written as, and the newest one read. Version 2 came with the
/// EQ's cut slopes, and version 3 with the bowed-string devices' compact articulation and
/// harmonic controls: an older preset holds the values as they were before them.
pub const PRESET_VERSION: u64 = 3;

/// A device preset's file (ADR 0014) as a preset and its tags. A parameter it does not name takes
/// its default, and one the device no longer has is left out.
fn read_preset_file(data: &[u8]) -> Result<(Preset, Vec<String>), String> {
    let file: serde_json::Value = serde_json::from_slice(data).map_err(|e| format!("not a preset file: {e}"))?;
    if file["format"] != "suhina-preset" {
        return Err("not a preset file".into());
    }
    let version = file["version"].as_u64().filter(|v| (1..=PRESET_VERSION).contains(v));
    let Some(version) = version else {
        return Err("a preset file of a version this Suhina does not know".into());
    };
    let id = file["device"].as_str().ok_or("a preset file names its device")?;
    let info = info(id).ok_or_else(|| format!("a preset for {id:?}, which is not a built-in device"))?;
    // Native Instrument state rides in its own `instrument` object, from version 2 on.
    let native = file.get("instrument").is_some();
    if native && id != "instrument" {
        return Err("native Instrument state is for an Instrument preset".into());
    }
    let role = match info.role {
        suhina_device_api::Role::Effect => "effect",
        suhina_device_api::Role::MidiEffect => "midi_effect",
        suhina_device_api::Role::Instrument => "instrument",
    };
    if file["role"] != role {
        return Err(format!("{id:?} is an {role}, and the preset says otherwise"));
    }
    let name = file["name"].as_str().map(str::trim).filter(|n| !n.is_empty()).ok_or("a preset file has a name")?;
    let mut values = file["params"].as_object().ok_or("a preset file has its parameters")?.clone();
    // An EQ preset of version 1 holds the types as they were before the cut slopes: they move onto
    // the types now and the cuts' Slope, as a project's do (docs/spec/eq.md › Projects saved
    // before the cut slopes).
    if version < 2 && id == "eq" {
        let mut params: Vec<suhina_model::DeviceParam> = values
            .iter()
            .filter_map(|(id, value)| value.as_f64().map(|v| suhina_model::DeviceParam::new(id.clone(), v)))
            .collect();
        suhina_model::eq_legacy_types(&mut params);
        for param in params {
            values.insert(param.id, serde_json::Value::from(param.value));
        }
    }
    let mut params = Vec::with_capacity(info.params.len());
    for param in info.params.iter() {
        // The EQ's audition is passing state a preset never holds; one a file carries is dropped.
        let passing = id == "eq" && suhina_model::EQ_PASSING.contains(&&*param.id);
        let value = match values.get(&*param.id) {
            _ if passing => param.default,
            None => param.default,
            Some(value) => {
                let stored = value.as_f64().ok_or_else(|| format!("{} is not a number", param.id))?;
                // A bowed-string preset before version 3 holds the old articulation and harmonic
                // choices: move each onto the compact control, checking old range first.
                if version < 3
                    && suhina_model::is_string_device(id)
                    && let Some((min, max)) = suhina_model::string_legacy_range(&param.id)
                {
                    if !(min..=max).contains(&stored) {
                        return Err(format!("{} is {stored}, outside {min} to {max}", param.id));
                    }
                    suhina_model::string_legacy_value(id, &param.id, stored).unwrap_or(param.default)
                } else {
                    stored
                }
            }
        };
        if !(param.min..=param.max).contains(&value) {
            return Err(format!("{} is {value}, outside {} to {}", param.id, param.min, param.max));
        }
        params.push((&*param.id, value));
    }
    let tags = file["tags"].as_array().into_iter().flatten().filter_map(|t| t.as_str().map(String::from)).collect();
    let instrument = if native {
        if version < 2 {
            return Err("Instrument state requires preset version 2".into());
        }
        let revision = params.iter().find(|(id, _)| *id == "model_revision").map_or(1.0, |(_, v)| *v);
        Some(InstrumentPreset::read(&file["instrument"], revision)?)
    } else {
        if id == "instrument" && params.iter().any(|(id, value)| *id == "model_revision" && *value != 1.0) {
            return Err("an Instrument profile revision requires preset version 2 and its profile".into());
        }
        None
    };
    let file = match &file["file"] {
        serde_json::Value::Null => None,
        serde_json::Value::String(text) => Some(text.trim()).filter(|f| !f.is_empty()).map(str::to_owned),
        _ => return Err("a preset file's file is text (the file its device runs)".into()),
    };
    if file.is_some() && !is_file_device(&info.id) {
        return Err(format!("the preset names a file, which {} does not run", info.name));
    }
    // A shipped file's key is the preset's own device's, refused at the read as at the write
    // ([ADR 0014] › Amendment: a preset may name a file); the loader would refuse it later,
    // but then the device is added without its file instead of the preset being refused here.
    if let Some(file) = file.as_deref() {
        check_preset_file(file, info)?;
    }
    Ok((Preset { device: &info.id, name: name.to_string(), params, file, instrument }, tags))
}

/// Writes native Instrument state through the existing parameter/name validation and codec.
pub fn write_instrument_preset(
    name: &str,
    params: &[(&str, f64)],
    instrument: &InstrumentPreset,
) -> Result<Vec<u8>, String> {
    let revision = params.iter().find(|(id, _)| *id == "model_revision").map_or(1.0, |(_, v)| *v);
    instrument.validate(revision)?;
    let bytes = write_preset_file("instrument", name, None, params)?;
    let mut value: serde_json::Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    value["version"] = PRESET_VERSION.into();
    value["instrument"] = instrument.value();
    let mut encoded = serde_json::to_vec_pretty(&value).map_err(|e| e.to_string())?;
    encoded.push(b'\n');
    check_preset_size(&encoded)?;
    Ok(encoded)
}

/// Checks and trims a preset's name, which is also its file's: the characters a Windows file
/// name refuses and the reserved device names are refused here, where the message says why — at
/// the write they would fail only as a file the filesystem would not take
/// ([ADR 0014] › 5, the review). A drum kit preset names its file the same way.
pub fn check_preset_name(name: &str) -> Result<&str, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("a preset has a name".into());
    }
    if name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
        || name.trim_matches('.') != name
        || name.chars().any(char::is_control)
        || name.split('.').next().is_some_and(|stem| RESERVED_FILE_NAMES.contains(&stem.to_ascii_uppercase().as_str()))
    {
        return Err(format!("{name:?} is not a preset file's name"));
    }
    Ok(name)
}

/// Writes `device`'s values as a preset file's JSON: one name, the file its device selects (for a
/// device that runs one, [`ADR 0036`] › **A preset may name a file**) and every declared
/// parameter with the given value. The tags come from the device's presets alone; a saved preset
/// carries none. [`ADR 0014`] names the shape; `device.savePreset` calls this.
pub fn write_preset_file(
    device: &str,
    name: &str,
    file: Option<&str>,
    params: &[(&str, f64)],
) -> Result<Vec<u8>, String> {
    let info =
        info(device).ok_or_else(|| format!("no built-in effect or instrument {device:?}; device.list lists them"))?;
    let name = check_preset_name(name)?;
    // A shipped file's key is the running device's own (load_builtin_file refuses another), and
    // a device that runs no file names none at all. The file a preset carries is a shipped key
    // or a library-relative path ([ADR 0014] › Amendment, the review): a state naming a file
    // outside the library is refused, so every preset this writes is one any machine can
    // apply — the file it names comes from the library or rides the pack.
    if let Some(file) = file.map(str::trim).filter(|file| !file.is_empty()) {
        if !is_file_device(info.id.as_ref()) {
            return Err(format!("{} runs no file, so the preset names none", info.name));
        }
        check_preset_file(file, info)?;
    }
    let mut written = serde_json::Map::new();
    written.insert("format".into(), serde_json::Value::from("suhina-preset"));
    written.insert("version".into(), serde_json::Value::from(PRESET_VERSION));
    written.insert("device".into(), serde_json::Value::from(info.id.clone()));
    written.insert(
        "role".into(),
        serde_json::Value::from(match info.role {
            suhina_device_api::Role::Effect => "effect",
            suhina_device_api::Role::MidiEffect => "midi_effect",
            suhina_device_api::Role::Instrument => "instrument",
        }),
    );
    written.insert("name".into(), serde_json::Value::from(name));
    if let Some(file) = file.map(str::trim).filter(|file| !file.is_empty()) {
        written.insert("file".into(), serde_json::Value::from(file));
    }
    let mut values = serde_json::Map::new();
    for param in info.params.iter() {
        let value = params.iter().find(|(id, _)| *id == param.id).map_or(param.default, |(_, value)| *value);
        if !(param.min..=param.max).contains(&value) {
            return Err(format!("{} is {value}, outside {} to {}", param.id, param.min, param.max));
        }
        values.insert((*param.id).into(), serde_json::Value::from(value));
    }
    written.insert("params".into(), serde_json::Value::Object(values));
    let mut bytes =
        serde_json::to_vec_pretty(&serde_json::Value::Object(written)).map_err(|e| format!("not written: {e}"))?;
    bytes.push(b'\n');
    if bytes.len() > MAX_PRESET_BYTES {
        return Err(format!("a preset file is at most {} KiB", MAX_PRESET_BYTES / 1024));
    }
    Ok(bytes)
}

/// Whether a preset file's data is a device preset's JSON rather than DX7 voice data.
fn is_preset_json(data: &[u8]) -> bool {
    data.trim_ascii_start().first() == Some(&b'{')
}

/// The voices a preset file holds: one for a device preset or a DX7 single voice, 32 for a DX7 bank.
/// Each is `(number from 1, name)`.
pub fn preset_voices(data: &[u8]) -> Result<Vec<(usize, String)>, String> {
    if is_preset_json(data) {
        check_preset_size(data)?;
        return Ok(vec![(1, read_preset_file(data)?.0.name)]);
    }
    let voices = read_voices(data)?;
    Ok(voices.patches.iter().enumerate().map(|(i, p)| (i + 1, p.name().trim().to_string())).collect())
}

/// The preset `voice` (from 1) of a preset file: a device preset (its only voice), or DX7 voice data
/// for the FM synth.
pub fn preset(data: &[u8], voice: usize) -> Result<Preset, String> {
    if is_preset_json(data) {
        check_preset_size(data)?;
        if voice != 1 {
            return Err(format!("voice {voice} is not in the file; it holds 1"));
        }
        return Ok(read_preset_file(data)?.0);
    }
    let voices = read_voices(data)?;
    let count = voices.patches.len();
    let patch = voice
        .checked_sub(1)
        .and_then(|i| voices.patches.get(i))
        .ok_or_else(|| format!("voice {voice} is not in the file; it holds {count}"))?;
    let mut synth = suhina_device_fm_synth::FmSynth::new();
    synth.load_patch(patch);
    let info = &suhina_device_fm_synth::INFO;
    let params =
        info.params.iter().enumerate().filter_map(|(i, p)| synth.param(i).map(|value| (&*p.id, value))).collect();
    Ok(Preset { device: &info.id, name: patch.name().trim().to_string(), params, file: None, instrument: None })
}

fn check_preset_size(data: &[u8]) -> Result<(), String> {
    if data.len() > MAX_PRESET_BYTES {
        return Err(format!("a preset file is at most {} KiB", MAX_PRESET_BYTES / 1024));
    }
    Ok(())
}

fn read_voices(data: &[u8]) -> Result<suhina_device_fm_synth::patch::Voices, String> {
    check_preset_size(data)?;
    suhina_device_fm_synth::patch::read(data).map_err(|e| e.to_string())
}

#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;

/// Prepare a data-only graph using only registered, zero-latency built-in effects.
/// Unknown ids fail before the graph reaches the audio thread.
pub fn compile_graph(
    graph: &suhina_device_sdk::DeviceGraph,
    rate: f64,
) -> Result<suhina_device_sdk::PreparedEffect, suhina_device_sdk::DeviceSdkError> {
    compile_graph_with_samples(graph, rate, &Default::default())
}

/// A `.sd` graph as a device like any built-in (#763 › 6), its native nodes made from this
/// registry and its sample nodes reading `samples`. Off the audio thread.
pub fn graph_device(
    graph: &suhina_device_sdk::DeviceGraph,
    rate: f64,
    samples: suhina_device_sdk::sample_resource::PreparedSamples,
) -> Result<suhina_device_sdk::GraphDevice, suhina_device_sdk::DeviceSdkError> {
    if graph.role == suhina_device_sdk::DeviceRole::MidiEffect {
        // No sound, but made at a rate a device can run at, as every device is.
        suhina_device_api::check_sample_rate(rate).map_err(|e| suhina_device_sdk::DeviceSdkError(e.to_string()))?;
        return suhina_device_sdk::GraphDevice::midi(graph);
    }
    let compiled = graph.clone();
    let compile = move |rate| compile_graph_with_samples(&compiled, rate, &samples);
    suhina_device_sdk::GraphDevice::audio(graph, rate, Box::new(compile))
}

/// Prepare graph resources supplied by the host; decoding and retirement stay off-thread.
pub fn compile_graph_with_samples(
    graph: &suhina_device_sdk::DeviceGraph,
    rate: f64,
    samples: &suhina_device_sdk::sample_resource::PreparedSamples,
) -> Result<suhina_device_sdk::PreparedEffect, suhina_device_sdk::DeviceSdkError> {
    graph.compile_with_samples_and_native_at(rate, samples, |id, rate| {
        let entry =
            entry(id).ok_or_else(|| suhina_device_sdk::DeviceSdkError(format!("unknown graph effect {id:?}")))?;
        if entry.info.role != suhina_device_api::Role::Effect {
            return Err(suhina_device_sdk::DeviceSdkError(format!("graph kernel {id:?} is not an audio effect")));
        }
        // Made at the graph's rate, so it is never built for 48 kHz and again (#1402).
        let device = (entry.make)(rate).map_err(|e| suhina_device_sdk::DeviceSdkError(e.to_string()))?;
        if device.latency() != 0 {
            return Err(suhina_device_sdk::DeviceSdkError(
                "graph kernels with latency require path compensation".into(),
            ));
        }
        Ok(Box::new(GraphEffect { device, context: Default::default(), rate }))
    })
}

struct GraphEffect {
    device: Box<dyn Device>,
    context: suhina_device_api::ProcessContext,
    rate: f64,
}
impl suhina_device_sdk::native_node::NativeNode for GraphEffect {
    fn prepare_block(&mut self, context: &suhina_device_api::ProcessContext) {
        self.context = *context;
        self.device.set_context(context);
    }
    fn process(&mut self, inputs: [&[f32]; 5], output: &mut [f32]) {
        output.copy_from_slice(inputs[0]);
        self.device.process(&self.context, output);
        if self.context.playing {
            self.context.beat += (output.len() / 2) as f64 * self.context.tempo / (60.0 * self.rate);
        }
    }
    fn connected_inputs(&mut self, mask: [bool; 5]) -> Result<(), suhina_device_sdk::DeviceSdkError> {
        if mask[1..].iter().any(|&v| v) {
            return Err(suhina_device_sdk::DeviceSdkError(
                "registered effect control bindings are not implemented".into(),
            ));
        }
        Ok(())
    }
    fn parameter_range(&self, id: &str) -> Option<(f64, f64)> {
        self.device.info().params.iter().find(|p| p.id == id).map(|p| (p.min, p.max))
    }
    fn set_parameter(&mut self, id: &str, value: f64) {
        if let Some(index) = self.device.info().param_index(id) {
            self.device.set_param(index, value);
        }
    }
    fn event(&mut self, event: suhina_device_api::NoteEvent) {
        self.device.event(event);
    }
    fn reset(&mut self) {
        self.device.reset();
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

#[cfg(test)]
mod graph_kernel_tests {
    use super::*;
    use suhina_device_sdk::{Connection, DeviceGraph, DeviceRole, Node, NodeKind};
    #[test]
    fn stored_graph_resolves_registered_effect_and_rejects_unknown() {
        let mut graph = DeviceGraph::new("org.test.registry", "Registry", DeviceRole::Effect);
        graph.nodes = vec![
            Node::audio_input("in"),
            Node::new("fx", NodeKind::NativeEffect { effect: "utility".into() }),
            Node::audio_output("out"),
        ];
        graph.connections = vec![Connection::new("in", "fx"), Connection::new("fx", "out")];
        let graph = DeviceGraph::from_sd(&graph.to_sd().unwrap()).unwrap();
        let mut prepared = compile_graph(&graph, 48000.).unwrap();
        let mut audio = [0.25, -0.5, 0.125, 0.75];
        prepared.process(&mut audio);
        assert!(audio.iter().all(|v| v.is_finite()));
        assert!(audio.iter().any(|v| v.abs() > 0.01));
        let mut controlled = graph.clone();
        controlled.connections.push(Connection::ports("in", "out", "fx", "control1"));
        assert!(compile_graph(&controlled, 48000.).is_err());
        let mut nested = DeviceGraph::new("org.test.nested", "Nested", DeviceRole::Effect);
        nested.nodes = vec![
            Node::audio_input("in"),
            Node::new(
                "child",
                NodeKind::Component { name: "Hidden effect".into(), version: 1, graph: controlled.to_sd().unwrap() },
            ),
            Node::audio_output("out"),
        ];
        nested.connections = vec![Connection::new("in", "child"), Connection::new("child", "out")];
        assert!(compile_graph(&nested, 48000.).is_err());

        for id in ["missing", "sampler", "limiter"] {
            let mut invalid = graph.clone();
            invalid.nodes[1].kind = NodeKind::NativeEffect { effect: id.into() };
            assert!(compile_graph(&invalid, 48000.).is_err(), "{id}");
        }
    }
}
