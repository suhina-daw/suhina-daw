// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Opaque native modal state, independent of the sample-reference envelope.

use crate::{Device, DeviceKind, Extension};

const KEY: &str = "instrument_modal_profile";
/// Room for a revision-4 set of 16 fitted recordings with their attacks (about 800 KiB).
const MAX_BYTES: usize = 4 << 20;
const CONTINUATION_KEY: &str = "instrument_continuation";
const MORPH_KEY: &str = "instrument_continuation_morph";
/// A continuation of 160 stereo partials is about 104 KiB.
const CONTINUATION_BYTES: usize = 1 << 20;
const GRAINS_KEY: &str = "instrument_hold_grains";
/// Grains of 4 s of 160 stereo harmonics at 48 kHz are about 2.3 MB.
const GRAINS_BYTES: usize = 8 << 20;

impl Device {
    /// Opaque modal bytes. The native profile codec validates their contents before rendering.
    pub fn instrument_modal_profile(&self) -> Option<&[u8]> {
        if !matches!(&self.kind, DeviceKind::Builtin(id) if id == "instrument") {
            return None;
        }
        self.extensions.0.iter().find(|ext| ext.format == "suhina" && ext.key == KEY).map(|ext| ext.data.as_slice())
    }

    /// Store already-validated profile bytes without touching sample references. Bounds are
    /// deliberately format-independent here; DSP owns the canonical schema and stricter size.
    pub fn set_instrument_modal_profile(&mut self, bytes: &[u8]) -> Result<(), &'static str> {
        if !matches!(&self.kind, DeviceKind::Builtin(id) if id == "instrument") {
            return Err("modal profiles need an Instrument");
        }
        if bytes.is_empty() || bytes.len() > MAX_BYTES {
            return Err("modal profile state needs 1 byte to 4 MiB");
        }
        self.clear_instrument_modal_profile();
        self.extensions.0.push(Extension { format: "suhina".into(), key: KEY.into(), data: bytes.to_vec() });
        Ok(())
    }

    pub fn clear_instrument_modal_profile(&mut self) {
        self.extensions.0.retain(|ext| !(ext.format == "suhina" && ext.key == KEY));
    }

    /// The Instrument's held-note continuation (`docs/spec/instrument-held-continuation.md`),
    /// opaque here; the DSP codec validates it before playing.
    pub fn instrument_continuation(&self) -> Option<&[u8]> {
        self.instrument_extension(CONTINUATION_KEY)
    }

    /// The continuation the Instrument morphs toward, from another recording.
    pub fn instrument_continuation_morph(&self) -> Option<&[u8]> {
        self.instrument_extension(MORPH_KEY)
    }

    /// Store a continuation's bytes, replacing the one there; independent of the modal profile
    /// and the sample reference.
    pub fn set_instrument_continuation(&mut self, bytes: &[u8]) -> Result<(), &'static str> {
        self.set_instrument_extension(CONTINUATION_KEY, bytes)
    }

    pub fn set_instrument_continuation_morph(&mut self, bytes: &[u8]) -> Result<(), &'static str> {
        self.set_instrument_extension(MORPH_KEY, bytes)
    }

    pub fn clear_instrument_continuation(&mut self) {
        self.extensions.0.retain(|ext| !(ext.format == "suhina" && ext.key == CONTINUATION_KEY));
    }

    pub fn clear_instrument_continuation_morph(&mut self) {
        self.extensions.0.retain(|ext| !(ext.format == "suhina" && ext.key == MORPH_KEY));
    }

    /// The grains Hold style Recording plays (`docs/spec/instrument-grain-hold.md`), opaque here.
    pub fn instrument_hold_grains(&self) -> Option<&[u8]> {
        self.instrument_extension(GRAINS_KEY)
    }

    pub fn set_instrument_hold_grains(&mut self, bytes: &[u8]) -> Result<(), &'static str> {
        if bytes.len() > GRAINS_BYTES {
            return Err("hold grains need 1 byte to 8 MiB");
        }
        self.store_instrument_extension(GRAINS_KEY, bytes)
    }

    pub fn clear_instrument_hold_grains(&mut self) {
        self.extensions.0.retain(|ext| !(ext.format == "suhina" && ext.key == GRAINS_KEY));
    }

    fn instrument_extension(&self, key: &str) -> Option<&[u8]> {
        if !matches!(&self.kind, DeviceKind::Builtin(id) if id == "instrument") {
            return None;
        }
        self.extensions.0.iter().find(|ext| ext.format == "suhina" && ext.key == key).map(|ext| ext.data.as_slice())
    }

    fn set_instrument_extension(&mut self, key: &str, bytes: &[u8]) -> Result<(), &'static str> {
        if !matches!(&self.kind, DeviceKind::Builtin(id) if id == "instrument") {
            return Err("a continuation needs an Instrument");
        }
        if bytes.len() > CONTINUATION_BYTES {
            return Err("a continuation needs 1 byte to 1 MiB");
        }
        self.store_instrument_extension(key, bytes)
    }

    /// Replaces the Instrument's extension `key` with 1 or more bytes.
    fn store_instrument_extension(&mut self, key: &str, bytes: &[u8]) -> Result<(), &'static str> {
        if !matches!(&self.kind, DeviceKind::Builtin(id) if id == "instrument") {
            return Err("a continuation needs an Instrument");
        }
        if bytes.is_empty() {
            return Err("an Instrument extension needs at least 1 byte");
        }
        self.extensions.0.retain(|ext| !(ext.format == "suhina" && ext.key == key));
        self.extensions.0.push(Extension { format: "suhina".into(), key: key.into(), data: bytes.to_vec() });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_and_sample_references_have_independent_lifetimes() {
        let mut device = Device::new("Instrument", DeviceKind::Builtin("instrument".into()));
        device.set_sample_file("source.wav");
        device.set_instrument_modal_profile(&[1, 2, 3]).unwrap();
        device.set_sample_reference("moved.wav", "C:/sources/moved.wav");
        assert_eq!(device.instrument_modal_profile(), Some([1, 2, 3].as_slice()));
        assert_eq!(device.sample_file(), Some("moved.wav"));
        let before = device.clone();
        assert!(device.set_instrument_modal_profile(&vec![0; MAX_BYTES + 1]).is_err());
        assert_eq!(device, before);
        device.clear_instrument_modal_profile();
        assert_eq!(device.sample_file(), Some("moved.wav"));
        assert!(device.instrument_modal_profile().is_none());
    }

    #[test]
    fn a_continuation_lives_beside_the_profile() {
        let mut device = Device::new("Instrument", DeviceKind::Builtin("instrument".into()));
        device.set_instrument_modal_profile(&[1]).unwrap();
        device.set_instrument_continuation(&[2, 3]).unwrap();
        device.set_instrument_continuation_morph(&[4]).unwrap();
        device.set_instrument_continuation(&[5]).unwrap();
        assert_eq!(device.instrument_modal_profile(), Some([1].as_slice()));
        assert_eq!(device.instrument_continuation(), Some([5].as_slice()));
        assert_eq!(device.instrument_continuation_morph(), Some([4].as_slice()));
        assert!(device.set_instrument_continuation(&[]).is_err());
        assert!(device.set_instrument_continuation(&vec![0; CONTINUATION_BYTES + 1]).is_err());
        device.clear_instrument_continuation();
        device.clear_instrument_continuation_morph();
        assert!(device.instrument_continuation().is_none() && device.instrument_continuation_morph().is_none());
        assert_eq!(device.instrument_modal_profile(), Some([1].as_slice()));
        // The grains live beside it, with their own, larger bound.
        device.set_instrument_continuation(&[6]).unwrap();
        device.set_instrument_hold_grains(&vec![7; CONTINUATION_BYTES + 1]).unwrap();
        assert_eq!(device.instrument_hold_grains().map(<[u8]>::len), Some(CONTINUATION_BYTES + 1));
        assert!(device.set_instrument_hold_grains(&[]).is_err());
        assert!(device.set_instrument_hold_grains(&vec![0; GRAINS_BYTES + 1]).is_err());
        device.clear_instrument_hold_grains();
        assert!(device.instrument_hold_grains().is_none());
        assert_eq!(device.instrument_continuation(), Some([6].as_slice()));
        let mut sampler = Device::new("Sampler", DeviceKind::Builtin("sampler".into()));
        assert!(sampler.set_instrument_continuation(&[1]).is_err());
        assert!(sampler.set_instrument_hold_grains(&[1]).is_err());
        assert!(sampler.instrument_continuation().is_none());
    }
}
