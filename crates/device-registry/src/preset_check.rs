// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! What a preset file must be to be shared with others (`docs/spec/preset-rules.md`): the check
//! `suhina-cli preset check` and the stock presets' test run, and the rules the website follows.
//! The app's own reader stays lenient with a person's own files; this check trusts nothing.

use std::fmt::{self, Write};

use serde::de::{Deserialize, Deserializer, Error, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Value};
use suhina_device_api::{DeviceInfo, ParamInfo, Role};

use super::{
    DEVICES, MAX_PRESET_DESCRIPTION, MAX_PRESET_NAME, MAX_PRESET_TAG, MAX_PRESET_TAGS, PRESET_VERSION, Preset,
    builtin_file_key, check_preset_name, info, is_file_device, pack_files, read_preset_file,
};

/// The largest preset file that is shared, in bytes: it has to fit in one GitHub comment.
pub const MAX_SHARED_PRESET_BYTES: usize = 60_000;
/// The most preset files in one submission.
pub const MAX_SHARED_PRESETS: usize = 20;

/// The fields a preset file may have.
const FIELDS: [&str; 11] =
    ["format", "version", "device", "role", "name", "author", "artist", "description", "tags", "file", "params"];
/// The oldest version whose values are all read as they are. The website takes no older one, since it
/// cannot tell which values the reader moves; the check here can, and stock presets have older ones.
const OLDEST_AS_READ: u64 = 3;
/// The device whose presets are not shared yet. The rules still list it: no preset takes its name.
const NOT_SHARED: &str = "instrument";
/// The longest file name Linux and macOS take, in bytes.
const MAX_FILE_NAME_BYTES: usize = 255;
/// The most faults told of one file: a file made to be wrong has thousands.
const MAX_FAULTS: usize = 20;
/// The most characters of a file's own text a message repeats.
const EXCERPT: usize = 40;

/// The code points no text may hold: control characters, characters that show nothing or change
/// the direction or look of the text around them, and private-use characters. Listed by number, as
/// the website lists them, since each program's own Unicode tables differ.
const HIDDEN_RANGES: [(u32, u32); 22] = [
    (0x0000, 0x001f),
    (0x007f, 0x009f),
    (0x00ad, 0x00ad),
    (0x034f, 0x034f),
    (0x061c, 0x061c),
    (0x115f, 0x1160),
    (0x17b4, 0x17b5),
    (0x180b, 0x180f),
    (0x200b, 0x200f),
    (0x2028, 0x202e),
    (0x2060, 0x206f),
    (0x2800, 0x2800),
    (0x3164, 0x3164),
    (0xd800, 0xf8ff),
    (0xfdd0, 0xfdef),
    (0xfe00, 0xfe0f),
    (0xfeff, 0xfeff),
    (0xffa0, 0xffa0),
    (0xfff0, 0xffff),
    (0x1bca0, 0x1bca3),
    (0x1d173, 0x1d17a),
    (0xe0000, 0x10ffff),
];

/// One thing that keeps a preset file from being shared. Its text is one line and safe to print:
/// what it repeats of the file is short, and hidden characters are written as their numbers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PresetFault {
    /// The file's field that is wrong, or `file` for the file as a whole.
    pub field: &'static str,
    pub reason: String,
}

impl PresetFault {
    fn new(field: &'static str, reason: impl AsRef<str>) -> Self {
        Self { field, reason: printable(reason.as_ref()) }
    }
}

impl fmt::Display for PresetFault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.field, self.reason)
    }
}

/// Fill a blank author in an export copy only. Parse strictly so re-encoding cannot
/// hide duplicate fields. The caller still checks the exact bytes that will be shared.
pub fn with_default_author(data: &[u8], author: &str) -> Option<Vec<u8>> {
    if author.is_empty() || data.len() > MAX_SHARED_PRESET_BYTES {
        return None;
    }
    let Strict(Value::Object(mut file)) = serde_json::from_slice(data).ok()? else { return None };
    match file.get("author") {
        None => (),
        Some(Value::String(name)) if name.trim().is_empty() => (),
        _ => return None,
    }
    file.insert("author".into(), Value::String(author.to_owned()));
    serde_json::to_vec(&file).ok()
}

