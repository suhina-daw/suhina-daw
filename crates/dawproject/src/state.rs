// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The containers plug-in state files use inside a DAWproject package: VST3 `.vstpreset`
//! (magic, version, class id and the `Comp`/`Cont` chunks) and the VST2 bank or single program
//! the model keeps. The CLAP `.clap-preset` is kept as it is: the format names no layout of its
//! own, so the plug-in's bytes are handed back unchanged.

use suhina_plugins::vst2::{self, CHUNK_BANK, PROGRAM_BANK, Preset};

/// The class id a VST3 preset names: 32 characters, the FUID written without dashes.
pub(crate) const CLASS_ID: usize = 32;
/// A `.vstpreset` header: `VST3`, a version, the class id.
const HEADER: usize = 4 + 4 + CLASS_ID;
/// The longest state file the reader accepts.
pub(crate) const MAX_STATE_BYTES: usize = 1024 * 1024 * 1024;

/// The component and controller states inside VST3 `.vstpreset` bytes, and the class id.
pub(crate) fn vst3_split(preset: &[u8]) -> Option<(String, Vec<u8>, Option<Vec<u8>>)> {
    if preset.get(..4)? != b"VST3" {
        return None;
    }
    let class = std::str::from_utf8(preset.get(8..HEADER)?).ok()?.trim().to_string();
    let mut component = None;
    let mut controller = None;
    let mut at = HEADER;
    while at + 12 <= preset.len() {
        let id = preset.get(at..at + 4)?;
        let size = u64::from_le_bytes(preset.get(at + 4..at + 12)?.try_into().ok()?);
        let size = usize::try_from(size).ok()?;
        let from = at + 12;
        let bytes = preset.get(from..from.checked_add(size)?)?.to_vec();
        match id {
            b"Comp" => component = Some(bytes),
            b"Cont" => controller = Some(bytes),
            _ => return None,
        }
        at = from + size;
    }
    // Some writers pad a chunk to a four-byte boundary; anything else is not this container.
    if at != preset.len() && !preset[at..].iter().all(|b| *b == 0) {
        return None;
    }
    component.map(|component| (class, component, controller))
}

/// The `.vstpreset` bytes of a component state, its optional controller state and a class id
/// written as 32 hex digits (with or without dashes).
pub(crate) fn vst3_join(class_id: &str, component: &[u8], controller: Option<&[u8]>) -> Option<Vec<u8>> {
    let class: String = class_id.chars().filter(|c| *c != '-').collect();
    if class.len() != CLASS_ID || !class.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut out = Vec::with_capacity(HEADER + 12 + component.len() + controller.map_or(0, |c| 12 + c.len()));
    out.extend_from_slice(b"VST3");
    out.extend_from_slice(&1i32.to_le_bytes());
    out.extend_from_slice(class.to_ascii_uppercase().as_bytes());
    out.extend_from_slice(b"Comp");
    out.extend_from_slice(&(component.len() as u64).to_le_bytes());
    out.extend_from_slice(component);
    if let Some(controller) = controller {
        out.extend_from_slice(b"Cont");
        out.extend_from_slice(&(controller.len() as u64).to_le_bytes());
        out.extend_from_slice(controller);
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
            let mut buffer = Vec::with_capacity(name.len() + parameters * 4);
            buffer.extend_from_slice(name);
            buffer.extend_from_slice(state.get(56..56usize.checked_add(parameters.checked_mul(4)?)?)?);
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
}
