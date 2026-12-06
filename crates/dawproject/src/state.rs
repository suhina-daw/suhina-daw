// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The containers plug-in state files use inside a DAWproject package: VST3 `.vstpreset`
//! (magic, version, class id and the `Comp`/`Cont` chunks) and the VST2 bank or single program
//! the model keeps. The CLAP `.clap-preset` is kept as it is: the format names no layout of its
//! own, so the plug-in's bytes are handed back unchanged.

use suhina_plugins::vst2::{self, CHUNK_BANK, PROGRAM_BANK, Preset};

/// The class id a VST3 preset names: 32 characters, the FUID written without dashes.
pub(crate) const CLASS_ID: usize = 32;
/// A `.vstpreset` header: `VST3`, a version, the class id and the offset of the chunk list.
const HEADER: usize = 4 + 4 + CLASS_ID + 8;
/// One entry of the `List` chunk: a four-character id, an offset and a size.
const LIST_ENTRY: usize = 4 + 8 + 8;
/// The longest state file the reader accepts.
pub(crate) const MAX_STATE_BYTES: usize = 1024 * 1024 * 1024;

/// The component and controller states inside VST3 `.vstpreset` bytes, and the class id.
/// The layout is Steinberg's: the header names the list offset, and the `List` chunk that sits
/// there maps `Comp` and `Cont` to their offsets and sizes.
#[cfg(test)]
pub(crate) fn vst3_split(preset: &[u8]) -> Option<(String, Vec<u8>, Option<Vec<u8>>)> {
    vst3_parts(preset).map(|parts| (parts.class, parts.component.to_vec(), parts.controller.map(<[u8]>::to_vec)))
}

/// The chunks inside a `.vstpreset`, borrowed from the input so the caller can check what a
/// conversion will retain before copying it.
pub(crate) struct Vst3Parts<'a> {
    pub(crate) class: String,
    pub(crate) component: &'a [u8],
    pub(crate) controller: Option<&'a [u8]>,
}

pub(crate) fn vst3_parts(preset: &[u8]) -> Option<Vst3Parts<'_>> {
    if preset.get(..4)? != b"VST3" {
        return None;
    }
    let class = std::str::from_utf8(preset.get(8..HEADER - 8)?).ok()?.trim().to_string();
    let list_offset = u64::from_le_bytes(preset.get(HEADER - 8..HEADER)?.try_into().ok()?);
    let list_offset = usize::try_from(list_offset).ok()?;
    let list = preset.get(list_offset..)?;
    if list.get(..4)? != b"List" {
        return None;
    }
    let count = u64::from(u32::from_le_bytes(list.get(4..8)?.try_into().ok()?));
    let count = usize::try_from(count).ok()?;
    // A count larger than the entries that fit in the rest of the list is malformed.
    if count > list.len().checked_sub(8)? / LIST_ENTRY {
        return None;
    }
    let mut component = None;
    let mut controller = None;
    for index in 0..count {
        let at = 8 + index.checked_mul(LIST_ENTRY)?;
        let entry = list.get(at..at + LIST_ENTRY)?;
        let id = entry.get(..4)?;
        let offset = u64::from_le_bytes(entry.get(4..12)?.try_into().ok()?);
        let size = u64::from_le_bytes(entry.get(12..20)?.try_into().ok()?);
        let offset = usize::try_from(offset).ok()?;
        let size = usize::try_from(size).ok()?;
        if size > MAX_STATE_BYTES {
            return None;
        }
        let bytes = preset.get(offset..offset.checked_add(size)?)?;
        // Hold the slice while scanning: a list may point many entries at one payload, and
        // copying each would repeat the work before the last one wins.
        match id {
            b"Comp" => component = Some(bytes),
            b"Cont" => controller = Some(bytes),
            _ => {}
        }
    }
    component.map(|component| Vst3Parts { class, component, controller })
}

