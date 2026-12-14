// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! A theme as CSS properties (ADR 0031, amendment *Theme settings and variants*).
//!
//! A theme is one style sheet, `theme.css`, written by its author and never rewritten by
//! Suhina. What a user can change are custom properties: the **core set** every theme has (the
//! color tokens and the settings that were fields of the theme model: meter, artwork frame
//! rate, liquid materials, surface gradients, the background's strength, Session geometry),
//! registered here with Suhina Studio's values, and any the theme declares itself with
//! `@property`. A **variant** is a small JSON file of values for those properties; the chosen
//! one applies in the Variant tier, above the theme's own rules.
//!
//! [`read`] reads a theme's sheet into its declared properties and its own values; [`resolve`]
//! sets the model ([`Theme`]) from those values and the variant's; [`sync`] turns edits of the
//! model back into variant values.

use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};

use suhina_style::registered::Registered;
use suhina_style::sheet::Sheet;

use super::theme::{Theme, hex_rgba};

/// Most values one variant may set, and the longest one value may be.
pub const MAX_VALUES: usize = 256;
pub const MAX_VALUE_BYTES: usize = 1024;

/// A theme's properties: those it declares and their values, and the chosen variant's values.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Vars {
    /// The theme's own `@property` rules beyond the core set, in source order.
    pub declared: Arc<Vec<Registered>>,
    /// Every custom property's value at the root from the theme's sheet alone, resolved.
    pub base: Arc<BTreeMap<String, String>>,
    /// The chosen variant's values that differ from `base`.
    pub values: BTreeMap<String, String>,
    /// The chosen variant's id (its file's name); `None` is the theme's own values.
    pub variant: Option<String>,
    /// The chosen variant's name, as the picker shows it.
    pub variant_name: Option<String>,
    /// Whether the chosen variant says it is light (`Some(true)`) or dark; `None` takes the
    /// theme's own `color-scheme` ([`Theme::light`](super::theme::Theme::light)).
    pub light: Option<bool>,
    /// Why the theme is still in an earlier file format, when its migration was refused.
    pub kept: Option<Arc<str>>,
}

/// What a theme's sheet holds: its declared properties, every custom property's value at the
/// root, and the sheet's notices.
pub type SheetValues = (Vec<Registered>, BTreeMap<String, String>, Vec<String>);

/// The theme's settings beyond its colors: registered properties of their elements
/// (`meter { meter-style: segmented; }`), read from the theme's sheet and its variant's. Element and name.
pub const SETTINGS: &[(&str, &str)] = &[
    ("meter", "meter-style"),
    ("meter", "meter-segments"),
    ("meter", "meter-intensity"),
    ("window", "artwork-fps"),
    ("window", "liquid"),
    ("window", "panel-gradient"),
    ("window", "track-gradient"),
    ("window", "clip-gradient"),
    ("window", "backdrop-image"),
    ("window", "backdrop-opacity"),
    ("window", "backdrop-blur"),
    ("session", "track-width"),
    ("session", "return-width"),
    ("session", "scene-width"),
    ("session", "slot-height"),
    ("session", "header-height"),
];

/// The custom properties that held the settings before they were properties of their elements
/// (#1273), and the element rule that sets each now.
const FORMER: &[(&str, &str)] = &[
    ("--meter-style", "meter { meter-style }"),
    ("--meter-segments", "meter { meter-segments }"),
    ("--meter-intensity", "meter { meter-intensity }"),
    ("--artwork-fps", "window { artwork-fps }"),
    ("--liquid", "window { liquid }"),
    ("--gradient-panels", "window { panel-gradient }"),
    ("--gradient-tracks", "window { track-gradient }"),
    ("--gradient-clips", "window { clip-gradient }"),
    ("--background-image", "window { backdrop-image }"),
    ("--background-opacity", "window { backdrop-opacity }"),
    ("--background-blur", "window { backdrop-blur }"),
    ("--session-track-width", "session { track-width }"),
    ("--session-return-width", "session { return-width }"),
    ("--session-scene-width", "session { scene-width }"),
    ("--session-slot-height", "session { slot-height }"),
    ("--session-header-height", "session { header-height }"),
];

/// Whether `name` is one of the theme's settings ([`SETTINGS`]).
pub fn is_setting(name: &str) -> bool {
    SETTINGS.iter().any(|(_, setting)| *setting == name)
}

/// The settings among `values` as rules of their elements, for a sheet.
pub fn setting_rules(values: &BTreeMap<String, String>) -> String {
    let mut css = String::new();
    for element in ["window", "session", "meter"] {
        let own: Vec<String> = SETTINGS
            .iter()
            .filter(|(of, _)| *of == element)
            .filter_map(|(_, name)| values.get(*name).map(|value| format!(" {name}: {value};")))
            .collect();
        if !own.is_empty() {
            css.push_str(&format!("{element} {{{} }}\n", own.concat()));
        }
    }
    css
}

