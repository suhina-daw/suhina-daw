// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Computer keys that launch slots, scenes and stop buttons, and the mapping mode that sets
//! them: the project's controller mappings, made with `mapping.add` and `mapping.remove`
//! (`docs/spec/ui-session-view.md` › Launch keys, `docs/spec/midi-mapping.md` › Launch keys). A key down is the press and a key up the
//! release, and both run the command the mouse would ([`suhina_session::mapped_command`]). A
//! mapped key wins over a shortcut while the Launcher view is shown and no text field has the
//! keyboard; the window decides that and calls [`LaunchKeys::handle`] only then.
//!
//! MIDI notes launch the same way (`docs/spec/clip-launching.md` › Launching from keys and
//! notes): the live input takes the notes the project maps ([`mapped_notes`]) before they play,
//! and [`LaunchKeys::handle_notes`] runs their presses and releases, in any view and whether or
//! not the window has the keyboard. In the mapping mode it takes every note and maps the next
//! one to the picked control.

use egui::{Align2, Event, Key, Painter, Rect, StrokeKind};
use serde_json::json;
use std::collections::BTreeSet;

use suhina_engine::model::{MappingSource, MappingTarget, Project};
use suhina_session::MappedNote;

use crate::kit::theme::{self, PAD};
use crate::kit::widgets::{self, Action};

/// The mapping mode: on or off, and the control picked to map a key to.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MapMode {
    pub on: bool,
    pub selected: Option<MappingTarget>,
}

/// What the window keeps for launch keys between frames: the mapping mode and the keys held
/// down, so each gets its release even when the window loses the keyboard.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LaunchKeys {
    pub mode: MapMode,
    held: Vec<MappingSource>,
    /// The MIDI notes whose press ran a command, so only those run a release.
    held_notes: Vec<MappingSource>,
}

/// The MIDI notes `project` maps, as (channel 1 to 16, note): what the live input takes
/// instead of playing ([`suhina_session::LiveInput::set_mapped_notes`]).
pub fn mapped_notes(project: &Project) -> BTreeSet<(u8, u8)> {
    project
        .controller_mappings
        .iter()
        .filter_map(|mapping| match mapping.source {
            MappingSource::Note { channel, note } => Some((channel, note)),
            MappingSource::Key(_) => None,
        })
        .collect()
}

/// One key event, as [`LaunchKeys::handle`] needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyEvent {
    pub key: Key,
    pub pressed: bool,
    pub repeat: bool,
    /// Ctrl, Alt, Shift or Cmd was down: a shortcut, never a launch key.
    pub modifiers: bool,
}

/// What [`LaunchKeys::handle`] did with an event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Not a launch key: the shortcuts see it.
    Pass,
    /// Taken: the shortcuts must not see it.
    Taken,
}

impl LaunchKeys {
    /// Turns mapping on or off; off forgets the picked control.
    pub fn toggle_mode(&mut self) {
        self.mode.on = !self.mode.on;
        self.mode.selected = None;
    }

    /// Picks `target` in the mapping mode, or drops it when it was picked already.
    pub fn pick(&mut self, target: MappingTarget) {
        self.mode.selected = if self.mode.selected == Some(target) { None } else { Some(target) };
    }

    /// Releases every held key: the window lost the keyboard or left the Launcher view, and no
    /// key up will come. A gate or repeat clip stops as if its key had come up.
    pub fn release_all(&mut self, project: &Project, actions: &mut Vec<Action>) {
        for source in std::mem::take(&mut self.held) {
            if let Some((id, params)) = suhina_session::mapped_command(project, &source, false) {
                actions.push(Action::new(id, params));
            }
        }
    }

    /// Handles one key event while the Launcher view has the keyboard. In the mapping mode a key
    /// down maps the key to the picked control (Delete and Backspace remove its mappings, Escape
    /// leaves the mode); otherwise a mapped key down runs its press and its key up its release.
    /// Repeats of a held key are taken and do nothing.
    pub fn handle(&mut self, project: &Project, event: &KeyEvent, actions: &mut Vec<Action>) -> Outcome {
        let source = MappingSource::key(event.key.name());
        if !event.pressed {
            let Some(source) = source else { return Outcome::Pass };
            let Some(at) = self.held.iter().position(|s| *s == source) else { return Outcome::Pass };
            self.held.remove(at);
            if let Some((id, params)) = suhina_session::mapped_command(project, &source, false) {
                actions.push(Action::new(id, params));
            }
            return Outcome::Taken;
        }
        if event.modifiers {
            return Outcome::Pass;
        }
        if self.mode.on {
            return self.learn(event, source, actions);
        }
        let Some(source) = source else { return Outcome::Pass };
        if self.held.contains(&source) {
            return Outcome::Taken;
        }
        match suhina_session::mapped_command(project, &source, true) {
            Some((id, params)) => {
                actions.push(Action::new(id, params));
                self.held.push(source);
                Outcome::Taken
            }
            None => Outcome::Pass,
        }
    }

