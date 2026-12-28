// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Bow-stroke state and envelope helpers for the friction module.

use crate::articulation::Articulation;
use crate::profile::StrokeProfile;

/// Resolved physical stroke kind used by the bow contact.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum StrokeKind {
    #[default]
    Slur,
    Detache,
    Martele,
    Spiccato,
    Tremolo,
    Retake,
}

impl StrokeKind {
    /// Resolves a user-facing [`Articulation`] plus overlap into a physical stroke.
    pub fn resolve(articulation: Articulation, overlap: bool) -> Self {
        match articulation {
            Articulation::Auto => {
                if overlap {
                    Self::Slur
                } else {
                    Self::Detache
                }
            }
            Articulation::Detache => Self::Detache,
            Articulation::Martele => Self::Martele,
            Articulation::Spiccato => Self::Spiccato,
            Articulation::Tremolo => Self::Tremolo,
            Articulation::Retake => Self::Retake,
        }
    }

    /// Force multiplier for this stroke from the instrument's [`StrokeProfile`].
    pub fn force_scale(self, strokes: &StrokeProfile) -> f64 {
        match self {
            Self::Slur => strokes.slur_force_scale,
            Self::Detache => strokes.detache_force_scale,
            Self::Martele => strokes.martele_force_scale,
            Self::Spiccato => strokes.spiccato_force_scale,
            Self::Tremolo => strokes.tremolo_force_scale,
            Self::Retake => strokes.detache_force_scale,
        }
    }
}

/// Per-stroke timing/envelope state advanced at the solver rate.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StrokeState {
    pub kind: StrokeKind,
    pub elapsed_s: f64,
    pub spiccato_left_s: f64,
    pub lift_s: f64,
}

impl Default for StrokeState {
    fn default() -> Self {
        Self { kind: StrokeKind::Slur, elapsed_s: 0.0, spiccato_left_s: 0.0, lift_s: 0.0 }
    }
}

impl StrokeState {
    pub fn begin(&mut self, kind: StrokeKind, spiccato_seconds: f64) {
        self.kind = kind;
        self.elapsed_s = 0.0;
        self.spiccato_left_s = if kind == StrokeKind::Spiccato { spiccato_seconds.max(0.0) } else { 0.0 };
    }

    pub fn advance(&mut self, dt: f64) {
        self.elapsed_s += dt;
        if self.spiccato_left_s > 0.0 {
            self.spiccato_left_s = (self.spiccato_left_s - dt).max(0.0);
        }
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }
}