/// A color token's custom property: `accent` is `--accent`, `track.headerBackground` is
/// `--track-headerBackground`.
pub fn token_property(key: &str) -> String {
    format!("--{}", key.replace('.', "-"))
}

/// The colors Suhina's base sheet (`suhina_theme_package::BASE_SHEET`) reads beyond the
/// color tokens, with Suhina Studio's values: the Arrangement's muted clips and track headers, the
/// browser's icons by the kind of item, the sample map's sounds by kind and an EQ's band hues. They are core properties a theme's sheet may set (`--sample-kick`), not
/// color tokens: the model and the theme editor do not hold them.
pub const BASE_COLORS: &[(&str, &str)] = &[
    ("--clip-mutedBackground", "#A9A6A0"),
    ("--clip-mutedSelectedBackground", "#BDBAB4"),
    ("--track-headerMutedBackground", "#A9A6A0"),
    ("--track-headerMutedSelectedBackground", "#B5B2AC"),
    ("--browser-icon-midi", "#F2D541"),
    ("--browser-icon-sample", "#4FC3F7"),
    ("--browser-icon-instrument", "#B38BFF"),
    ("--browser-icon-effect", "#FF9A3C"),
    ("--sample-kick", "#D06E5E"),
    ("--sample-snare", "#73AAC0"),
    ("--sample-clap", "#5EC0B0"),
    ("--sample-closedHat", "#C6AC5E"),
    ("--sample-openHat", "#D08F6E"),
    ("--sample-hat", "#D8C47A"),
    ("--sample-rim", "#8CA8E0"),
    ("--sample-tom", "#B074A4"),
    ("--sample-crash", "#E0A0C8"),
    ("--sample-ride", "#C8B8E8"),
    ("--sample-cymbal", "#A497CC"),
    ("--sample-percussion", "#8FC06E"),
    ("--sample-bass", "#A84F4F"),
    ("--sample-tonal", "#6EB0D0"),
    ("--sample-vocal", "#E8D0A0"),
    ("--sample-effect", "#9CC49C"),
    ("--sample-other", "#8A8680"),
    ("--eq-band", "#5FAFFA"),
    ("--eq-left", "#6FA8FF"),
    ("--eq-right", "#FF7A9A"),
    ("--eq-mid", "#F2C94C"),
    ("--eq-side", "#B58CFF"),
    ("--control-surface-1", "#E5484D"),
    ("--control-surface-2", "#F2C94C"),
    ("--control-surface-3", "#6FA8FF"),
    ("--control-surface-4", "#8BC48A"),
    ("--control-surface-5", "#FF7A9A"),
    ("--control-surface-6", "#FF9A3C"),
];

/// Whether `name` is one of the base sheet's own colors ([`BASE_COLORS`]).
pub fn is_base_color(name: &str) -> bool {
    BASE_COLORS.iter().any(|(color, _)| *color == name)
}

/// The core set as a style sheet: an `@property` rule for each color token and each of the base
/// sheet's own colors, with Suhina Studio's values (`suhina_theme_package::CORE_SHEET`, the one
/// place those values are written).
pub fn core_sheet() -> &'static str {
    suhina_theme_package::CORE_SHEET
}

/// The core set parsed, for the cascade's base tier: every color variable resolves to Suhina
/// Studio's value until a sheet sets it.
pub(in crate::kit) fn core_registrations() -> Option<&'static Sheet> {
    core_parsed()
}

/// Suhina Studio's value of the core color variable `variable` (a name without `--`): its
/// `initial-value` in the core sheet. `None` for a name the core sheet does not register as a
/// color.
pub fn initial_color(variable: &str) -> Option<egui::Color32> {
    static COLORS: OnceLock<BTreeMap<String, egui::Color32>> = OnceLock::new();
    COLORS
        .get_or_init(|| {
            core()
                .iter()
                .filter_map(|property| {
                    let color = super::native_css::color_of(property.initial.as_deref()?)?;
                    let name = property.name.strip_prefix("--")?;
                    Some((name.to_owned(), color))
                })
                .collect()
        })
        .get(variable)
        .copied()
}

fn core_parsed() -> Option<&'static Sheet> {
    static SHEET: OnceLock<Option<Sheet>> = OnceLock::new();
    SHEET.get_or_init(|| Sheet::parse(core_sheet()).ok()).as_ref()
}

/// The core properties, registered.
pub fn core() -> &'static [Registered] {
    core_parsed().map_or(&[], |sheet| sheet.properties.as_slice())
}

/// Whether `name` is one of the core properties.
pub fn is_core(name: &str) -> bool {
    core().iter().any(|p| p.name == name)
}