    /// Handles the presses and releases of the MIDI notes the live input took, oldest first.
    /// In the mapping mode a press maps the note to the picked control and launches nothing;
    /// otherwise a press runs the mapped command and its release the release. A release runs
    /// only for a note whose press ran here, so the note that was just learned, or one that
    /// went down before its mapping existed, releases nothing.
    pub fn handle_notes(&mut self, project: &Project, notes: &[MappedNote], actions: &mut Vec<Action>) {
        for note in notes {
            let Some(source) = MappingSource::note(note.channel, note.note) else { continue };
            if !note.pressed {
                let Some(at) = self.held_notes.iter().position(|s| *s == source) else { continue };
                self.held_notes.remove(at);
                if let Some((id, params)) = suhina_session::mapped_command(project, &source, false) {
                    actions.push(Action::new(id, params));
                }
            } else if self.mode.on {
                if let Some(target) = self.mode.selected {
                    let params = json!({ "target": target_params(target), "source": source.name() });
                    actions.push(Action::new("mapping.add", params));
                }
            } else if let Some((id, params)) = suhina_session::mapped_command(project, &source, true) {
                actions.push(Action::new(id, params));
                if !self.held_notes.contains(&source) {
                    self.held_notes.push(source);
                }
            }
        }
    }

    /// Forgets the notes held: the project they were pressed in is no longer the active one,
    /// and it released them itself as it left.
    pub fn forget_notes(&mut self) {
        self.held_notes.clear();
    }

    fn learn(&mut self, event: &KeyEvent, source: Option<MappingSource>, actions: &mut Vec<Action>) -> Outcome {
        if event.key == Key::Escape {
            self.toggle_mode();
            return Outcome::Taken;
        }
        let Some(target) = self.mode.selected else { return Outcome::Pass };
        if event.repeat {
            return Outcome::Taken;
        }
        let mut params = json!({ "target": target_params(target) });
        if matches!(event.key, Key::Delete | Key::Backspace) {
            actions.push(Action::new("mapping.remove", params));
        } else if let Some(source) = source {
            params["source"] = json!(source.name());
            actions.push(Action::new("mapping.add", params));
        } else {
            return Outcome::Pass;
        }
        Outcome::Taken
    }
}

/// `target` as the `target` parameter of the `mapping.*` commands: its command, and the track
/// and scene that command fixes.
pub fn target_params(target: MappingTarget) -> serde_json::Value {
    let mut params = json!({ "command": target.command() });
    if let Some(track) = target.track() {
        params["track"] = json!(track.0);
    }
    if let Some(scene) = target.scene() {
        params["scene"] = json!(scene);
    }
    params
}

/// The key events in `events`, in order, with their place in the list.
pub fn key_events(events: &[Event]) -> Vec<(usize, KeyEvent)> {
    events
        .iter()
        .enumerate()
        .filter_map(|(index, event)| match event {
            Event::Key { key, pressed, repeat, modifiers, .. } => {
                Some((index, KeyEvent { key: *key, pressed: *pressed, repeat: *repeat, modifiers: modifiers.any() }))
            }
            _ => None,
        })
        .collect()
}

/// Draws the mapping mode over a control: a tint, an outline when it is picked, and the keys
/// mapped to it in small text at its right edge, `inset` points in from it (a scene keeps its
/// number visible).
/// It is `mapping-overlay`, `[selected]` while picked.
pub fn overlay(painter: &Painter, rect: Rect, label: Option<&str>, picked: bool, inset: f32) {
    let look = crate::kit::element::MAPPING_OVERLAY.attr(crate::kit::element::Selected, picked).look();
    painter.rect_filled(rect, 0.0, look.background_or(look.accent().gamma_multiply(if picked { 0.30 } else { 0.12 })));
    if picked {
        painter.rect_stroke(rect.shrink(0.5), 0.0, egui::Stroke::new(1.5, look.border()), StrokeKind::Inside);
    }
    if let Some(label) = label {
        let font = theme::mono_font(theme::TEXT_SMALL);
        let width = (rect.width() * 0.6).max(0.0);
        let right = rect.right() - PAD - inset;
        let area = Rect::from_min_max(egui::pos2(right - width, rect.top()), egui::pos2(right, rect.bottom()));
        widgets::text_in(painter, area, Align2::RIGHT_CENTER, label, font, look.color());
    }
}

#[cfg(test)]
#[path = "launch_keys_tests.rs"]
mod tests;
