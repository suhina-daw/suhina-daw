// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The window's memory in the trace (`docs/debugging.md`): the total the control bar shows, and
//! what the window can count of its own share (decoded audio, plug-in states, textures, undo
//! steps), so a trace tells which part moved. What is not counted here (the graphics driver, the
//! browser's library, the rest of the heap) is the own share less these parts. And the list of
//! loaded plug-ins: which plug-in runs in which host process, with that process's memory.

use std::collections::HashSet;
use std::sync::Arc;

use suhina_session::{LoadedPlugin, Projects};

use super::control_bar::ram_text;

/// `count` of a thing: `1 host process`, `2 host processes`.
pub(super) fn counted(count: usize, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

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
        // A decoded file can stand in a pool under two names (the original and its copy in the
        // project's folder after Collect and save): the samples are there once, and count once.
        let mut seen = HashSet::new();
        for session in projects.ids().into_iter().filter_map(|id| projects.get(id)) {
            parts.projects += 1;
            for file in session.audio().files.values() {
                if seen.insert(Arc::as_ptr(file)) {
                    parts.audio.0 += 1;
                    parts.audio.1 += std::mem::size_of_val(file.samples.as_slice()) as u64;
                }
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
            "{}, audio {} {}, plug-in states {} {}, textures {} in {}, undo {}",
            counted(self.projects, "project", "projects"),
            counted(self.audio.0, "file", "files"),
            ram_text(self.audio.1),
            counted(self.states.0, "copy", "copies"),
            ram_text(self.states.1),
            self.textures.0,
            ram_text(self.textures.1),
            counted(self.undo, "step", "steps"),
        );
        if let Some(committed) = self.committed {
            text.push_str(&format!(", committed {}", ram_text(committed)));
        }
        text
    }
}

/// Every open project's plug-in devices that have an instance, in tab and project order.
pub(super) fn loaded_plugins(projects: &Projects) -> Vec<LoadedPlugin> {
    projects.ids().into_iter().filter_map(|id| projects.get(id)).flat_map(|session| session.loaded_plugins()).collect()
}

/// The trace's list of loaded plug-ins: a line of totals, a line for each host process (`hosts`:
/// its id and the memory it reported) naming the plug-ins in it, and a line for the plug-ins no
/// host process is known for. Each plug-in reads `name [format, how it was found] on "track"`,
/// with its status when it is not running. Returns the lines, and the same without the memory:
/// the list is written again when that changes (a plug-in started, stopped or moved to another
/// process, a process reported its memory for the first time), not at every reading of the memory.
pub(super) fn loaded_lines(plugins: &[LoadedPlugin], hosts: &[(u32, u64)]) -> (Vec<String>, String) {
    let entry = |plugin: &LoadedPlugin| {
        let name = if plugin.name.is_empty() { "an unknown plug-in" } else { plugin.name.as_str() };
        let format = plugin.spec.split_once(':').map_or("", |(format, _)| format);
        let found: Vec<&str> = [format, plugin.found].into_iter().filter(|part| !part.is_empty()).collect();
        let mut text = name.to_string();
        if !found.is_empty() {
            text.push_str(&format!(" [{}]", found.join(", ")));
        }
        text.push_str(&format!(" on {:?}", plugin.place));
        if plugin.status != "running" {
            text.push_str(&format!(" ({})", plugin.status));
        }
        text
    };
    // The processes that reported memory, then the ones only a plug-in names, each once.
    let mut ids: Vec<u32> = hosts.iter().map(|(id, _)| *id).collect();
    for id in plugins.iter().filter_map(|plugin| plugin.process) {
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    ids.sort_unstable();
    ids.dedup();
    let mut lines = vec![format!(
        "{} in {}",
        counted(plugins.len(), "plug-in", "plug-ins"),
        counted(ids.len(), "host process", "host processes")
    )];
    let mut shape = lines.clone();
    for id in ids {
        let inside: Vec<String> = plugins.iter().filter(|plugin| plugin.process == Some(id)).map(entry).collect();
        let inside = if inside.is_empty() { "no plug-in listed".to_string() } else { inside.join("; ") };
        let memory = hosts.iter().find(|(host, _)| *host == id).map(|(_, bytes)| ram_text(*bytes));
        lines.push(format!("host {id}, {}: {inside}", memory.as_deref().unwrap_or("no memory report yet")));
        // A process's first report is a change too, so the list soon carries every size.
        shape.push(format!("host {id}{}: {inside}", if memory.is_some() { "" } else { ", no report" }));
    }
    let outside: Vec<String> = plugins.iter().filter(|plugin| plugin.process.is_none()).map(entry).collect();
    if !outside.is_empty() {
        let line = format!("no host process known: {}", outside.join("; "));
        lines.push(line.clone());
        shape.push(line);
    }
    (lines, shape.join("\n"))
}