/// The values of the core properties that `theme` (the model) holds, as CSS text.
pub fn core_values(theme: &Theme) -> BTreeMap<String, String> {
    let mut values = BTreeMap::new();
    for (key, _) in super::theme::TOKENS {
        let variable = super::theme::variable_name(key);
        let color = theme.color(&variable);
        values.insert(format!("--{variable}"), hex_rgba(theme.rgba(&variable, color)));
    }
    let skin = &theme.skin;
    values.insert("meter-style".into(), skin.meter.name().into());
    values.insert("meter-segments".into(), skin.segments.to_string());
    values.insert("meter-intensity".into(), skin.meter_intensity.to_string());
    values.insert("artwork-fps".into(), skin.artwork_fps.to_string());
    values.insert(
        "liquid".into(),
        theme.liquid.map_or_else(|| "auto".into(), |l| format!("{} {} {}", l.panels, l.tracks, l.clips)),
    );
    for (name, gradient) in [
        ("panel-gradient", &theme.gradients.panels),
        ("track-gradient", &theme.gradients.tracks),
        ("clip-gradient", &theme.gradients.clips),
    ] {
        let text = gradient.as_ref().map_or_else(
            || "none".into(),
            |gradient| {
                let stops: Vec<String> =
                    gradient.stops.iter().map(|stop| format!("{} {}%", hex_rgba(stop.rgba()), stop.position)).collect();
                format!("{}deg, {}", gradient.angle, stops.join(", "))
            },
        );
        values.insert(name.into(), text);
    }
    values.insert(
        "backdrop-image".into(),
        if skin.background.is_some() { "url(\"background.png\")".into() } else { "none".into() },
    );
    values.insert("backdrop-opacity".into(), skin.background_opacity.to_string());
    values.insert("backdrop-blur".into(), skin.background_blur.to_string());
    for (name, value) in skin.session.entries() {
        values.insert(name.to_owned(), value.map_or_else(|| "auto".into(), |v| format!("{v}px")));
    }
    values
}

/// Sets the model from core property `values` (resolved, no `var()` left). Values that cannot be
/// read leave the model as it is, with a warning. `--background-image` only says whether the
/// theme has its background; the image itself is the theme's `background.png`.
pub fn apply_core(theme: &mut Theme, values: &BTreeMap<String, String>) -> Vec<String> {
    let mut warnings = Vec::new();
    // A color equal to Suhina Studio's is not one the theme sets, so it is left out of the map
    // (and one the theme set before is dropped when the values no longer differ).
    for (key, _) in super::theme::TOKENS {
        let variable = super::theme::variable_name(key);
        let Some(value) = values.get(&format!("--{variable}")) else { continue };
        match suhina_style::value::Color::parse(value) {
            Ok(suhina_style::value::Color::Rgba(rgba)) => theme.read_color(&variable, rgba),
            _ => warnings.push(format!("--{variable}: {value} is not a color")),
        }
    }
    let number = |name: &str, min: u8, max: u8| -> Option<Result<u8, String>> {
        let value = values.get(name)?;
        Some(
            value
                .trim()
                .trim_end_matches('%')
                .parse::<u8>()
                .ok()
                .filter(|n| (min..=max).contains(n))
                .ok_or_else(|| format!("{name}: {value} is not a whole number from {min} to {max}")),
        )
    };
    let mut set = |result: Option<Result<u8, String>>, slot: &mut u8| match result {
        Some(Ok(n)) => *slot = n,
        Some(Err(warning)) => warnings.push(warning),
        None => {}
    };
    let skin = &mut theme.skin;
    set(number("meter-segments", 4, 64), &mut skin.segments);
    set(number("meter-intensity", 0, 100), &mut skin.meter_intensity);
    set(number("artwork-fps", 1, 30), &mut skin.artwork_fps);
    set(number("backdrop-opacity", 0, 100), &mut skin.background_opacity);
    set(number("backdrop-blur", 0, 100), &mut skin.background_blur);
    if let Some(value) = values.get("meter-style") {
        skin.meter = match value.trim() {
            "continuous" => super::skin::MeterStyle::Continuous,
            "segmented" => super::skin::MeterStyle::Segmented,
            "needle" => super::skin::MeterStyle::Needle,
            "frames" => super::skin::MeterStyle::Frames,
            other => {
                warnings.push(format!("meter-style: unknown style {other}"));
                skin.meter
            }
        };
    }
    for (name, _) in skin.session.entries() {
        if let Some(value) = values.get(name)
            && let Err(error) = skin.session.set(name, value.trim())
        {
            warnings.push(format!("{name}: {error}"));
        }
    }
    if let Some(value) = values.get("backdrop-image") {
        match value.trim() {
            "none" => skin.background = None,
            image => match background_path(image) {
                // A path is resolved to the image by the theme's files; a loaded image stays.
                Some(path) if skin.background.as_deref().is_none_or(|b| !b.starts_with("data:")) => {
                    skin.background = Some(Arc::from(path))
                }
                Some(_) => {}
                None => {
                    warnings.push(format!("backdrop-image: {image} is not url(\"<file>.png\"), .jpg, .jpeg or .webp"))
                }
            },
        }
    }
    if let Some(value) = values.get("liquid") {
        let parts: Vec<Option<u8>> =
            value.split_whitespace().map(|n| n.parse::<u8>().ok().filter(|n| *n <= 100)).collect();
        match parts[..] {
            [_] if value.trim() == "auto" => theme.liquid = None,
            [Some(panels), Some(tracks), Some(clips)] => {
                theme.liquid = Some(super::liquid::Options { panels, tracks, clips })
            }
            _ => warnings.push(format!("liquid: {value} is auto or three strengths from 0 to 100")),
        }
    }
    for (name, slot) in [
        ("panel-gradient", &mut theme.gradients.panels),
        ("track-gradient", &mut theme.gradients.tracks),
        ("clip-gradient", &mut theme.gradients.clips),
    ] {
        let Some(value) = values.get(name) else { continue };
        match gradient(value) {
            Some(gradient) => *slot = gradient,
            None => warnings.push(format!("{name}: {value} is none or `<angle>deg, <color> <position>%, ...`")),
        }
    }
    warnings
}

