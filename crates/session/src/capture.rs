// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The rolling note buffer behind `clip.capture`: what the MIDI inputs played since the last
//! capture ([`docs/spec/midi-capture.md`](../../../docs/spec/midi-capture.md)). The MIDI driver's
//! thread records every key down and up with its live-clock time; the session drains the buffer
//! when the command runs. The buffer is bounded and drops its oldest notes, so a long session
//! cannot grow it without end. It never touches the audio thread.

use std::collections::VecDeque;
use std::sync::{Mutex, MutexGuard};

use suhina_engine::{LiveEvent, LiveSource};

/// The most completed notes the buffer keeps: far more than eight bars hold.
const MAX_NOTES: usize = 4096;
/// The most keys that may be held at once. More than any keyboard sends; past it the oldest
/// held key is closed so the ones still down stay exact.
const MAX_HELD: usize = 2048;
/// How long a note stays capturable: eight bars at the slowest tempo a project plays fit in it.
pub(crate) const KEEP_US: u64 = 180_000_000;

/// A key played and let go, as the buffer keeps it: its velocity 0 to 1 and the live-clock times
/// in microseconds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct CapturedNote {
    pub key: u8,
    pub velocity: f32,
    pub start: u64,
    pub end: u64,
}

/// A key still down.
#[derive(Debug, Clone, Copy)]
struct Held {
    source: LiveSource,
    key: u8,
    velocity: f32,
    start: u64,
}

#[derive(Debug)]
struct State {
    held: VecDeque<Held>,
    /// Keys whose own release came while their source's pedal was down: they sound until the
    /// pedal comes up.
    sustained: VecDeque<Held>,
    /// The sources whose sustain pedal is down.
    pedals: Vec<LiveSource>,
    done: VecDeque<CapturedNote>,
    /// The newest event time seen, so notes read and taken together keep one span.
    latest: u64,
    /// The keys of the last chord played, with the live-clock time of its newest press, for the
    /// sequencer's step key. Kept across captures: it says what was last played, not what waits.
    last: Option<(Vec<u8>, u64)>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            held: VecDeque::with_capacity(MAX_HELD),
            sustained: VecDeque::with_capacity(MAX_HELD),
            pedals: Vec::new(),
            done: VecDeque::with_capacity(MAX_NOTES),
            latest: 0,
            last: None,
        }
    }
}

/// What the MIDI inputs played since the last capture, for `clip.capture`. Shared between the
/// session that reads it and the [`crate::LiveInput`] the MIDI driver writes to.
#[derive(Debug, Default)]
pub(crate) struct Capture {
    state: Mutex<State>,
}

impl Capture {
    /// Records one live event at `time` on the live clock (0 for none), keeping the keys a note
    /// needs and closing one on its release, an all-notes-off or the next press of the key. A
    /// release while the source's sustain pedal is down waits for the pedal. Expression, wheels
    /// and pressure are not captured yet.
    pub(crate) fn record(&self, source: LiveSource, event: LiveEvent, time: u64) {
        let time = if time == 0 { suhina_engine::live_now() } else { time };
        let mut state = self.lock();
        match event {
            LiveEvent::NoteOn { key, velocity } => {
                close_key(&mut state, source, key, time);
                let velocity = if velocity.is_finite() { velocity.clamp(0.0, 1.0) } else { 1.0 };
                if state.held.len() >= MAX_HELD
                    && let Some(old) = state.held.pop_front()
                {
                    push_note(&mut state, old, time);
                }
                state.held.push_back(Held { source, key, velocity, start: time });
                let mut keys: Vec<u8> = state.held.iter().map(|held| held.key).collect();
                keys.sort_unstable();
                keys.dedup();
                state.last = Some((keys, time));
            }
            LiveEvent::NoteOff { key } => {
                if state.pedals.contains(&source) {
                    if let Some(index) = state.held.iter().position(|held| held.source == source && held.key == key)
                        && let Some(held) = state.held.remove(index)
                    {
                        if state.sustained.len() >= MAX_HELD
                            && let Some(old) = state.sustained.pop_front()
                        {
                            push_note(&mut state, old, time);
                        }
                        state.sustained.push_back(held);
                    }
                } else {
                    close_key(&mut state, source, key, time);
                }
            }
            LiveEvent::Sustain { on: true } => {
                if !state.pedals.contains(&source) && state.pedals.len() < MAX_HELD {
                    state.pedals.push(source);
                }
            }
            LiveEvent::Sustain { on: false } => {
                state.pedals.retain(|pedal| *pedal != source);
                let mut index = 0;
                while index < state.sustained.len() {
                    if state.sustained[index].source == source {
                        if let Some(held) = state.sustained.remove(index) {
                            push_note(&mut state, held, time.max(held.start));
                        }
                    } else {
                        index += 1;
                    }
                }
            }
            LiveEvent::AllNotesOff => {
                while let Some(old) = state.held.pop_front() {
                    push_note(&mut state, old, time);
                }
                while let Some(old) = state.sustained.pop_front() {
                    push_note(&mut state, old, time);
                }
            }
            _ => {}
        }
        state.latest = state.latest.max(time);
    }