/// What keeps the preset file `data` from being shared; empty for one that can be.
pub fn check_shared_preset(data: &[u8]) -> Vec<PresetFault> {
    let mut faults = match read_shared(data) {
        Ok(_) => return Vec::new(),
        Err(faults) => faults,
    };
    if faults.len() > MAX_FAULTS {
        let more = faults.len() - MAX_FAULTS;
        faults.truncate(MAX_FAULTS);
        faults.push(PresetFault::new("file", format!("{more} more faults")));
    }
    faults
}

/// The preset of a file that can be shared, or everything wrong with it.
pub(crate) fn read_shared(data: &[u8]) -> Result<Preset, Vec<PresetFault>> {
    let refuse = |field, reason: String| Err(vec![PresetFault::new(field, reason)]);
    if data.len() > MAX_SHARED_PRESET_BYTES {
        return refuse("file", format!("is over {MAX_SHARED_PRESET_BYTES} bytes"));
    }
    let file = match serde_json::from_slice::<Strict>(data) {
        Ok(Strict(Value::Object(file))) => file,
        Ok(_) => return refuse("file", "is not a preset file".into()),
        Err(e) => return refuse("file", format!("is not a preset file: {e}")),
    };
    match file.get("format").and_then(Value::as_str) {
        Some("suhina-preset") => {}
        Some("suhina-device-group") => {
            return refuse("format", "is a drum kit's, and only presets of one device are shared".into());
        }
        _ => return refuse("format", "is not \"suhina-preset\"".into()),
    }
    if !file.get("version").and_then(Value::as_u64).is_some_and(|v| (1..=PRESET_VERSION).contains(&v)) {
        return refuse("version", format!("is not a whole number from 1 to {PRESET_VERSION}"));
    }
    let Some(id) = file.get("device").and_then(Value::as_str) else {
        return refuse("device", "is missing or not text".into());
    };
    let Some(info) = info(id) else {
        return refuse("device", format!("{} is not a built-in device", excerpt(id)));
    };
    if id == NOT_SHARED {
        return refuse(
            "device",
            "Instrument presets are not shared yet: one can bring a sample or model file of its own".into(),
        );
    }

    let mut faults: Vec<PresetFault> = file
        .keys()
        .filter(|field| !FIELDS.contains(&field.as_str()))
        .map(|field| PresetFault::new("file", format!("a preset has no field {}", excerpt(field))))
        .collect();
    let role = role_name(info.role);
    if file.get("role").and_then(Value::as_str) != Some(role) {
        faults.push(PresetFault::new("role", format!("is not \"{role}\", which {} is", info.name)));
    }
    texts(&file, info, &mut faults);
    if let Some(named) = file.get("file") {
        faults.extend(file_fault(named, info).map(|reason| PresetFault::new("file", reason)));
    }
    let values = file.get("params").and_then(Value::as_object);
    match values {
        Some(values) => params(values, info, &mut faults),
        None => faults.push(PresetFault::new("params", "is missing or not an object")),
    }
    if !faults.is_empty() {
        return Err(faults);
    }

    // The app's reader has the last word on what only it knows.
    let preset = match read_preset_file(data) {
        Ok((preset, _)) => preset,
        Err(e) => return refuse("file", e),
    };
    // A file from before a device changed can hold values the reader moves to others.
    let moved = preset.params.iter().find_map(|(id, read)| {
        let value = values?.get(*id)?.as_f64()?;
        (value != *read)
            .then(|| format!("{id} is {value:?}, which this Suhina reads as {read:?}; save the preset again"))
    });
    match moved {
        Some(reason) => refuse("params", reason),
        None => Ok(preset),
    }
}

fn role_name(role: Role) -> &'static str {
    match role {
        Role::Effect => "effect",
        Role::MidiEffect => "midi_effect",
        Role::Instrument => "instrument",
    }
}