/// The relative PNG `url("…")` names, inside the theme's folder: the style engine's own check of
/// `backdrop-image`, so a value it takes is one the theme loads.
fn background_path(value: &str) -> Option<String> {
    suhina_style::property::backdrop_path(value).map(str::to_owned)
}

/// `none`, or `<angle>deg, <color> <position>%, ...` with 2 to 8 stops (0 degrees runs left to
/// right, 90 top to bottom).
fn gradient(value: &str) -> Option<Option<super::gradient::Gradient>> {
    if value.trim() == "none" {
        return Some(None);
    }
    let mut parts = value.split(',').map(str::trim);
    let angle = parts.next()?.strip_suffix("deg")?.trim().parse::<u16>().ok().filter(|a| *a <= 360)?;
    let mut stops = Vec::new();
    for part in parts {
        let (color, position) = part.rsplit_once(char::is_whitespace)?;
        let position = position.strip_suffix('%')?.parse::<u8>().ok().filter(|p| *p <= 100)?;
        let suhina_style::value::Color::Rgba(rgba) = suhina_style::value::Color::parse(color.trim()).ok()? else {
            return None;
        };
        stops.push(super::gradient::Stop {
            position,
            color: egui::Color32::from_rgba_unmultiplied(rgba[0], rgba[1], rgba[2], rgba[3]),
            transparent_rgb: (rgba[3] == 0).then_some([rgba[0], rgba[1], rgba[2]]),
        });
    }
    (2..=8).contains(&stops.len()).then_some(Some(super::gradient::Gradient { angle, stops }))
}

/// Reads a theme's sheet: the properties it declares beyond the core set, every custom
/// property's value at the root from the sheet alone (its `:root` rules over the initial values, as a
/// 1280 by 800 window in the theme's color scheme, `light` or dark, sees them), and the sheet's
/// notices.
pub fn read(text: &str, light: bool) -> Result<SheetValues, String> {
    let sheet = Sheet::parse(text)?;
    let declared: Vec<Registered> = sheet.properties.iter().filter(|p| !is_core(&p.name)).cloned().collect();
    // Every variable the root sees, so a variant's value may refer to the theme's own.
    let base = sheet_values(&sheet, None, light)?;
    let mut notices: Vec<String> =
        sheet.notices.iter().map(|n| format!("line {}:{}: {}", n.line, n.column, n.message)).collect();
    notices.extend(former_settings(&sheet));
    Ok((declared, base, notices))
}

/// Every custom property's value at the root from `sheet`, with `variant`'s sheet above it, as a
/// 1280 by 800 window in the color scheme `light` (or dark) sees them.
fn root_variables(sheet: &Sheet, variant: Option<&Sheet>, light: bool) -> Result<BTreeMap<String, String>, String> {
    use suhina_style::cascade::{AppliedSheet, Layer, compute};
    use suhina_style::selector::{Element, Tree};
    let core = core_parsed().ok_or("the core theme properties do not parse")?;
    let tree = Tree::new(vec![Element::new("html", None)])?;
    let viewport = suhina_style::media::Viewport { width: 1280.0, height: 800.0, reduced_motion: false, light };
    let mut sheets = vec![
        AppliedSheet { sheet: core, layer: Layer::Base, root: None },
        AppliedSheet { sheet, layer: Layer::Theme, root: None },
    ];
    if let Some(variant) = variant {
        sheets.push(AppliedSheet { sheet: variant, layer: Layer::Variant, root: None });
    }
    let styles = compute(&tree, viewport, &sheets)?;
    Ok(styles.first().map(|style| style.variables().clone()).unwrap_or_default())
}

