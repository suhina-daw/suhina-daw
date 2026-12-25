// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Shared, real-time-safe bowed-string DSP library.
//!
//! `strings_core` retains the validated serializable instrument profiles and the allocation-free
//! Waveguide solver for future work, plus the shared control, articulation and finish helpers
//! used by the Violin, Viola, Cello and Double Bass devices. It has no DAW UI or host glue:
//! device crates map their parameters, MIDI events and note identities onto this crate's types
//! and synthesize through `suhina-strings-fft`.

pub mod articulation;
pub mod engine;
pub mod fingerboard;
pub mod finish;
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
