// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Shared, real-time-safe physical-modeling core for bowed-string instruments.
//!
//! `strings_core` owns validated serializable instrument profiles and the allocation-free DSP
//! engine shared by violin, viola, cello and double bass. It has no DAW UI or host glue: device
//! crates map their parameters, MIDI events and note identities onto this crate's types.

pub mod articulation;
pub mod engine;
pub mod fingerboard;
pub mod friction;
pub mod profile;
pub mod solver;
pub mod voice;

pub use articulation::control::{CONTROL_RATE_HZ, ControlState, Controls};
pub use articulation::performance::{
    Articulation, BowDirection, ExpressionSource, HarmonicMode, Humanizer, PerformanceStyle, PlayMode, ProfileTuning,
};
pub use engine::{EngineError, HostSample, StringsEngine};
pub use fingerboard::{FingerContactState, FingerTarget, FingerboardModel};
pub use friction::{FrictionContact, FrictionStep, RosinTables, StrokeKind, StrokeState, jump_mu, yield_factor};
pub use profile::hooks::{ContactFault, DefaultHooks, InstrumentHooks, PrepState};
pub use profile::presets;
pub use profile::{
    BodyModeSpec, BodyModelSpec, BowSpec, FingerboardSpec, InstrumentProfile, PerformanceProfile, ProfileError,
    QualityLevel, QualityProfile, QualityTier, RegisterProfile, RosinSpec, StringSpec, StrokeProfile, TuningSpec,
    WolfNoteSpec,
};
pub use voice::{NoteEventError, NoteExpressionKind, NoteExpressionState, NoteId, NoteLifetimes};
