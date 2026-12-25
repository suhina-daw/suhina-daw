// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! A VST3 preset file (`.vstpreset`): the state of one plug-in as a host saved it, read so the
//! state can be handed to a running plug-in (`device.loadPreset`,
//! `docs/spec/plugin-hosting.md` › Preset files). The layout is the VST3 SDK's
//! `vstpresetfile.h` (MIT).
//!
//! The file is little-endian: `VST3`, the format version (1), the plug-in's class id as 32
//! ASCII hex digits, the offset of the chunk list; then the chunks' bytes; then the list:
//! `List`, the number of entries, and for each its four-byte id, its offset in the file and its
//! size. `Comp` is the component's state and `Cont` the controller's; the other chunks
//! (`Prog`, `Info`) are not read.

/// `VST3`, the file's first four bytes.
const MAGIC: &[u8; 4] = b"VST3";
/// `List`, the chunk list's first four bytes.
const LIST: &[u8; 4] = b"List";
/// The component's state.
const COMPONENT: &[u8; 4] = b"Comp";
/// The controller's state.
const CONTROLLER: &[u8; 4] = b"Cont";
/// Length of the class id, in ASCII hex digits.
const CLASS_ID: usize = 32;
/// Size of the header: the magic, the version, the class id and the list's offset.
const HEADER: usize = 4 + 4 + CLASS_ID + 8;
/// Size of an entry of the chunk list: its id, offset and size.
const ENTRY: usize = 4 + 8 + 8;
/// Most entries a chunk list may say it has.
const MAX_ENTRIES: usize = 64;

/// What a `.vstpreset` file holds for the plug-in it was saved from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VstPreset<'a> {
    /// The plug-in's class id: 32 hex digits, as the file writes them.
    pub class_id: &'a str,
    /// The component's state.
    pub component: &'a [u8],
    /// The controller's own state, when the file has one.
    pub controller: Option<&'a [u8]>,
}

impl VstPreset<'_> {
    /// Whether the preset was saved from the plug-in with class id `id` (32 hex digits, any case).
    pub fn is_for(&self, id: &str) -> bool {
        self.class_id.eq_ignore_ascii_case(id)
    }
}

fn int32(bytes: &[u8], at: usize) -> Option<i32> {
    let field = bytes.get(at..at.checked_add(4)?)?;
    Some(i32::from_le_bytes(field.try_into().ok()?))
}

/// A 64-bit offset or size of the file, as a position in `bytes`.
fn position(bytes: &[u8], at: usize) -> Option<usize> {
    let field = bytes.get(at..at.checked_add(8)?)?;
    usize::try_from(i64::from_le_bytes(field.try_into().ok()?)).ok()
}

/// Whether `file` starts as a `.vstpreset` file does.
pub fn preset_shaped(file: &[u8]) -> bool {
    file.get(..4).is_some_and(|magic| magic == MAGIC)
}

/// Reads a `.vstpreset` file: its class id and the component's and the controller's states.
pub fn read(file: &[u8]) -> Result<VstPreset<'_>, String> {
    if !preset_shaped(file) {
        return Err("not a VST3 preset file (it does not start with VST3)".into());
    }
    let class_id = file
        .get(8..8 + CLASS_ID)
        .and_then(|id| std::str::from_utf8(id).ok())
        .filter(|id| id.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or("the preset file's class id is not 32 hex digits")?;
    let list = position(file, 8 + CLASS_ID).filter(|at| *at >= HEADER).ok_or("the preset file has no chunk list")?;
    if file.get(list..list.saturating_add(4)).is_none_or(|magic| magic != LIST) {
        return Err("the preset file's chunk list is not where it says".into());
    }
    let count = int32(file, list.saturating_add(4))
        .and_then(|count| usize::try_from(count).ok())
        .filter(|count| *count <= MAX_ENTRIES)
        .ok_or("the preset file's chunk list has too many entries")?;
    let (mut component, mut controller) = (None, None);
    for index in 0..count {
        let at = index.checked_mul(ENTRY).and_then(|skip| list.checked_add(8)?.checked_add(skip));
        let entry = at
            .and_then(|at| file.get(at..at.checked_add(ENTRY)?))
            .ok_or("the preset file's chunk list is cut short")?;
        let chunk = position(entry, 4)
            .zip(position(entry, 12))
            .and_then(|(offset, size)| file.get(offset..offset.checked_add(size)?))
            .ok_or("a chunk of the preset file lies outside the file")?;
        match entry.get(..4) {
            Some(id) if id == COMPONENT => component = component.or(Some(chunk)),
            Some(id) if id == CONTROLLER => controller = controller.or(Some(chunk)),
            _ => {}
        }
    }
    let component = component.ok_or("the preset file has no component state")?;
    Ok(VstPreset { class_id, component, controller })
}

/// Writes a `.vstpreset` file for the plug-in with class id `class_id` (32 hex digits).
pub fn write(class_id: &str, component: &[u8], controller: Option<&[u8]>) -> Result<Vec<u8>, String> {
    if class_id.len() != CLASS_ID || !class_id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("a class id is 32 hex digits".into());
    }
    let chunks: Vec<(&[u8; 4], &[u8])> =
        std::iter::once((COMPONENT, component)).chain(controller.map(|state| (CONTROLLER, state))).collect();
    let sizes = chunks.iter().try_fold(0usize, |sum, (_, bytes)| sum.checked_add(bytes.len()));
    let list = sizes.and_then(|sum| sum.checked_add(HEADER)).ok_or("the states are too large")?;
    let as_i64 = |value: usize| i64::try_from(value).map_err(|_| String::from("the states are too large"));
    let mut out = Vec::with_capacity(list.saturating_add(chunks.len().saturating_mul(ENTRY)).saturating_add(8));
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&1i32.to_le_bytes());
    out.extend_from_slice(class_id.as_bytes());
    out.extend_from_slice(&as_i64(list)?.to_le_bytes());
    let mut entries = Vec::with_capacity(chunks.len().saturating_mul(ENTRY));
    for (id, bytes) in &chunks {
        entries.extend_from_slice(*id);
        entries.extend_from_slice(&as_i64(out.len())?.to_le_bytes());
        entries.extend_from_slice(&as_i64(bytes.len())?.to_le_bytes());
        out.extend_from_slice(bytes);
    }
    out.extend_from_slice(LIST);
    out.extend_from_slice(&i32::try_from(chunks.len()).map_err(|_| String::from("too many chunks"))?.to_le_bytes());
    out.extend_from_slice(&entries);
    Ok(out)
}

#[cfg(test)]
#[path = "vstpreset_tests.rs"]
mod tests;