/// The styles the core sheet, `sheet` and `variant`'s give the element at the end of each of
/// `paths` (element names from `window` inward, each path its own line of elements under one
/// `window`), as a 1280 by 800 window in the color scheme `light` (or dark) sees them: a theme's
/// settings read from its sheets alone, as the theme editor shows them ([`setting_values`]). The
/// window's own settings come from the style engine (`native_css::settings_of`).
fn element_styles(
    sheet: &Sheet,
    variant: Option<&Sheet>,
    paths: &[&[&str]],
    light: bool,
) -> Result<Vec<suhina_style::cascade::ComputedStyle>, String> {
    use suhina_style::cascade::{AppliedSheet, Layer, compute};
    use suhina_style::selector::{Element, Tree};
    let core = core_parsed().ok_or("the core theme properties do not parse")?;
    let mut elements = vec![Element::new("html", None), Element::new("window", Some(0))];
    let mut ends = Vec::with_capacity(paths.len());
    for path in paths {
        let mut parent = 1;
        for name in path.iter().filter(|name| **name != "window") {
            elements.push(Element::new(name, Some(parent)));
            parent = elements.len() - 1;
        }
        ends.push(parent);
    }
    let tree = Tree::new(elements)?;
    let viewport = suhina_style::media::Viewport { width: 1280.0, height: 800.0, reduced_motion: false, light };
    let mut sheets = vec![AppliedSheet { sheet: core, layer: Layer::Base, root: None }];
    if let Some(agent) = super::native_css::user_agent() {
        sheets.push(AppliedSheet { sheet: agent, layer: Layer::UserAgent, root: None });
    }
    sheets.push(AppliedSheet { sheet, layer: Layer::Theme, root: None });
    if let Some(variant) = variant {
        sheets.push(AppliedSheet { sheet: variant, layer: Layer::Variant, root: None });
    }
    let styles = compute(&tree, viewport, &sheets)?;
    ends.iter().map(|&at| styles.get(at).cloned().ok_or_else(|| "a path's element has no style".to_owned())).collect()
}

/// The settings `sheet` gives its elements ([`SETTINGS`]), with `variant`'s sheet above it, as
/// text, as a 1280 by 800 dark window sees them: Suhina Studio's value for a setting the sheets
/// do not give. The user's sheet is not the theme's, and is left out.
fn setting_values(sheet: &Sheet, variant: Option<&Sheet>, light: bool) -> Result<BTreeMap<String, String>, String> {
    use suhina_style::property::Property;
    use suhina_style::value::{Length, Value};
    let elements = ["window", "session", "meter"];
    let paths: Vec<&[&str]> = elements.iter().map(std::slice::from_ref).collect();
    let styles = element_styles(sheet, variant, &paths, light)?;
    let mut values = setting_defaults();
    for (element, name) in SETTINGS {
        let Some(style) = elements.iter().position(|e| e == element).and_then(|at| styles.get(at)) else {
            continue;
        };
        let Some(property) = Property::from_name(name).filter(|p| style.authored(*p)) else { continue };
        let text = match style.get(property) {
            Value::Keyword(word) if !word.is_empty() => word.to_owned(),
            Value::Integer(n) => n.to_string(),
            Value::Length(Length::Px(n)) => format!("{n}px"),
            Value::Length(Length::Auto) => "auto".to_owned(),
            Value::Text(text) => text,
            _ => continue,
        };
        values.insert((*name).to_owned(), text);
    }
    Ok(values)
}

/// Suhina Studio's settings, as text.
fn setting_defaults() -> BTreeMap<String, String> {
    static DEFAULTS: OnceLock<BTreeMap<String, String>> = OnceLock::new();
    DEFAULTS
        .get_or_init(|| core_values(&Theme::default()).into_iter().filter(|(name, _)| is_setting(name)).collect())
        .clone()
}

/// What `sheet`, under `variant`, gives the root's custom properties and the elements' settings.
fn sheet_values(sheet: &Sheet, variant: Option<&Sheet>, light: bool) -> Result<BTreeMap<String, String>, String> {
    let mut values = root_variables(sheet, variant, light)?;
    values.extend(setting_values(sheet, variant, light)?);
    Ok(values)
}