    /// Takes every note, closing the keys still held at `now` (0 for the live clock), and empties
    /// the buffer.
    pub(crate) fn take(&self, now: u64) -> Vec<CapturedNote> {
        let now = if now == 0 { suhina_engine::live_now() } else { now };
        let mut state = self.lock();
        while let Some(old) = state.held.pop_front() {
            push_note(&mut state, old, now.max(old.start));
        }
        while let Some(old) = state.sustained.pop_front() {
            push_note(&mut state, old, now.max(old.start));
        }
        state.latest = state.latest.max(now);
        trim(&mut state, now);
        state.done.drain(..).collect()
    }

    /// How many notes wait to be captured: the keys still held, the keys the pedal holds, and
    /// the notes completed.
    pub(crate) fn notes(&self) -> usize {
        let mut state = self.lock();
        let now = suhina_engine::live_now().max(state.latest);
        trim(&mut state, now);
        state.held.len() + state.sustained.len() + state.done.len()
    }

    /// The keys of the last chord the MIDI inputs played, with the live-clock time of its newest
    /// press, for a step editor's key.
    pub(crate) fn last(&self) -> Option<(Vec<u8>, u64)> {
        self.lock().last.clone()
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        // A thread that panicked while recording left the buffer whole, not half written.
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// Closes the key on `source` at `time`, when it is down or the pedal holds it: a new press of
/// a key, an all-notes-off, or a release after the pedal came up.
fn close_key(state: &mut State, source: LiveSource, key: u8, time: u64) {
    remove_key(state, source, key, time, false);
    remove_key(state, source, key, time, true);
}

/// Removes one key from the held or the pedal-held queue and closes it at `time`.
fn remove_key(state: &mut State, source: LiveSource, key: u8, time: u64, sustained: bool) {
    let queue = if sustained { &mut state.sustained } else { &mut state.held };
    let held =
        queue.iter().position(|held| held.source == source && held.key == key).and_then(|index| queue.remove(index));
    if let Some(held) = held {
        push_note(state, held, time.max(held.start));
    }
}

/// Adds a completed note, dropping the oldest when the buffer is full.
fn push_note(state: &mut State, held: Held, end: u64) {
    if state.done.len() >= MAX_NOTES {
        state.done.pop_front();
    }
    state.done.push_back(CapturedNote { key: held.key, velocity: held.velocity, start: held.start, end });
}

/// Forgets notes older than [`KEEP_US`] before `now`.
fn trim(state: &mut State, now: u64) {
    let cutoff = now.saturating_sub(KEEP_US);
    while state.done.front().is_some_and(|note| note.end < cutoff) {
        state.done.pop_front();
    }
}

#[cfg(test)]
#[path = "capture_tests.rs"]
mod tests;
