// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Finding the installed plug-in a project's device stands for (ADR 0006, decision 8).
//!
//! A project names a plug-in by the id it had when it was saved, which is often not one that is
//! installed now: the project used the VST2 build, or an older version. The catalog is searched
//! in order of how sure the answer is:
//!
//! 1. [`How::Same`]: the same class id (VST3) or plug-in id (CLAP).
//! 2. [`How::Declared`]: an installed VST3 plug-in says it replaces this one and opens its saved
//!    state ([`PluginInfo::replaces`]).
//! 3. [`How::Vst2Id`]: a VST3 plug-in whose class id is derived from the VST2 plug-in's id, the
//!    VST 3 SDK's documented convention for a VST3 version that stands in for a VST2 one.
//! 4. [`How::SameName`]: a VST3 plug-in with the same name once build words (`x64`, `64bit`)
//!    and a leading vendor name are set aside, so `Vendor Product 3 x64` finds `Product 3` by
//!    Vendor; or one whose name lacks the saved name's number but whose version starts with
//!    it (`Synth 5` finds a `Synth` whose version is 5.x).
//! 5. [`How::NewerVersion`]: the same name with a higher version number (`Synth` finds
//!    `Synth 2`, `Product 2` finds `Product 3`); the nearest newer version is taken.
//!
//! Only the first three promise that the saved state carries over; for the last two the state
//! is handed over and the plug-in decides whether it reads it.

use crate::scan::{Catalog, PluginInfo};

/// How the installed plug-in was found, most certain first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum How {
    Same,
    Declared,
    Vst2Id,
    SameName,
    NewerVersion,
    /// The scanned VST2 plug-in itself, loaded by the VST2 host (ADR 0022): the state is
    /// the plug-in's own form. A project's VST2 plug-in still prefers a VST3 or CLAP copy
    /// when one is installed (ADR 0006 decision 8), so this is the last resort.
    Itself,
}

impl How {
    pub fn name(self) -> &'static str {
        match self {
            How::Same => "same",
            How::Declared => "declared",
            How::Vst2Id => "vst2-id",
            How::SameName => "same-name",
            How::NewerVersion => "newer-version",
            How::Itself => "itself",
        }
    }

    /// Whether the plug-in promises to read the saved state.
    pub fn keeps_state(self) -> bool {
        matches!(self, How::Same | How::Declared | How::Vst2Id | How::Itself)
    }
}

/// An installed plug-in found for a project's device.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Match<'a> {
    pub plugin: &'a PluginInfo,
    pub how: How,
}

/// `VST` as the first three bytes of a class id derived from a VST2 id; controllers use `VSE`.
const VST2_PREFIXES: [&str; 2] = ["565354", "565345"];

/// The class id a VST3 version of the VST2 plug-in `id` named `name` gets by the VST 3 SDK's
/// convention: `VST`, the VST2 id, then the first nine bytes of the name in lower case (zeros
/// after its end), as 32 hex digits.
pub fn vst2_class_id(id: u32, name: &str) -> String {
    let mut text = format!("{}{id:08X}", VST2_PREFIXES[0]);
    let mut bytes = name.bytes().map(|b| b.to_ascii_lowercase()).chain(std::iter::repeat(0));
    for _ in 0..9 {
        text.push_str(&format!("{:02X}", bytes.next().unwrap_or(0)));
    }
    text
}

/// Whether `class_id` is derived from the VST2 id `id` (the name part is not compared: a
/// project keeps the name a host showed, which need not be the one the id was made from).
pub fn derived_from(class_id: &str, id: u32) -> bool {
    let wanted = format!("{id:08X}");
    VST2_PREFIXES.iter().any(|prefix| {
        class_id.get(..6).is_some_and(|p| p.eq_ignore_ascii_case(prefix))
            && class_id.get(6..14).is_some_and(|i| i.eq_ignore_ascii_case(&wanted))
    })
}

/// Words that say how a plug-in was built rather than what it is.
const BUILD_WORDS: &[&str] =
    &["x64", "x86", "x86_64", "64", "64bit", "32bit", "vst", "vst2", "vst3", "(x64)", "stereo"];

/// A name's words in lower case without build words; `Pump-64bit` and `XYZ_x64` lose the
/// build suffix too.
fn words(name: &str) -> Vec<String> {
    let mut list = Vec::new();
    for word in name.split(|c: char| c.is_whitespace() || c == '_') {
        let mut word = word.to_lowercase();
        for suffix in ["-64bit", "-x64", "(x64)", ".64"] {
            if let Some(stem) = word.strip_suffix(suffix) {
                word = stem.to_string();
            }
        }
        if !word.is_empty() && !BUILD_WORDS.contains(&word.as_str()) {
            list.push(word);
        }
    }
    list
}

