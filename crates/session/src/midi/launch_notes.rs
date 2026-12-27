// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! MIDI notes the project's controller mappings take before they play
//! (`docs/spec/midi-mapping.md` › Conflicts, `docs/spec/clip-launching.md` › Launching from keys
//! and notes): a note whose channel and key are a mapping's source does not reach the engine or
//! the capture buffer. Its note on is queued as a press and its note off as a release, for the
//! window to run through [`crate::mapped_command`] as it runs a mapped key. Everything that
//! belongs to a taken note (its expression, its release, its choke) is taken with it.

use std::collections::{BTreeSet, VecDeque};
use std::sync::Arc;

use suhina_device_api::{NoteInstanceEvent, NoteInstanceId};
use suhina_engine::{LiveEvent, LiveSource};

/// How many presses and releases wait for the window before a new press is dropped. A release
/// is always queued, so the queue holds at most this and [`HELD_CAP`] more.
const QUEUE_CAP: usize = 512;
/// How many taken occurrences are held at once; a press past it is dropped, not played.
const HELD_CAP: usize = 256;

/// A press or a release of a MIDI note the mappings took: `channel` 1 to 16 and `note` 0 to
/// 127, as a mapping's `note:<channel>:<note>` source names them. `port` is the input port it
/// came from ([`LiveSource::port`]): a source names none, but the release of a note that is down
/// on two ports is that of its own port's press.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MappedNote {
    pub port: u64,
    pub channel: u8,
    pub note: u8,
    pub pressed: bool,
}

/// Called on the MIDI driver's thread when a press or release is queued, so an idle window
/// draws a frame and runs it.
pub type MappedWaker = Arc<dyn Fn() + Send + Sync>;

/// A taken note that is down: where it came from, its key, and the occurrence it started when
/// the port resolves notes into occurrences.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Held {
    source: LiveSource,
    key: u8,
    id: Option<NoteInstanceId>,
    /// Its press was queued, so its release is owed. False for a press dropped at a full
    /// queue: the note is still taken to its end, and nothing is run for it.
    queued: bool,
}

/// The notes the mappings take, the ones held now and the presses and releases not yet run.
#[derive(Default)]
pub(super) struct Taken {
    /// The mapped notes, as (channel 1 to 16, note).
    notes: BTreeSet<(u8, u8)>,
    /// Session, edit count and learn mode of the last window update.
    pub(super) revision: Option<(u64, u64, bool)>,
    /// Every note is taken: the mapping mode is on and learns the next one.
    every: bool,
    held: Vec<Held>,
    queue: VecDeque<MappedNote>,
    waker: Option<MappedWaker>,
}

impl std::fmt::Debug for Taken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Taken")
            .field("notes", &self.notes)
            .field("every", &self.every)
            .field("held", &self.held)
            .field("queue", &self.queue)
            .finish_non_exhaustive()
    }
}

impl Taken {
    /// Sets the notes to take. Notes held now stay taken until they are let go.
    pub(super) fn set(&mut self, notes: BTreeSet<(u8, u8)>, every: bool) {
        self.revision = None;
        self.notes = notes;
        self.every = every;
    }

    pub(super) fn set_waker(&mut self, waker: Option<MappedWaker>) {
        self.waker = waker;
    }

    /// Whether `event` from `source` is the mappings': it must not play or be captured. Queues
    /// the press or release it stands for.
    pub(super) fn take(&mut self, source: LiveSource, event: &LiveEvent) -> bool {
        // Port 0 is the computer keyboard and other in-app sends, not a MIDI input.
        if source.port == 0 {
            return false;
        }
        match *event {
            LiveEvent::NoteOn { key, velocity } if velocity > 0.0 => self.press(source, key, None),
            LiveEvent::NoteOn { key, .. } | LiveEvent::NoteOff { key } => {
                self.release(|held| held.source == source && held.key == key && held.id.is_none())
            }
            LiveEvent::Instance { id, event: NoteInstanceEvent::On { key, .. } } => self.press(source, key, Some(id)),
            LiveEvent::Instance { id, event: NoteInstanceEvent::Off { .. } | NoteInstanceEvent::Choke { .. } } => {
                self.release(|held| held.id == Some(id))
            }
            LiveEvent::Instance { id, event: NoteInstanceEvent::Expression { .. } } => {
                self.held.iter().any(|held| held.id == Some(id))
            }
            LiveEvent::AllNotesOff => {
                // The source's taken notes are let go; the message itself goes on to the engine.
                self.release(|held| held.source == source);
                false
            }
            _ => false,
        }
    }

    /// Lets go of every taken note and returns what was not run yet, releases last: a project
    /// handoff runs it on the project the notes were pressed in.
    pub(super) fn hand_off(&mut self) -> Vec<MappedNote> {
        self.release(|_| true);
        self.revision = None;
        self.notes.clear();
        self.every = false;
        self.queue.drain(..).collect()
    }

    pub(super) fn drain(&mut self) -> Vec<MappedNote> {
        self.queue.drain(..).collect()
    }

    pub(super) fn held_count(&self) -> usize {
        self.held.len()
    }

    fn press(&mut self, source: LiveSource, key: u8, id: Option<NoteInstanceId>) -> bool {
        // A second note on without a note off between: the pad is still down. It stays the
        // mapping's whatever the mappings say now, and it is one press. A port that resolves
        // notes into occurrences ends them one by one, so each is kept for its own release.
        if let Some(first) = self.held.iter().find(|held| held.source == source && held.key == key).copied() {
            let known = self.held.iter().any(|held| held.source == source && held.key == key && held.id == id);
            if id.is_some() && !known && self.held.len() < HELD_CAP {
                self.held.push(Held { id, ..first });
            }
            return true;
        }
        let channel = source.channel.saturating_add(1);
        if !(self.every || self.notes.contains(&(channel, key))) {
            return false;
        }
        // More notes held than any controller has keys: the press is dropped and not played.
        if self.held.len() >= HELD_CAP {
            return true;
        }
        // At a full queue the press is dropped whole: the note stays taken to its end, so its
        // note off does not reach a track that never heard it, and no release is owed. A
        // release is never dropped, and there are at most as many as notes held.
        let queued = self.queue.len() < QUEUE_CAP;
        self.held.push(Held { source, key, id, queued });
        if queued {
            self.push(MappedNote { port: source.port, channel, note: key, pressed: true });
        }
        true
    }

    /// Lets go of the held occurrences `which` picks; true when there was one. A pad is
    /// released when the last occurrence of its key from its source ends.
    fn release(&mut self, which: impl Fn(&Held) -> bool) -> bool {
        let mut any = false;
        let mut index = 0;
        while let Some(held) = self.held.get(index).copied() {
            if !which(&held) {
                index += 1;
                continue;
            }
            self.held.remove(index);
            any = true;
            let last = !self.held.iter().any(|other| other.source == held.source && other.key == held.key);
            if last && held.queued {
                let channel = held.source.channel.saturating_add(1);
                self.push(MappedNote { port: held.source.port, channel, note: held.key, pressed: false });
            }
        }
        any
    }

    fn push(&mut self, note: MappedNote) {
        self.queue.push_back(note);
        if let Some(waker) = self.waker.as_ref() {
            waker();
        }
    }
}

#[cfg(test)]
#[path = "launch_notes_tests.rs"]
mod tests;
