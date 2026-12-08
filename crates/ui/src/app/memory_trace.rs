// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The window's memory in the trace (`docs/debugging.md`): the total the control bar shows, and
//! what the window can count of its own share (decoded audio, plug-in states, textures, undo
//! steps), so a trace tells which part moved. What is not counted here (the graphics driver, the
//! browser's library, the rest of the heap) is the own share less these parts.

use suhina_session::Projects;

use super::control_bar::ram_text;

/// Whether a memory reading goes into the trace, as the hosts decide for theirs: one a minute, or
/// when it moved by a tenth since the last one traced (`last`: that reading and its time in
/// seconds).
pub(super) fn worth_tracing(last: Option<(u64, f64)>, bytes: u64, now: f64) -> bool {
    last.is_none_or(|(was, at)| now - at >= 60.0 || bytes.abs_diff(was) > was / 10)
}

/// What the window can count of its own memory.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(super) struct Parts {
    /// The open projects (tabs).
    pub projects: usize,
    /// Their decoded audio files and those files' bytes (32-bit float samples).
    pub audio: (usize, u64),
    /// The copies of plug-in states their racks hold, and those copies' bytes.
    pub states: (usize, u64),
    /// Their undo steps together.
    pub undo: usize,
    /// The textures the window has made (theme artwork, text, waveforms) and their bytes before
    /// they go to the graphics driver, which keeps a copy of its own.
    pub textures: (usize, u64),
    /// The memory committed to the process, where the system tells (Windows: what only this
    /// process uses, paged out or not).
    pub committed: Option<u64>,
}

impl Parts {
    /// The parts as they are now. Reads sizes only: nothing is copied or waited for.
    pub(super) fn gather(projects: &Projects, ctx: &egui::Context) -> Self {
        let mut parts = Self::default();
        for session in projects.ids().into_iter().filter_map(|id| projects.get(id)) {
            parts.projects += 1;
            for file in session.audio().files.values() {
                parts.audio.0 += 1;
                parts.audio.1 += std::mem::size_of_val(file.samples.as_slice()) as u64;
            }
            let (count, bytes) = session.rack().state_bytes();
            parts.states.0 += count;
            parts.states.1 += bytes;
            parts.undo += session.undo_steps().0;
        }
        let textures = ctx.tex_manager();
        for (_, texture) in textures.read().allocated() {
            parts.textures.0 += 1;
            parts.textures.1 += texture.bytes_used() as u64;
        }
        if cfg!(windows) {
            parts.committed = memory_stats::memory_stats().map(|stats| stats.virtual_mem as u64);
        }
        parts
    }

    /// The parts as the trace's `app memory parts:` line says them.
    pub(super) fn text(&self) -> String {
        let mut text = format!(
            "{} projects, audio {} files {}, plug-in states {} copies {}, textures {} in {}, undo {} steps",
            self.projects,
            self.audio.0,
            ram_text(self.audio.1),
            self.states.0,
            ram_text(self.states.1),
            self.textures.0,
            ram_text(self.textures.1),
            self.undo,
        );
        if let Some(committed) = self.committed {
            text.push_str(&format!(", committed {}", ram_text(committed)));
        }
        text
    }
}
