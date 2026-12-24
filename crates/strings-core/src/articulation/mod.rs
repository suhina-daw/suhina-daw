// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Performance articulation state: legato, bow direction, expression smoothing and enums.
//!
//! The low-level state machine lives with the shared solver; this module owns the control-rate
//! smoothing (`ControlState`/`Controls`), the performance enums and the humanization stream.

pub mod control;
pub mod performance;

pub use control::{CONTROL_RATE_HZ, ControlState, Controls};
pub use performance::{
    Articulation, BowDirection, ExpressionSource, HarmonicMode, Humanizer, PerformanceStyle, PlayMode, ProfileTuning,
};
