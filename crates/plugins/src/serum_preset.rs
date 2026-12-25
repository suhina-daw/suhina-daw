// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Serum 2 instrument presets to VST3 state, off the audio thread.
//! See docs/spec/plugin-hosting.md, “Serum 2 presets”, for sources and limits.
//! Keep sound values as encoded slices. Decoding them through JSON would lose
//! binary values, integer widths and the distinction between floats and doubles.

use std::collections::BTreeMap;
use std::io::Read;

use md5::{Digest, Md5};
use ruzstd::decoding::StreamingDecoder;
use ruzstd::encoding::{CompressionLevel, compress_to_vec};
use serde_json::{Value, json};

use crate::SavedState;

const MAGIC: &[u8] = b"XferJson\0";
const LIMIT: usize = 64 << 20;
const HEADER_LIMIT: usize = 1 << 20;
const FIELDS: usize = 4096;
const INVALID: &str = "invalid Serum 2 preset";
const BAD_MAP: &str = "invalid or unsupported Serum 2 preset data";
type Result<T> = std::result::Result<T, &'static str>;

/// VST3 component and editor state. Only use this for the instrument class
/// associated with this extension, never for a match by name alone.
pub fn read(file: &[u8]) -> Result<SavedState> {
    let (meta, raw) = unpack(file)?;
    if meta["fileType"] != "SerumPreset"
        || meta.get("product").is_some_and(|p| p != "Serum2")
        || !meta["productVersion"].is_string()
        || !meta["version"].is_number()
    {
        return Err(INVALID);
    }
    let (processor, controller) = split(&raw)?;
    let data = pack(&meta, "processor", &processor)?;
    let controller = Some(pack(&meta, "controller", &controller)?);
    Ok(SavedState { data, controller })
}

fn checksum(bytes: &[u8]) -> String {
    format!("{:x}", Md5::digest(bytes))
}

fn unpack(file: &[u8]) -> Result<(Value, Vec<u8>)> {
    let bytes = file.strip_prefix(MAGIC).ok_or(INVALID)?;
    let (size, bytes) = bytes.split_first_chunk::<8>().ok_or(INVALID)?;
    let size = usize::try_from(u64::from_le_bytes(*size)).map_err(|_| INVALID)?;
    if size > HEADER_LIMIT || file.len() > LIMIT {
        return Err(INVALID);
    }
    let (header, bytes) = bytes.split_at_checked(size).ok_or(INVALID)?;
    let meta: Value = serde_json::from_slice(header).map_err(|_| INVALID)?;
    let (size, bytes) = bytes.split_first_chunk::<4>().ok_or(INVALID)?;
    let size = u32::from_le_bytes(*size) as usize;
    let compressed = bytes.strip_prefix(&2u32.to_le_bytes()).ok_or("unsupported Serum 2 preset encoding")?;
    if size == 0 || size > LIMIT {
        return Err("invalid Serum 2 preset size");
    }
    if let Some(hash) = meta.get("hash")
        && !hash.as_str().is_some_and(|s| s.eq_ignore_ascii_case(&checksum(compressed)))
    {
        return Err("Serum 2 preset checksum mismatch");
    }
    let mut stream = StreamingDecoder::new_with_max_window_size(compressed, LIMIT as u64).map_err(|_| INVALID)?;
    let declared = stream.decoder.content_size();
    if declared != 0 && declared != size as u64 {
        return Err(INVALID);
    }
    let mut raw = Vec::new();
    (&mut stream).take(size as u64 + 1).read_to_end(&mut raw).map_err(|_| INVALID)?;
    if raw.len() != size
        || !stream.get_ref().is_empty()
        || !stream.decoder.is_finished()
        || stream
            .decoder
            .get_checksum_from_data()
            .is_some_and(|sum| Some(sum) != stream.decoder.get_calculated_checksum())
    {
        return Err(INVALID);
    }
    Ok((meta, raw))
}

fn pack(meta: &Value, component: &str, raw: &[u8]) -> Result<Vec<u8>> {
    if raw.len() > LIMIT {
        return Err(INVALID);
    }
    let frame = compress_to_vec(raw, CompressionLevel::Fastest);
    let mut out = json!({
        "component": component, "hash": checksum(&frame), "product": "Serum2",
        "version": meta["version"], "productVersion": meta["productVersion"],
    });
    if component == "controller" {
        for key in ["presetName", "presetAuthor", "presetDescription"] {
            if let Some(value) = meta[key].as_str() {
                out[key] = json!(value);
            }
        }
    }
    let header = serde_json::to_vec(&out).map_err(|_| INVALID)?;
    if header.len() > HEADER_LIMIT || frame.len() + header.len() + 25 > LIMIT {
        return Err(INVALID);
    }
    let mut bytes = MAGIC.to_vec();
    bytes.extend_from_slice(&(header.len() as u64).to_le_bytes());
    bytes.extend_from_slice(&header);
    bytes.extend_from_slice(&(raw.len() as u32).to_le_bytes());
    bytes.extend_from_slice(&2u32.to_le_bytes());
    bytes.extend_from_slice(&frame);
    Ok(bytes)
}

