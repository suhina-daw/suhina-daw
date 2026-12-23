// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! What a plug-in's preset file says about itself in its first bytes: its format and the
//! plug-in it was saved from, for the browser to say which plug-in loads it
//! (`library.info`, `docs/spec/plugin-hosting.md` › Preset files). The layouts are those of
//! [`crate::vst2`] and [`crate::vstpreset`].

/// A type of preset file only its own plug-in reads: Suhina knows its extension and the plug-in it
/// belongs to, and hands the file to that plug-in's window as a file dropped on it, unread
/// (`docs/spec/plugin-hosting.md` › Presets only the plug-in reads).
#[derive(Debug, PartialEq, Eq)]
pub struct OwnPreset {
    /// The extension, as the plug-in writes it.
    pub extension: &'static str,
    /// The plug-in's name.
    pub plugin: &'static str,
    /// The class id of its VST3, as a scan lists it.
    pub vst3: &'static str,
}

/// The types of preset file Suhina hands to their plug-ins.
pub const OWN: &[OwnPreset] =
    &[OwnPreset { extension: "SerumPreset", plugin: "Serum 2", vst3: "56534558667350736572756D20320000" }];

/// Whether a file can be handed to a plug-in's window on this system.
pub const HANDS_FILES: bool = cfg!(windows);

/// The type of the preset file at `path` when only its plug-in reads it, from its extension.
pub fn own(path: &std::path::Path) -> Option<&'static OwnPreset> {
    let extension = path.extension()?.to_str()?;
    OWN.iter().find(|own| own.extension.eq_ignore_ascii_case(extension))
}

/// A type of preset that more than one installed plug-in may open: which one does is a choice
/// (`plugin.setPresetPlugin`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PresetType {
    /// Programs and banks saved from the VST2 plug-in with this id.
    Vst2(u32),
    Own(&'static OwnPreset),
}

impl PresetType {
    /// What the choice is kept under and the commands call it: `vst2:73796C31`, or the extension
    /// in lower case.
    pub fn key(self) -> String {
        match self {
            Self::Vst2(id) => format!("vst2:{id:08X}"),
            Self::Own(own) => own.extension.to_ascii_lowercase(),
        }
    }

    /// The type [`PresetType::key`] gives `key`.
    pub fn parse(key: &str) -> Option<Self> {
        if let Some(own) = OWN.iter().find(|own| own.extension.eq_ignore_ascii_case(key)) {
            return Some(Self::Own(own));
        }
        let id = key.strip_prefix("vst2:").filter(|id| id.len() == 8 && id.bytes().all(|b| b.is_ascii_hexdigit()))?;
        u32::from_str_radix(id, 16).ok().map(Self::Vst2)
    }

    /// The files it is, for the person.
    pub fn files(self) -> String {
        match self {
            Self::Vst2(_) => ".fxp and .fxb".into(),
            Self::Own(own) => format!(".{}", own.extension),
        }
    }
}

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

    #[test]
    fn a_plug_ins_own_preset_is_known_by_its_extension_and_a_type_by_its_key() {
        let own = own(std::path::Path::new("/p/Lead.serumPRESET")).unwrap();
        assert_eq!((own.plugin, own.extension), ("Serum 2", "SerumPreset"));
        assert_eq!(super::own(std::path::Path::new("/p/Lead.fxp")), None);
        assert_eq!(super::own(std::path::Path::new("SerumPreset")), None, "a name without an extension");
        for kind in [PresetType::Own(own), PresetType::Vst2(0x7379_6C31), PresetType::Vst2(1)] {
            assert_eq!(PresetType::parse(&kind.key()), Some(kind));
        }
        for wrong in ["", "vst2:", "vst2:1", "vst2:+3796C31", "vst2:73796C311", "vst3:73796C31", "wav"] {
            assert_eq!(PresetType::parse(wrong), None, "{wrong}");
        }
    }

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