/// The name, the people, the description and the tags.
fn texts(file: &Map<String, Value>, info: &DeviceInfo, faults: &mut Vec<PresetFault>) {
    for (field, required, limit) in [
        ("name", true, MAX_PRESET_NAME),
        ("author", true, MAX_PRESET_NAME),
        ("artist", false, MAX_PRESET_NAME),
        ("description", false, MAX_PRESET_DESCRIPTION),
    ] {
        let reason = match file.get(field) {
            None if required => Some("is missing".into()),
            None => None,
            Some(Value::String(text)) => text_fault(text, limit).or_else(|| {
                if text.trim().is_empty() {
                    required.then(|| "is empty".into())
                } else {
                    name_fault(text, info).filter(|_| field == "name")
                }
            }),
            Some(_) => Some("is not text".into()),
        };
        faults.extend(reason.map(|reason| PresetFault::new(field, reason)));
    }

    let mut tag = |reason: String| faults.push(PresetFault::new("tags", reason));
    let tags = match file.get("tags") {
        None => return tag("a shared preset has at least one".into()),
        Some(Value::Array(tags)) if tags.is_empty() => return tag("a shared preset has at least one".into()),
        Some(Value::Array(tags)) => tags,
        Some(_) => return tag("is not a list".into()),
    };
    if tags.len() > MAX_PRESET_TAGS {
        tag(format!("there are {}, over the limit of {MAX_PRESET_TAGS}", tags.len()));
    }
    let mut seen = std::collections::HashSet::new();
    for text in tags {
        let Some(text) = text.as_str() else {
            tag("a tag is not text".into());
            continue;
        };
        if let Some(reason) = text_fault(text, MAX_PRESET_TAG) {
            tag(format!("{} {reason}", excerpt(text)));
        } else if text.trim().is_empty() {
            tag("a tag is empty".into());
        } else if !seen.insert(text.trim().to_lowercase()) {
            tag(format!("{} is there twice", excerpt(text)));
        }
    }
}

/// What is wrong with a text people read, of at most `limit` characters, whichever field it is in:
/// the words that follow the field's name in a message.
pub fn preset_text_fault(text: &str, limit: usize) -> Option<String> {
    text_fault(text, limit)
}

/// What is wrong with a text people read, of at most `limit` characters, whichever field it is in.
/// It is looked at as the file gives it: trimmed first, a line break on its own would not be seen,
/// and spaces that push the text out of what the reader keeps would not be counted.
fn text_fault(text: &str, limit: usize) -> Option<String> {
    if let Some(hidden) = text.chars().find(|c| is_hidden(*c)) {
        return Some(format!("has a control or hidden character, U+{:04X}", u32::from(hidden)));
    }
    let count = text.chars().count();
    if count > limit {
        return Some(format!("is {count} characters, over the limit of {limit}"));
    }
    if text.split_whitespace().any(is_address) {
        return Some("has a web address".into());
    }
    if text.split_whitespace().any(is_path) {
        return Some("has a file's path".into());
    }
    None
}

/// What is wrong with a preset's name, which is also its file's name and gives its key.
fn name_fault(name: &str, info: &DeviceInfo) -> Option<String> {
    let name = name.trim();
    if check_preset_name(name).is_err() {
        return Some(
            "cannot be a file's name: it has one of / \\ : * ? \" < > |, starts or ends with a period, or is kept by \
             Windows"
                .into(),
        );
    }
    if format!("{name}.{}.preset.suhina", info.id).len() > MAX_FILE_NAME_BYTES {
        return Some("is too long for a file's name".into());
    }
    if !name.to_lowercase().contains(|c: char| c.is_ascii_alphanumeric()) {
        return Some("needs a letter from a to z or a digit".into());
    }
    if DEVICES.iter().any(|device| device.name.eq_ignore_ascii_case(name)) {
        return Some("is a device's own: the two would look the same in a list".into());
    }
    None
}

/// Whether a word is a web address. A name with a period in it ("No.2") is not taken for one.
fn is_address(word: &str) -> bool {
    let word = word.trim_start_matches(['(', '[', '<', '"', '\'']).to_ascii_lowercase();
    word.contains("://") || word.starts_with("www.") || word.starts_with("mailto:")
}