/// Warnings for the settings `sheet` still gives as custom properties of the root, which are
/// no longer read (#1273), each naming the rule that sets it now.
fn former_settings(sheet: &Sheet) -> Vec<String> {
    let Ok(root) = root_variables(sheet, None, false) else { return Vec::new() };
    FORMER
        .iter()
        .filter(|(name, _)| root.contains_key(*name))
        .map(|(name, now)| format!("{name} is no longer read: the setting is now {now}"))
        .collect()
}

/// The registered property `name`: a core one or one `theme` declares.
pub fn registered<'a>(theme: &'a Theme, name: &str) -> Option<&'a Registered> {
    core().iter().chain(theme.vars.declared.iter()).find(|p| p.name == name)
}

/// `css` parsed. The last sheet parsed is kept, so the edits of one theme (each of which resolves
/// it again) do not parse a sheet near the size limit every time.
fn theme_sheet(css: &Arc<str>) -> Result<Arc<Sheet>, String> {
    thread_local! {
        static LAST: std::cell::RefCell<Option<(Arc<str>, Arc<Sheet>)>> = const { std::cell::RefCell::new(None) };
    }
    LAST.with(|last| {
        if let Some((key, sheet)) = &*last.borrow()
            && Arc::ptr_eq(key, css)
        {
            return Ok(sheet.clone());
        }
        let sheet = Arc::new(Sheet::parse(css)?);
        *last.borrow_mut() = Some((css.clone(), sheet.clone()));
        Ok(sheet)
    })
}

/// Sets the model from the theme's own values and the chosen variant's, and the Variant tier's
/// sheet. A variant value that does not match its property's syntax is skipped with a warning.
pub fn resolve(theme: &mut Theme) -> Vec<String> {
    let mut warnings = Vec::new();
    let mut merged = (*theme.vars.base).clone();
    let mut chosen = BTreeMap::new();
    for (name, value) in &theme.vars.values {
        // A variant holds values for the theme's declared controls (and Suhina's core
        // properties) only, no variables of its own.
        if registered(theme, name).is_none() && !is_setting(name) {
            warnings.push(format!("{name}: the theme declares no such control"));
            continue;
        }
        merged.insert(name.clone(), value.clone());
        chosen.insert(name.clone(), value.clone());
    }
    let resolved = match suhina_style::resolve_variables(&merged) {
        Ok(resolved) => resolved,
        Err(error) => {
            warnings.push(error);
            (*theme.vars.base).clone()
        }
    };
    let mut values = (*theme.vars.base).clone();
    for name in chosen.keys().cloned().collect::<Vec<_>>() {
        let name = &name;
        let value = resolved.get(name).cloned().unwrap_or_default();
        // A setting is checked as the model reads it (`meter-segments` from 4 to 64).
        let valid = if is_setting(name) {
            let one = [(name.clone(), value.clone())].into();
            apply_core(&mut Theme::default(), &one).is_empty()
        } else {
            registered(theme, name).map_or(!value.trim().is_empty(), |p| p.accepts(&value))
        };
        if valid {
            values.insert(name.clone(), value);
        } else {
            warnings.push(format!("{name}: {value} does not match the property's syntax"));
            chosen.remove(name);
        }
    }
    theme.vars.values.retain(|name, _| chosen.contains_key(name));
    theme.skin.variant = variant_sheet(&theme.vars.values);
    theme.skin.light = theme.light();
    // The theme's own variables that refer to a value the variant changes follow it, as they do
    // in the painted sheet.
    if let (Some(css), Some(variant)) = (theme.skin.css.as_ref(), theme.skin.variant.as_deref())
        && let (Ok(sheet), Ok(variant)) = (theme_sheet(css), Sheet::parse(variant))
        && let Ok(full) = sheet_values(&sheet, Some(&variant), theme.light())
    {
        values = full;
    }
    // Artwork's `var()` sees the root's custom properties, not the elements' settings.
    theme.skin.variables = Arc::new(
        values.iter().filter(|(name, _)| name.starts_with("--")).map(|(k, v)| (k.clone(), v.clone())).collect(),
    );
    warnings.extend(apply_core(theme, &values));
    theme.picture = picture(theme);
    match swatch(theme) {
        Ok([r, g, b, a]) => theme.swatch = Some(egui::Color32::from_rgba_unmultiplied(r, g, b, a)),
        Err(error) => {
            theme.swatch = None;
            warnings.push(format!("the swatch: {error}"));
        }
    }
    warnings
}