/// `name`'s words with `vendor`'s leading words taken off when the name starts with them.
fn product_words(name: &str, vendor: &str) -> Vec<String> {
    let name = words(name);
    // Vendor names carry company words ("Vendor DSP, LLC"); compare the first word only.
    let vendor = words(vendor).into_iter().next().map(|w| w.trim_end_matches(',').to_string());
    match (name.split_first(), vendor) {
        (Some((first, rest)), Some(vendor)) if *first == vendor && !rest.is_empty() => rest.to_vec(),
        _ => name,
    }
}

/// A product's words split into its name and version number: `synth 2` is (`synth`, 2), a
/// name without a number is version 1. A number joined to the last word counts (`Heater2`), and
/// so does the one number word inside a name (`suite 8 imager` is (`suite imager`, 8): suites
/// put the version between the brand and the module).
fn versioned(words: &[String]) -> (Vec<String>, u32) {
    let Some((last, rest)) = words.split_last() else { return (Vec::new(), 1) };
    if let Ok(number) = last.parse::<u32>() {
        return (rest.to_vec(), number);
    }
    let numbers: Vec<usize> =
        (1..rest.len()).filter(|&i| rest.get(i).is_some_and(|w| w.parse::<u32>().is_ok())).collect();
    if let [at] = numbers.as_slice()
        && let Some(number) = rest.get(*at).and_then(|w| w.parse::<u32>().ok())
    {
        let base = words.iter().enumerate().filter(|(i, _)| i != at).map(|(_, w)| w.clone()).collect();
        return (base, number);
    }
    let stem = last.trim_end_matches(|c: char| c.is_ascii_digit());
    let digits = last.get(stem.len()..).unwrap_or_default();
    if (1..=2).contains(&digits.len())
        && stem.chars().last().is_some_and(char::is_alphabetic)
        && let Ok(number) = digits.parse::<u32>()
    {
        let mut base = rest.to_vec();
        base.push(stem.to_string());
        return (base, number);
    }
    (words.to_vec(), 1)
}

/// The first number of a version (`5` of `5.1.0`).
fn major_version(version: &str) -> Option<u32> {
    let digits: String = version.trim().chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

/// Whether this program loads `plugin` in its own host, not the 32-bit bridge.
fn native(plugin: &PluginInfo) -> bool {
    crate::arch::incompatible(&plugin.path).is_none()
}

/// The first of `candidates`, or where there are several (a 64-bit and a 32-bit copy of one
/// plug-in, the second loaded through the bridge), the first that runs natively. The files'
/// headers are read only when there are several.
fn native_first<'a>(candidates: impl Iterator<Item = &'a PluginInfo>) -> Option<&'a PluginInfo> {
    natives(candidates).first().copied()
}

/// `candidates` that run natively, or all of them when none does (or there is only one, whose
/// header is then not read). A 64-bit and a 32-bit copy of one plug-in are told apart this way
/// before anything else is compared, so a 32-bit copy the bridge admitted never changes which
/// installed plug-in a project finds.
fn natives<'a>(candidates: impl Iterator<Item = &'a PluginInfo>) -> Vec<&'a PluginInfo> {
    let all: Vec<&PluginInfo> = candidates.collect();
    if all.len() < 2 {
        return all;
    }
    let native: Vec<&PluginInfo> = all.iter().copied().filter(|p| native(p)).collect();
    if native.is_empty() { all } else { native }
}

impl Catalog {
    fn vst3_plugins(&self) -> impl Iterator<Item = &PluginInfo> {
        self.plugins().filter(|p| p.format() == "vst3")
    }