fn split(raw: &[u8]) -> Result<(Vec<u8>, Vec<u8>)> {
    let root = fields(raw)?;
    if root.contains_key("component") || !root.contains_key("version") || !root.contains_key("productVersion") {
        return Err(BAD_MAP);
    }
    let mut sound = Map::default();
    let mut panel = Map::default();
    sound.add("component", b"\x69processor")?;
    panel.add("component", b"\x6acontroller")?;
    for (key, value) in root {
        match key {
            "fileType"
            | "arpBankDisplayName"
            | "clipBankDisplayName"
            | "ClipPlayer"
            | "Filter"
            | "SerumGUI"
            | "GranularOsc"
            | "MultiSampleOsc"
            | "Osc"
            | "SpectralOsc"
            | "WTOsc"
            | "midiMap"
            | "mpeEnabled"
            | "mpeConfig"
            | "mpePitchBendRange"
            | "selectedPresetPath" => {}
            "presetName" | "presetAuthor" | "presetDescription" => panel.add(key, value)?,
            "version" | "productVersion" | "product" | "vendor" | "url" => {
                panel.add(key, value)?;
                sound.add(key, value)?;
            }
            _ if value.first().is_some_and(|v| v >> 5 == 5) => {
                let module = fields(value)?;
                let mut params = Map::default();
                if key == "Arp0" && !module.contains_key("activeClip") {
                    params.add("activeClip", &[0])?;
                }
                for (field, bytes) in module {
                    match field {
                        "plainParams" if bytes == b"\x67default" => params.add(field, &[0xa0])?,
                        "name" if key.starts_with("Macro") || key.starts_with("MidiClip") => {
                            let mut label = Map::default();
                            label.add(field, bytes)?;
                            panel.add(key, &label.finish())?;
                        }
                        "proxyParams" | "displayName" if key.starts_with("FXRack") => {}
                        _ => params.add(field, bytes)?,
                    }
                }
                sound.add(key, &params.finish())?;
            }
            _ => sound.add(key, value)?,
        }
    }
    Ok((sound.finish(), panel.finish()))
}

// A bounded reader for the definite-length subset of CBOR used here. Only
// index the two map levels we edit. Walk deeper items without allocating.
fn take<'a>(input: &mut &'a [u8], n: u64) -> Result<&'a [u8]> {
    let (part, rest) = input.split_at_checked(usize::try_from(n).map_err(|_| BAD_MAP)?).ok_or(BAD_MAP)?;
    *input = rest;
    Ok(part)
}

fn head(input: &mut &[u8]) -> Result<(u8, u64)> {
    let (&tag, rest) = input.split_first().ok_or(BAD_MAP)?;
    *input = rest;
    let arg = match tag & 31 {
        n @ 0..=23 => u64::from(n),
        n @ 24..=27 => take(input, 1 << (n - 24))?.iter().fold(0u64, |v, b| v << 8 | u64::from(*b)),
        _ => return Err(BAD_MAP),
    };
    Ok((tag >> 5, arg))
}

fn skip(input: &mut &[u8], depth: u8) -> Result<()> {
    if depth > 32 {
        return Err(BAD_MAP);
    }
    match head(input)? {
        (0 | 1 | 7, _) => {}
        (2, n) => {
            take(input, n)?;
        }
        (3, n) => {
            std::str::from_utf8(take(input, n)?).map_err(|_| BAD_MAP)?;
        }
        (4, n) if n <= input.len() as u64 => {
            for _ in 0..n {
                skip(input, depth + 1)?;
            }
        }
        (5, n) if n <= FIELDS as u64 => {
            for _ in 0..n {
                skip(input, depth + 1)?;
                skip(input, depth + 1)?;
            }
        }
        _ => return Err(BAD_MAP),
    }
    Ok(())
}

fn fields(mut input: &[u8]) -> Result<BTreeMap<&str, &[u8]>> {
    let (5, n) = head(&mut input)? else { return Err(BAD_MAP) };
    if n > FIELDS as u64 {
        return Err(BAD_MAP);
    }
    let mut entries = BTreeMap::new();
    for _ in 0..n {
        let (3, len) = head(&mut input)? else { return Err(BAD_MAP) };
        let key = std::str::from_utf8(take(&mut input, len)?).map_err(|_| BAD_MAP)?;
        let start = input;
        skip(&mut input, 1)?;
        let value = start.get(..start.len() - input.len()).ok_or(BAD_MAP)?;
        if entries.insert(key, value).is_some() {
            return Err(BAD_MAP);
        }
    }
    if !input.is_empty() {
        return Err(BAD_MAP);
    }
    Ok(entries)
}

#[derive(Default)]
struct Map {
    count: usize,
    bytes: Vec<u8>,
}

impl Map {
    fn add(&mut self, key: &str, value: &[u8]) -> Result<()> {
        if self.count >= FIELDS
            || key.len() > u16::MAX as usize
            || self.bytes.len() + key.len() + value.len() + 6 > LIMIT
        {
            return Err(BAD_MAP);
        }
        self.count += 1;
        prefix(&mut self.bytes, 0x60, key.len());
        self.bytes.extend_from_slice(key.as_bytes());
        self.bytes.extend_from_slice(value);
        Ok(())
    }

    fn finish(self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(self.bytes.len() + 3);
        prefix(&mut bytes, 0xa0, self.count);
        bytes.extend_from_slice(&self.bytes);
        bytes
    }
}

// Both the map size and the byte length of a key have been checked to fit u16.
fn prefix(bytes: &mut Vec<u8>, major: u8, size: usize) {
    match size {
        0..=23 => bytes.push(major | size as u8),
        24..=255 => bytes.extend_from_slice(&[major | 24, size as u8]),
        _ => {
            bytes.push(major | 25);
            bytes.extend_from_slice(&(size as u16).to_be_bytes());
        }
    }
}

#[cfg(test)]
#[path = "serum_preset_tests.rs"]
mod tests;
