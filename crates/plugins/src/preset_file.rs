// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! What a plug-in's preset file says about itself in its first bytes: its format and the
//! plug-in it was saved from, for the browser to say which plug-in loads it
//! (`library.info`, `docs/spec/plugin-hosting.md` › Preset files). The layouts are those of
//! [`crate::vst2`] and [`crate::vstpreset`].

/// How many bytes of a file [`describe`] needs.
pub const HEAD: usize = 48;

/// A preset file's format and the plug-in it belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PresetFile {
    /// `vst2` or `vst3`.
    pub format: &'static str,
    /// `program` (one sound), `bank` (several) or `preset` (a `.vstpreset`).
    pub shape: &'static str,
    /// The plug-in's id as the catalog writes it: a VST2 plug-in's 32-bit id as 8 hex digits,
    /// a VST3 class id as 32.
    pub plugin: String,
    /// How many programs a VST2 bank says it holds.
    pub programs: Option<u32>,
}

fn word(bytes: &[u8], at: usize) -> Option<u32> {
    let field = bytes.get(at..at.checked_add(4)?)?;
    Some(u32::from_be_bytes(field.try_into().ok()?))
}

/// Reads the first bytes of a preset file; `None` for anything that is not a VST2 program or
/// bank or a VST3 preset.
pub fn describe(head: &[u8]) -> Option<PresetFile> {
    if crate::vstpreset::preset_shaped(head) {
        let class_id = head.get(8..40).and_then(|id| std::str::from_utf8(id).ok())?;
        if !class_id.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        return Some(PresetFile {
            format: "vst3",
            shape: "preset",
            plugin: class_id.to_ascii_uppercase(),
            programs: None,
        });
    }
    if head.get(..4)? != b"CcnK" {
        return None;
    }
    let (shape, programs) = match head.get(8..12)? {
        b"FBCh" | b"FxBk" => ("bank", Some(word(head, 24)?)),
        b"FPCh" | b"FxCk" => ("program", None),
        _ => return None,
    };
    Some(PresetFile { format: "vst2", shape, plugin: format!("{:08X}", word(head, 16)?), programs })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vst2(kind: &[u8; 4], id: &[u8; 4], count: u32) -> Vec<u8> {
        let mut file = Vec::new();
        file.extend_from_slice(b"CcnK");
        file.extend_from_slice(&0u32.to_be_bytes());
        file.extend_from_slice(kind);
        file.extend_from_slice(&1u32.to_be_bytes());
        file.extend_from_slice(id);
        file.extend_from_slice(&1u32.to_be_bytes());
        file.extend_from_slice(&count.to_be_bytes());
        file.resize(HEAD, 0);
        file
    }

    #[test]
    fn a_vst2_program_and_a_bank_name_their_plug_in() {
        let program = describe(&vst2(b"FPCh", b"syl1", 244)).unwrap();
        assert_eq!(
            (program.format, program.shape, program.plugin.as_str(), program.programs),
            ("vst2", "program", "73796C31", None)
        );
        let bank = describe(&vst2(b"FBCh", b"syl1", 512)).unwrap();
        assert_eq!((bank.shape, bank.programs), ("bank", Some(512)));
        assert_eq!(describe(&vst2(b"FxBk", b"abcd", 8)).unwrap().programs, Some(8));
        assert_eq!(describe(&vst2(b"FxCk", b"abcd", 8)).unwrap().shape, "program");
    }

    #[test]
    fn a_vst3_preset_names_its_class_id_in_upper_case() {
        let file = crate::vstpreset::write("0123456789abcdef0123456789ABCDEF", b"state", None).unwrap();
        let preset = describe(&file[..HEAD]).unwrap();
        assert_eq!((preset.format, preset.shape, preset.programs), ("vst3", "preset", None));
        assert_eq!(preset.plugin, "0123456789ABCDEF0123456789ABCDEF");
    }

    #[test]
    fn other_files_and_cut_ones_are_nothing() {
        assert_eq!(describe(b""), None);
        assert_eq!(describe(b"RIFF....WAVEfmt "), None);
        assert_eq!(describe(&vst2(b"Nope", b"syl1", 1)), None);
        let whole = vst2(b"FBCh", b"syl1", 512);
        for cut in 0..28 {
            assert_eq!(describe(&whole[..cut]), None, "cut at {cut}");
        }
        assert_eq!(describe(b"VST3\x01\x00\x00\x00not hex digits at all, no no no no!!"), None);
        assert_eq!(describe(b"VST3\x01\x00\x00\x000123"), None);
    }
}