/// The `.vstpreset` bytes of a component state, its optional controller state and a class id
/// written as 32 hex digits (with or without dashes).
pub(crate) fn vst3_join(class_id: &str, component: &[u8], controller: Option<&[u8]>) -> Option<Vec<u8>> {
    let class: String = class_id.chars().filter(|c| *c != '-').collect();
    if class.len() != CLASS_ID || !class.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    if component.len().saturating_add(controller.map_or(0, <[u8]>::len)) > MAX_STATE_BYTES {
        return None;
    }
    let entries = if controller.is_some() { 2 } else { 1 };
    let list_offset = HEADER.checked_add(component.len())?.checked_add(controller.map_or(0, <[u8]>::len))?;
    let size = list_offset.checked_add(4 + 4 + entries * LIST_ENTRY)?;
    let mut out = Vec::with_capacity(size);
    out.extend_from_slice(b"VST3");
    out.extend_from_slice(&1i32.to_le_bytes());
    out.extend_from_slice(class.to_ascii_uppercase().as_bytes());
    out.extend_from_slice(&(list_offset as u64).to_le_bytes());
    out.extend_from_slice(component);
    if let Some(controller) = controller {
        out.extend_from_slice(controller);
    }
    out.extend_from_slice(b"List");
    out.extend_from_slice(&(entries as u32).to_le_bytes());
    out.extend_from_slice(b"Comp");
    out.extend_from_slice(&(HEADER as u64).to_le_bytes());
    out.extend_from_slice(&(component.len() as u64).to_le_bytes());
    if let Some(controller) = controller {
        out.extend_from_slice(b"Cont");
        out.extend_from_slice(&((HEADER + component.len()) as u64).to_le_bytes());
        out.extend_from_slice(&(controller.len() as u64).to_le_bytes());
    }
    Some(out)
}

/// The VST2 bank an imported state file holds: a bank is kept as it is, and a single program
/// (`FXP`) becomes the one-program bank or chunk bank the model stores. `None` when the bytes
/// are not a VST2 state the model can use.
pub(crate) fn vst2_bank(state: &[u8]) -> Option<Vec<u8>> {
    if state.get(..4) != Some(b"CcnK") {
        return None;
    }
    let kind = u32::from_be_bytes(state.get(8..12)?.try_into().ok()?);
    if kind == CHUNK_BANK || kind == PROGRAM_BANK {
        return Some(state.to_vec());
    }
    // A single program: `CcnK`, size, `FPCh`/`FxCk`, version, id, plug-in version, parameter
    // count, a 28-byte name, then the chunk or the parameters.
    let word = |at: usize| -> Option<u32> { Some(u32::from_be_bytes(state.get(at..at + 4)?.try_into().ok()?)) };
    let id = word(16)?;
    let version = i32::from_be_bytes(state.get(20..24)?.try_into().ok()?);
    let parameters = word(24)? as usize;
    let name = state.get(28..56)?;
    match state.get(8..12)? {
        b"FPCh" => {
            // A program holding the plug-in's own chunk: a chunk size and the bytes after it.
            let size = word(56)? as usize;
            let bytes = state.get(60..60usize.checked_add(size)?)?;
            let preset =
                Preset { kind: CHUNK_BANK, id, version, programs: 1, current: 0, parameters: 0, little_endian: false };
            vst2::bank(&preset, bytes).ok()
        }
        b"FxCk" => {
            // The count is the file's: find the complete parameter slice before asking for
            // memory, with checked arithmetic on a 32-bit target too.
            let bytes = parameters.checked_mul(4)?;
            let values = state.get(56..56usize.checked_add(bytes)?)?;
            let mut buffer = Vec::with_capacity(name.len().checked_add(bytes)?);
            buffer.extend_from_slice(name);
            buffer.extend_from_slice(values);
            let preset =
                Preset { kind: PROGRAM_BANK, id, version, programs: 1, current: 0, parameters, little_endian: false };
            vst2::bank(&preset, &buffer).ok()
        }
        _ => None,
    }
}

