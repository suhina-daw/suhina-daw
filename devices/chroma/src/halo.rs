// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Chroma's Halo: a live grain cloud and a held copy of it, with the Freeze crossfade between
//! them. The cloud itself lives in `suhina_dsp::grain_cloud`; this module keeps Chroma's Freeze
//! routing and crossfade.

use suhina_dsp::Smoother;
use suhina_dsp::grain_cloud::{
    DEFAULT_DELAY_SECONDS, DEFAULT_GRAIN_SECONDS, DEFAULT_HISTORY_SECONDS, DEFAULT_RATE_RANGE, GrainCloud,
    GrainCloudConfig,
};

/// Freeze crossfade length, in seconds.
pub(crate) const FREEZE_SECONDS: f64 = 0.03;
/// The Halo cloud's settings. Kept here so the device's docs and tests name its texture.
pub(crate) fn cloud_config() -> GrainCloudConfig {
    GrainCloudConfig {
        history_seconds: DEFAULT_HISTORY_SECONDS,
        grain_seconds: DEFAULT_GRAIN_SECONDS,
        delay_seconds: DEFAULT_DELAY_SECONDS,
        rate: DEFAULT_RATE_RANGE,
        ..GrainCloudConfig::default()
    }
}

/// The live cloud, the held cloud, and the crossfade between them for Freeze.
pub(crate) struct StereoHalo {
    live: GrainCloud,
    held: GrainCloud,
    freeze: Smoother,
}

impl StereoHalo {
    /// Allocates the two history rings. Off the audio thread.
    pub(crate) fn new(sample_rate: f64) -> Self {
        let ramp = Smoother::ramp_frames(FREEZE_SECONDS, sample_rate);
        let config = cloud_config();
        Self {
            live: GrainCloud::new(sample_rate, config),
            held: GrainCloud::new(sample_rate, config),
            freeze: Smoother::new(0.0, ramp),
        }
    }

    /// Clears both clouds and settles the Freeze crossfade at `freeze_on`. Does not allocate.
    pub(crate) fn reset(&mut self, freeze_on: bool) {
        self.live.reset();
        self.held.reset();
        self.freeze.reset(if freeze_on { 1.0 } else { 0.0 });
    }

    /// Starts the Freeze crossfade toward on (1) or off (0).
    pub(crate) fn set_freeze_target(&mut self, freeze_on: bool) {
        self.freeze.set_target(if freeze_on { 1.0 } else { 0.0 });
    }

    /// The Freeze crossfade's current position: 0 live, 1 held.
    pub(crate) fn freeze_mix(&self) -> f32 {
        self.freeze.current()
    }

    /// Processes one frame through both clouds and crossfades between them at the Freeze
    /// position. While `freeze_on` is set the held cloud's history and write pointer stand still,
    /// so its texture is latched. Never allocates.
    pub(crate) fn process(&mut self, input: [f64; 2], freeze_on: bool) -> [f64; 2] {
        let live = self.live.process(input, true);
        let held = self.held.process(input, !freeze_on);
        let mix = f64::from(self.freeze.next_value()).clamp(0.0, 1.0);
        [live[0] + (held[0] - live[0]) * mix, live[1] + (held[1] - live[1]) * mix]
    }
}