/// After the model was edited and [`sync`]ed: the variables the sheet gives under the variant's
/// values, and the thumbnail and swatch drawn from them, so the gallery shows the edited colors.
pub fn refresh_view(theme: &mut Theme) {
    match theme.skin.css.as_ref().map(theme_sheet) {
        Some(Ok(sheet)) => {
            let variant = theme.skin.variant.as_deref().map(Sheet::parse).transpose().ok().flatten();
            if let Ok(full) = root_variables(&sheet, variant.as_ref(), theme.light()) {
                theme.skin.variables = Arc::new(full);
            }
        }
        // A theme without a sheet (a JSON theme's): its base values under the variant's, as `resolve`.
        None => {
            let mut merged = (*theme.vars.base).clone();
            merged.extend(theme.vars.values.clone());
            merged.retain(|name, _| name.starts_with("--"));
            if let Ok(resolved) = suhina_style::resolve_variables(&merged) {
                theme.skin.variables = Arc::new(resolved);
            }
        }
        Some(Err(_)) => {}
    }
    theme.picture = picture(theme);
    theme.swatch = swatch(theme).ok().map(|[r, g, b, a]| egui::Color32::from_rgba_unmultiplied(r, g, b, a));
}

/// `theme`'s thumbnail for the variant it has chosen: `var()` takes the variant's root values,
/// colors as computed colors, since the SVG renderer has no `color-mix()`.
pub fn picture(theme: &Theme) -> Option<Arc<str>> {
    let source = theme.thumbnail.as_deref()?;
    Some(Arc::from(suhina_style::artwork::substitute(source, &theme.skin.variables).as_ref()))
}

/// The color of `theme`'s swatch for the variant it has chosen, from its sheet's `:root` rules
/// and registered properties (the core ones too) without applying it.
pub fn swatch(theme: &Theme) -> Result<[u8; 4], String> {
    let core = core_parsed().ok_or("the core theme properties do not parse")?;
    let sheet = match theme.skin.css.as_ref() {
        Some(css) => theme_sheet(css)?,
        None => Arc::new(Sheet::parse("")?),
    };
    let variant = theme.skin.variant.as_deref().map(Sheet::parse).transpose()?;
    suhina_theme_package::meta::swatch_color(&theme.meta.swatch, &[core], &sheet, variant.as_ref(), theme.light())
}

/// The variant's values as a `:root` rule and its settings as rules of their elements, or
/// nothing when it sets none.
pub fn variant_sheet(values: &BTreeMap<String, String>) -> Option<Arc<str>> {
    if values.is_empty() {
        return None;
    }
    let mut css = String::from(":root {");
    for (name, value) in values.iter().filter(|(name, _)| name.starts_with("--")) {
        css.push_str(&format!(" {name}: {value};"));
    }
    css.push_str(" }");
    let settings = setting_rules(values);
    if !settings.is_empty() {
        css.push('\n');
        css.push_str(&settings);
    }
    Some(Arc::from(css))
}

/// After the model was edited: the variant's values become every core value that differs from
/// what the theme's sheet gives for the variant's declared properties, keeping those values. A
/// core property the sheet derives from a declared one is not written, so it follows the next
/// change of that setting.
pub fn sync(theme: &mut Theme) {
    let model = core_values(theme);
    // The model does not hold the base sheet's own colors: a variant's value for one stays.
    theme.vars.values.retain(|name, _| (!is_core(name) || is_base_color(name)) && !is_setting(name));
    let sheet_values = values_with_declared(theme);
    for (name, value) in model {
        // A value written as `var(--x)` or `oklch(…)` that gives the same model stays as written.
        if sheet_values.get(&name).is_some_and(|sheet| same_value(&name, sheet, &value)) {
            continue;
        }
        theme.vars.values.insert(name, value);
    }
    theme.skin.variant = variant_sheet(&theme.vars.values);
}

/// The custom properties at the root from the theme's sheet under the variant's values, which
/// here are all for declared properties.
fn values_with_declared(theme: &Theme) -> Arc<BTreeMap<String, String>> {
    if let (Some(css), Some(variant)) = (theme.skin.css.as_deref(), variant_sheet(&theme.vars.values))
        && let (Ok(sheet), Ok(variant)) = (Sheet::parse(css), Sheet::parse(&variant))
        && let Ok(values) = sheet_values(&sheet, Some(&variant), theme.light())
    {
        return Arc::new(values);
    }
    theme.vars.base.clone()
}

/// Whether two values of the core property `name` give the same model.
fn same_value(name: &str, a: &str, b: &str) -> bool {
    if a.trim() == b.trim() {
        return true;
    }
    let mut first = Theme::default();
    let mut second = Theme::default();
    let (one, two) = ([(name.to_owned(), a.to_owned())].into(), [(name.to_owned(), b.to_owned())].into());
    apply_core(&mut first, &one).is_empty() && apply_core(&mut second, &two).is_empty() && first == second
}

/// A theme variant: values for a theme's declared controls, in `variants/<id>.json`, and its
/// name. A theme's default variant is its own values, not a file.
///
/// ```json
/// { "name": "Frost", "color-scheme": "light", "values": { "--accent": "#88c0d0" } }
/// ```
///
/// A variant that does not say its `color-scheme` has its theme's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Variant {
    /// The file's name without `.json`.
    pub id: String,
    pub name: String,
    /// Whether it is a light look (`Some(true)`) or a dark one; `None` is its theme's.
    pub light: Option<bool>,
    pub values: BTreeMap<String, String>,
}