/// The extension a state file of `kind` is written with inside a package.
pub(crate) fn state_extension(kind: &suhina_model::DeviceKind) -> &'static str {
    match kind {
        suhina_model::DeviceKind::Vst2 { .. } => "fxb",
        suhina_model::DeviceKind::Vst3 { .. } => "vstpreset",
        suhina_model::DeviceKind::Clap { .. } => "clap-preset",
        _ => "bin",
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn a_vst3_preset_round_trips_through_its_chunks() {
        let class = "0123456789ABCDEF0123456789ABCDEF";
        let preset = vst3_join(class, b"component", Some(b"controller")).unwrap();
        let list_offset = u64::from_le_bytes(preset[40..48].try_into().unwrap()) as usize;
        assert_eq!(&preset[..4], b"VST3");
        assert_eq!(list_offset, 48 + b"component".len() + b"controller".len());
        assert_eq!(&preset[list_offset..list_offset + 4], b"List");
        let (found, component, controller) = vst3_split(&preset).unwrap();
        assert_eq!(found, class);
        assert_eq!(component, b"component");
        assert_eq!(controller.as_deref(), Some(b"controller".as_slice()));
        let only = vst3_join(class, b"state", None).unwrap();
        assert_eq!(vst3_split(&only).unwrap().2, None);
        assert!(vst3_split(b"not a preset").is_none());
        assert!(vst3_join("not a class id", b"x", None).is_none());
    }

    #[test]
    fn a_preset_with_a_bad_list_or_chunk_is_rejected() {
        let class = "0123456789ABCDEF0123456789ABCDEF";
        let preset = vst3_join(class, b"component", None).unwrap();
        // A list offset outside the file.
        let mut bad = preset.clone();
        bad[40..48].copy_from_slice(&u64::MAX.to_le_bytes());
        assert!(vst3_split(&bad).is_none());
        // A chunk offset outside the file.
        let list_offset = u64::from_le_bytes(preset[40..48].try_into().unwrap()) as usize;
        let mut bad = preset.clone();
        let chunk = list_offset + 8 + 4;
        bad[chunk..chunk + 8].copy_from_slice(&u64::MAX.to_le_bytes());
        assert!(vst3_split(&bad).is_none());
        // A count larger than the list holds.
        let mut bad = preset;
        bad[list_offset + 4..list_offset + 8].copy_from_slice(&1_000_000u32.to_le_bytes());
        assert!(vst3_split(&bad).is_none());
    }

    #[test]
    fn a_single_vst2_program_becomes_a_bank() {
        // A chunk program (FPCh) header and 3 bytes of chunk.
        let mut fxp = Vec::new();
        fxp.extend_from_slice(b"CcnK");
        fxp.extend_from_slice(&55u32.to_be_bytes());
        fxp.extend_from_slice(b"FPCh");
        fxp.extend_from_slice(&1u32.to_be_bytes());
        fxp.extend_from_slice(&42u32.to_be_bytes());
        fxp.extend_from_slice(&1u32.to_be_bytes());
        fxp.extend_from_slice(&0u32.to_be_bytes());
        fxp.extend_from_slice(&[0u8; 28]);
        fxp.extend_from_slice(&3u32.to_be_bytes());
        fxp.extend_from_slice(b"abc");
        let bank = vst2_bank(&fxp).unwrap();
        assert_eq!(bank.get(8..12), Some(b"FBCh".as_slice()));
        assert_eq!(vst2::chunk(&bank), Some(b"abc".as_slice()));
        // A bank is kept as it is.
        assert_eq!(vst2_bank(&bank), Some(bank));
    }

    #[test]
    fn a_program_that_declares_more_parameters_than_it_holds_is_refused() {
        // A 56-byte FxCk header that claims u32::MAX parameters; the bytes are not there, and
        // no buffer is asked for before that is known.
        let mut fxp = Vec::new();
        fxp.extend_from_slice(b"CcnK");
        fxp.extend_from_slice(&0u32.to_be_bytes());
        fxp.extend_from_slice(b"FxCk");
        fxp.extend_from_slice(&1u32.to_be_bytes());
        fxp.extend_from_slice(&42u32.to_be_bytes());
        fxp.extend_from_slice(&1u32.to_be_bytes());
        fxp.extend_from_slice(&u32::MAX.to_be_bytes());
        fxp.extend_from_slice(&[0u8; 28]);
        assert!(vst2_bank(&fxp).is_none());
    }

    #[test]
    fn a_list_with_repeated_chunks_takes_the_last_one() {
        let class = "0123456789ABCDEF0123456789ABCDEF";
        let mut preset = Vec::new();
        preset.extend_from_slice(b"VST3");
        preset.extend_from_slice(&1i32.to_le_bytes());
        preset.extend_from_slice(class.as_bytes());
        let list_offset = HEADER as u64 + 6;
        preset.extend_from_slice(&list_offset.to_le_bytes());
        preset.extend_from_slice(b"one");
        preset.extend_from_slice(b"two");
        preset.extend_from_slice(b"List");
        preset.extend_from_slice(&2u32.to_le_bytes());
        for (at, size) in [(HEADER as u64, 3u64), (HEADER as u64 + 3, 3u64)] {
            preset.extend_from_slice(b"Comp");
            preset.extend_from_slice(&at.to_le_bytes());
            preset.extend_from_slice(&size.to_le_bytes());
        }
        let (_, component, controller) = vst3_split(&preset).unwrap();
        assert_eq!(component, b"two");
        assert_eq!(controller, None);
    }
}