    /// The installed plug-in for a VST3 device with class id `id`, saved under `name`.
    pub fn match_vst3(&self, id: &str, name: &str) -> Option<Match<'_>> {
        let found = |how, plugin| Some(Match { plugin, how });
        if let Some(plugin) = native_first(self.vst3_plugins().filter(|p| p.id.eq_ignore_ascii_case(id))) {
            return found(How::Same, plugin);
        }
        if let Some(plugin) =
            native_first(self.vst3_plugins().filter(|p| p.replaces.iter().any(|r| r.eq_ignore_ascii_case(id))))
        {
            return found(How::Declared, plugin);
        }
        self.match_name(name)
    }

    /// The installed plug-in for a VST2 device with id `id`, saved under `name`.
    pub fn match_vst2(&self, id: u32, name: &str) -> Option<Match<'_>> {
        let found = |how, plugin| Some(Match { plugin, how });
        if let Some(plugin) =
            native_first(self.vst3_plugins().filter(|p| p.replaces.iter().any(|r| derived_from(r, id))))
        {
            return found(How::Declared, plugin);
        }
        // The original itself, when it is installed, before a VST3 whose class id only follows
        // the id convention: such a VST3 promises no state conversion, and one can answer the
        // saved VST2 state with yes and read none of it (ADR 0006 decision 8, Amendment: the
        // VST2 itself first). Identical product metadata at multiple paths is one installed
        // product; distinct products sharing an id remain ambiguous.
        let wanted = format!("{id:08X}");
        // Of a 64-bit and a 32-bit copy (the bridge loads the second) only the ones that run
        // natively are compared, so installing the bridge never moves a project to the 32-bit
        // copy, nor makes a native copy ambiguous because a 32-bit one has another version.
        let itself = natives(self.plugins().filter(|p| p.format() == "vst2" && p.id == wanted));
        if let Some(first) = itself.first() {
            let same_product = itself.iter().all(|other| {
                other.name == first.name
                    && other.vendor == first.vendor
                    && other.version == first.version
                    && other.features == first.features
            });
            if same_product {
                return found(How::Itself, first);
            }
        }
        let exact = vst2_class_id(id, name);
        let derived = || self.vst3_plugins().filter(|p| derived_from(&p.id, id));
        if let Some(plugin) =
            native_first(derived().filter(|p| p.id.eq_ignore_ascii_case(&exact))).or_else(|| native_first(derived()))
        {
            return found(How::Vst2Id, plugin);
        }
        self.match_name(name)
    }

    /// The installed plug-in for a CLAP device with id `id`, saved under `name`.
    pub fn match_clap(&self, id: &str, name: &str) -> Option<Match<'_>> {
        match native_first(self.plugins().filter(|p| p.format() == "clap" && p.id == id)) {
            Some(plugin) => Some(Match { plugin, how: How::Same }),
            None => self.match_name(name),
        }
    }

    /// The installed AUv2 for an Audio Unit device with component triple `id`, saved under
    /// `name`. A unit is the same product by its triple; a name is the fallback, within AUv2
    /// only.
    pub fn match_au(&self, id: &str, name: &str) -> Option<Match<'_>> {
        let v2 = || self.plugins().filter(|p| p.format() == "au" && !p.id.starts_with("au3:"));
        if let Some(plugin) = native_first(v2().filter(|p| p.id.eq_ignore_ascii_case(id))) {
            return Some(Match { plugin, how: How::Same });
        }
        native_first(v2().filter(|p| p.name.eq_ignore_ascii_case(name)))
            .map(|plugin| Match { plugin, how: How::SameName })
    }

    /// The installed AUv3 for an Audio Unit device with id `id` (the component triple prefixed
    /// `au3:`), saved under `name`.
    pub fn match_au3(&self, id: &str, name: &str) -> Option<Match<'_>> {
        let v3 = || self.plugins().filter(|p| p.format() == "au" && p.id.starts_with("au3:"));
        if let Some(plugin) = native_first(v3().filter(|p| p.id.eq_ignore_ascii_case(id))) {
            return Some(Match { plugin, how: How::Same });
        }
        native_first(v3().filter(|p| p.name.eq_ignore_ascii_case(name)))
            .map(|plugin| Match { plugin, how: How::SameName })
    }

    /// A VST3 plug-in by name: the same product, or else its nearest newer version.
    fn match_name(&self, name: &str) -> Option<Match<'_>> {
        if words(name).is_empty() {
            return None;
        }
        // The saved name may itself start with the vendor ("Vendor Product 2"), so each
        // installed plug-in's vendor is taken off both sides.
        let same = |p: &PluginInfo| product_words(name, &p.vendor) == product_words(&p.name, &p.vendor);
        if let Some(plugin) = native_first(self.vst3_plugins().filter(|p| same(p))) {
            return Some(Match { plugin, how: How::SameName });
        }
        // The number in the saved name is the installed one's version: `Synth 5` is `Synth`
        // 5.x.
        let numbered = |p: &PluginInfo| {
            let saved = product_words(name, &p.vendor);
            let (base, number) = versioned(&saved);
            base.len() < saved.len()
                && base == product_words(&p.name, &p.vendor)
                && major_version(&p.version) == Some(number)
        };
        if let Some(plugin) = native_first(self.vst3_plugins().filter(|p| numbered(p))) {
            return Some(Match { plugin, how: How::SameName });
        }
        let newer: Vec<(u32, &PluginInfo)> = self
            .vst3_plugins()
            .filter_map(|p| {
                let (base, old) = versioned(&product_words(name, &p.vendor));
                let (installed, new) = versioned(&product_words(&p.name, &p.vendor));
                (!base.is_empty() && base == installed && new > old).then_some((new, p))
            })
            .collect();
        let nearest = newer.iter().map(|(version, _)| *version).min()?;
        native_first(newer.iter().filter(|(version, _)| *version == nearest).map(|(_, p)| *p))
            .map(|plugin| Match { plugin, how: How::NewerVersion })
    }
}

#[cfg(test)]
#[path = "matching_tests.rs"]
mod tests;