/// Whether `id` can name a variant file: lower-case letters, digits and `-`.
pub fn is_variant_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !id.starts_with('-')
}

impl Variant {
    pub fn from_json(id: &str, text: &str) -> Result<(Self, Vec<String>), String> {
        if !is_variant_id(id) {
            return Err(format!("{id} cannot name a variant"));
        }
        let root: serde_json::Value = serde_json::from_str(text).map_err(|e| format!("{id}: not JSON: {e}"))?;
        let root = root.as_object().ok_or_else(|| format!("{id}: a variant is a JSON object"))?;
        let mut warnings = Vec::new();
        let name = match root.get("name").and_then(|n| n.as_str()).map(str::trim) {
            Some(name) if !name.is_empty() && name.chars().count() <= 64 && !name.chars().any(char::is_control) => {
                name.to_owned()
            }
            _ => {
                warnings.push(format!("{id}: a variant's name is text of 1 to 64 characters"));
                id.to_owned()
            }
        };
        let scheme = suhina_theme_package::meta::COLOR_SCHEME;
        for key in root.keys().filter(|key| !matches!(key.as_str(), "name" | "values" | "$schema") && *key != scheme) {
            warnings
                .push(format!("{id}: {key} is not part of a variant, which holds a name, a color scheme and values"));
        }
        let light = match root.get(scheme).map(suhina_theme_package::meta::scheme) {
            None => None,
            Some(Ok(light)) => Some(light),
            Some(Err(error)) => {
                warnings.push(format!("{id}: {error}"));
                None
            }
        };
        let mut values = BTreeMap::new();
        if let Some(object) = root.get("values").and_then(|v| v.as_object()) {
            for (name, value) in object.iter().take(MAX_VALUES) {
                match value.as_str() {
                    Some(value)
                        if (name.starts_with("--") || is_setting(name))
                            && name.len() <= 128
                            && value.len() <= MAX_VALUE_BYTES
                            && !value.contains([';', '{', '}']) =>
                    {
                        values.insert(name.clone(), value.trim().to_owned());
                    }
                    _ => warnings.push(format!("{id}: {name} is not a custom property or a setting with a text value")),
                }
            }
            if object.len() > MAX_VALUES {
                warnings.push(format!("{id}: only the first {MAX_VALUES} values are read"));
            }
        }
        Ok((Self { id: id.to_owned(), name, light, values }, warnings))
    }

    pub fn to_json(&self) -> String {
        let mut root = serde_json::Map::new();
        root.insert("name".into(), self.name.clone().into());
        if let Some(light) = self.light {
            let scheme = suhina_theme_package::meta::scheme_name(light);
            root.insert(suhina_theme_package::meta::COLOR_SCHEME.into(), scheme.into());
        }
        let values: serde_json::Map<String, serde_json::Value> =
            self.values.iter().map(|(k, v)| (k.clone(), v.clone().into())).collect();
        root.insert("values".into(), values.into());
        serde_json::to_string_pretty(&serde_json::Value::Object(root)).unwrap_or_default() + "\n"
    }
}

/// A theme with the variant `variant` chosen (or its own values with `None`), and warnings
/// about values it could not use.
pub fn with_variant(theme: &Theme, variant: Option<&Variant>) -> (Theme, Vec<String>) {
    let mut chosen = theme.clone();
    chosen.vars.values = variant.map(|v| v.values.clone()).unwrap_or_default();
    chosen.vars.variant = variant.map(|v| v.id.clone());
    chosen.vars.variant_name = variant.map(|v| v.name.clone());
    chosen.vars.light = variant.and_then(|v| v.light);
    let warnings = resolve(&mut chosen);
    (chosen, warnings)
}

impl Variant {
    /// The variant `theme` has chosen, as its file holds it.
    pub fn of(theme: &Theme) -> Option<Self> {
        let id = theme.vars.variant.clone()?;
        Some(Self {
            name: theme.vars.variant_name.clone().unwrap_or_else(|| id.clone()),
            id,
            light: theme.vars.light,
            values: theme.vars.values.clone(),
        })
    }
}

/// The theme and variant an entry's id names: `nord` is the theme `nord` with its own values,
/// `nord@frost` its variant `frost`.
pub fn split_id(id: &str) -> (&str, Option<&str>) {
    match id.split_once('@') {
        Some((theme, variant)) => (theme, Some(variant)),
        None => (id, None),
    }
}

#[cfg(test)]
#[path = "theme_vars_tests.rs"]
mod tests;