/// Whether a word is a path to a file. A slash alone does not make one: "mid/side" and "24/7" are
/// honest words, and so is "/pad", but "/take.wav" names a file.
fn is_path(word: &str) -> bool {
    let word = word.trim_start_matches(['(', '[', '<', '"', '\'']);
    let drive = matches!(word.as_bytes(), [letter, b':', b'/' | b'\\', ..] if letter.is_ascii_alphabetic());
    let parts: Vec<&str> = word.split(['/', '\\']).collect();
    let names_a_file = |part: &str| {
        part.rsplit_once('.')
            .is_some_and(|(stem, ending)| !stem.is_empty() && ending.starts_with(|c: char| c.is_ascii_alphabetic()))
    };
    drive
        || word.matches('\\').count() > 1
        || (parts.len() > 1 && (parts.contains(&"..") || matches!(parts.first(), Some(&"." | &"~"))))
        || (word.starts_with('/')
            && (parts.iter().filter(|part| !part.is_empty()).count() > 1
                || parts.iter().any(|part| names_a_file(part))))
}

/// What is wrong with the file a preset names: only one that ships with its device is shared.
fn file_fault(named: &Value, info: &DeviceInfo) -> Option<String> {
    let Some(named) = named.as_str() else {
        return Some("is not text".into());
    };
    if !is_file_device(&info.id) {
        return Some(format!("names a file, which {} does not run", info.name));
    }
    if pack_files(&info.id).iter().any(|(name, _)| builtin_file_key(&info.id, name) == named) {
        return None;
    }
    let what = if is_address(named) {
        "is a web address"
    } else if named.starts_with("builtin:") {
        "does not ship with the device"
    } else {
        "is a file of the sender's own"
    };
    Some(format!("{} {what}; a shared preset uses only the files that ship with {}", excerpt(named), info.name))
}

/// The values a shared preset may give `param`. The EQ's audition is passing state that no preset
/// holds, so it stays at its default, off.
fn range(info: &DeviceInfo, param: &ParamInfo) -> (f64, f64) {
    if info.id == "eq" && suhina_model::EQ_PASSING.contains(&&*param.id) {
        (param.default, param.default)
    } else {
        (param.min, param.max)
    }
}

/// Every parameter of the device, each in its range, and no other.
fn params(values: &Map<String, Value>, info: &DeviceInfo, faults: &mut Vec<PresetFault>) {
    let mut fault = |reason: String| faults.push(PresetFault::new("params", reason));
    for param in info.params.iter() {
        let id = &param.id;
        let (min, max) = range(info, param);
        match values.get(&**id).map(Value::as_f64) {
            None => fault(format!("{id} is missing")),
            Some(None) => fault(format!("{id} is not a number")),
            Some(Some(value)) if !(min..=max).contains(&value) => {
                fault(format!("{id} is {value:?}, outside {min} to {max}"));
            }
            Some(Some(_)) => {}
        }
    }
    for id in values.keys().filter(|id| !info.params.iter().any(|param| *param.id == **id)) {
        fault(format!("{} has no {}", info.name, excerpt(id)));
    }
}

fn is_hidden(c: char) -> bool {
    HIDDEN_RANGES.iter().any(|(first, last)| (*first..=*last).contains(&u32::from(c)))
}

/// `text` with every control and hidden character written as its number (`\u{202e}`), so a line
/// that repeats a stranger's text, such as a file's name, stays one line and shows what it holds.
pub fn printable(text: &str) -> String {
    let mut shown = String::with_capacity(text.len());
    for c in text.chars() {
        if is_hidden(c) {
            shown.extend(c.escape_unicode());
        } else {
            shown.push(c);
        }
    }
    shown
}

/// The start of a file's own text, quoted for a message.
fn excerpt(text: &str) -> String {
    let start: String = text.chars().take(EXCERPT).collect();
    let more = if start.len() < text.len() { "..." } else { "" };
    format!("\"{}{more}\"", printable(&start))
}

/// The rules as `docs/guide-data/preset-rules.json` holds them for the website: the limits, and
/// every device with its shipped files and its parameters' ranges, one parameter a line.
pub fn preset_rules() -> String {
    let versions: Vec<String> = (OLDEST_AS_READ..=PRESET_VERSION).map(|version| version.to_string()).collect();
    let mut rules = format!(
        "{{\n  \"schema\": 1,\n  \"presetVersions\": [{}],\n  \"maxFileBytes\": {MAX_SHARED_PRESET_BYTES},\n  \
         \"maxFiles\": {MAX_SHARED_PRESETS},\n  \"text\": {{ \"name\": {MAX_PRESET_NAME}, \"author\": \
         {MAX_PRESET_NAME}, \"artist\": {MAX_PRESET_NAME}, \"description\": {MAX_PRESET_DESCRIPTION}, \"tag\": \
         {MAX_PRESET_TAG}, \"tags\": {MAX_PRESET_TAGS} }},\n  \"devices\": [",
        versions.join(", ")
    );
    for (n, info) in DEVICES.iter().enumerate() {
        let files: Vec<Value> =
            pack_files(&info.id).iter().map(|(name, _)| builtin_file_key(&info.id, name).into()).collect();
        let _ = write!(
            rules,
            "{}\n    {{\n      \"id\": {},\n      \"name\": {},\n      \"role\": \"{}\",\n      \"files\": [{}],\n      \
             \"params\": [{}]\n    }}",
            if n == 0 { "" } else { "," },
            Value::from(&*info.id),
            Value::from(&*info.name),
            role_name(info.role),
            lines(&files),
            lines(info.params.iter().map(|param| {
                let (min, max) = range(info, param);
                format!("{{ \"id\": {}, \"min\": {min}, \"max\": {max} }}", Value::from(&*param.id))
            })),
        );
    }
    rules.push_str("\n  ]\n}\n");
    rules
}

/// The items of a JSON list inside a device, one a line.
fn lines(items: impl IntoIterator<Item = impl fmt::Display>) -> String {
    let items: Vec<String> = items.into_iter().map(|item| format!("\n        {item}")).collect();
    if items.is_empty() { String::new() } else { format!("{}\n      ", items.join(",")) }
}

/// JSON that no two readers read differently: a key given twice in one object is an error, where
/// `serde_json` keeps the last. `serde_json` itself refuses deep nesting and a number too large.
struct Strict(Value);

impl<'de> Deserialize<'de> for Strict {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(StrictVisitor)
    }
}

struct StrictVisitor;

impl<'de> Visitor<'de> for StrictVisitor {
    type Value = Strict;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("JSON")
    }

    fn visit_unit<E>(self) -> Result<Strict, E> {
        Ok(Strict(Value::Null))
    }

    fn visit_bool<E>(self, value: bool) -> Result<Strict, E> {
        Ok(Strict(value.into()))
    }

    fn visit_u64<E>(self, value: u64) -> Result<Strict, E> {
        Ok(Strict(value.into()))
    }

    fn visit_i64<E>(self, value: i64) -> Result<Strict, E> {
        Ok(Strict(value.into()))
    }

    fn visit_f64<E>(self, value: f64) -> Result<Strict, E> {
        Ok(Strict(value.into()))
    }

    fn visit_str<E>(self, value: &str) -> Result<Strict, E> {
        Ok(Strict(value.into()))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut items: A) -> Result<Strict, A::Error> {
        let mut list = Vec::new();
        while let Some(Strict(item)) = items.next_element()? {
            list.push(item);
        }
        Ok(Strict(list.into()))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut entries: A) -> Result<Strict, A::Error> {
        let mut object = Map::new();
        while let Some(key) = entries.next_key::<String>()? {
            if object.contains_key(&key) {
                return Err(A::Error::custom(format!("{} is given twice", excerpt(&key))));
            }
            let Strict(value) = entries.next_value()?;
            object.insert(key, value);
        }
        Ok(Strict(object.into()))
    }
}

#[cfg(test)]
#[path = "preset_check_tests.rs"]
mod tests;
