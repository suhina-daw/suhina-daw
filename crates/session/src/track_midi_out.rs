// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The tracks' MIDI output ports (`docs/spec/midi-output.md`): the ports the active project's
//! tracks send to are kept open, and a thread of their own writes what the engine sends each
//! one when it is due. The engine stamps every message with the time its frame is heard on the
//! live clock ([`suhina_engine::live_now`]); the thread holds it until then, so notes keep the
//! spacing of the frames they were played on whatever the block size, and come out with the
//! sound of the block rather than as early as the engine renders ahead.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use suhina_engine::{MidiOutMessage, MidiOutReceiver, live_now, port_id};

use crate::midi::{MidiOut, MidiSystem};

/// How long the thread sleeps at most between looks at the queue: a message is late by at
/// most this when its time has come between two looks.
const TICK: Duration = Duration::from_micros(500);
/// Messages waiting for their time; past that, the earliest go at once.
const WAITING: usize = 8192;

/// What the writing thread shares with the session: the engine's queue, and the open ports
/// by [`port_id`] of their name.
#[derive(Default)]
struct Shared {
    receiver: Option<MidiOutReceiver>,
    ports: BTreeMap<u64, Port>,
}

struct Port {
    name: String,
    out: Box<dyn MidiOut>,
}

/// The tracks' MIDI output ports and the thread that writes to them.
pub(crate) struct TrackOutputs {
    shared: Arc<Mutex<Shared>>,
    stop: Arc<AtomicBool>,
    started: bool,
    /// The ports the project's tracks send to, as last synced.
    wanted: Vec<String>,
    /// Ports that could not be opened, said once each.
    failed: Vec<String>,
}

impl Default for TrackOutputs {
    fn default() -> Self {
        Self {
            shared: Arc::new(Mutex::new(Shared::default())),
            stop: Arc::new(AtomicBool::new(false)),
            started: false,
            wanted: Vec::new(),
            failed: Vec::new(),
        }
    }
}

impl Drop for TrackOutputs {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn lock(shared: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The all-notes-off a port gets on each of its channels when it is closed: a device that was
/// sent notes keeps none sounding.
fn all_notes_off(out: &dyn MidiOut) {
    for channel in 0..16u8 {
        let _ = out.send(&[0xB0 | channel, 123, 0]);
    }
}

impl TrackOutputs {
    /// Takes the engine's queue of a new player: what it sends from now on is written out.
    pub(crate) fn connect(&mut self, receiver: MidiOutReceiver) {
        lock(&self.shared).receiver = Some(receiver);
        self.start();
    }

    /// Whether `name` is open for a track.
    #[cfg(test)]
    pub(crate) fn is_open(&self, name: &str) -> bool {
        lock(&self.shared).ports.values().any(|p| p.name == name)
    }

    /// Opens the ports in `wanted` that `available` lists and are not open, and closes the ones
    /// no track sends to any more or that are gone (each with an all-notes-off first), or that
    /// re-enumerated (`renumbered`: its connection died with the device). Returns what the
    /// user should hear about: a port that could not be opened, once.
    pub(crate) fn sync(
        &mut self,
        system: Option<&Arc<dyn MidiSystem>>,
        wanted: &[String],
        available: &[String],
        renumbered: &[String],
    ) -> Vec<String> {
        self.wanted = wanted.to_vec();
        let mut notices = Vec::new();
        let mut shared = lock(&self.shared);
        let gone: Vec<u64> = shared
            .ports
            .iter()
            .filter(|(_, p)| !wanted.contains(&p.name) || !available.contains(&p.name) || renumbered.contains(&p.name))
            .map(|(id, _)| *id)
            .collect();
        for id in gone {
            if let Some(port) = shared.ports.remove(&id) {
                all_notes_off(port.out.as_ref());
            }
        }
        let Some(system) = system else { return notices };
        for name in wanted.iter().filter(|n| available.contains(n)) {
            let id = port_id(name);
            if shared.ports.contains_key(&id) {
                continue;
            }
            match system.open_output(name) {
                Ok(out) => {
                    self.failed.retain(|f| f != name);
                    shared.ports.insert(id, Port { name: name.clone(), out });
                }
                Err(e) if !self.failed.contains(name) => {
                    self.failed.push(name.clone());
                    notices.push(format!("MIDI output {name} could not be opened: {e}"));
                }
                Err(_) => {}
            }
        }
        drop(shared);
        if !self.wanted.is_empty() {
            self.start();
        }
        notices
    }

    /// The ports the tracks send to, as last synced.
    pub(crate) fn wanted(&self) -> &[String] {
        &self.wanted
    }

    fn start(&mut self) {
        if self.started {
            return;
        }
        let shared = Arc::clone(&self.shared);
        let stop = Arc::clone(&self.stop);
        self.started = std::thread::Builder::new()
            .name("suhina-track-midi-out".into())
            .spawn(move || write_loop(&shared, &stop))
            .is_ok();
    }
}

/// The writing thread: takes what the engine sent, holds each message until its time, and
/// writes it to its port. Ends when the session's [`TrackOutputs`] is dropped.
fn write_loop(shared: &Mutex<Shared>, stop: &AtomicBool) {
    let mut waiting: Vec<MidiOutMessage> = Vec::with_capacity(WAITING);
    while !stop.load(Ordering::Relaxed) {
        let mut guard = lock(shared);
        let Shared { receiver, ports } = &mut *guard;
        if let Some(receiver) = receiver.as_mut() {
            while let Some(message) = receiver.pop() {
                if waiting.len() >= WAITING {
                    // A port that cannot keep up: the earliest goes at once.
                    let first = waiting.remove(0);
                    if let Some(port) = ports.get(&first.port) {
                        let _ = port.out.send(first.data());
                    }
                }
                waiting.push(message);
            }
        }
        let now = live_now();
        due(&mut waiting, now, |message| {
            if let Some(port) = guard.ports.get(&message.port)
                && let Err(e) = port.out.send(message.data())
            {
                suhina_plugins::trace!("track midi out {}: {e}", port.name);
            }
        });
        drop(guard);
        std::thread::sleep(TICK);
    }
}

/// Hands every message of `waiting` due by `now` to `send`, in order of time and, at the same
/// time, in the order they came, and keeps the rest.
pub(crate) fn due(waiting: &mut Vec<MidiOutMessage>, now: u64, mut send: impl FnMut(&MidiOutMessage)) {
    // A stable sort: messages at one time keep the order the engine made them in (a release
    // before the next note on the same key).
    waiting.sort_by_key(|m| m.time);
    let ready = waiting.iter().take_while(|m| m.time <= now).count();
    for message in waiting.drain(..ready) {
        send(&message);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(time: u64, key: u8) -> MidiOutMessage {
        MidiOutMessage { port: 1, time, bytes: [0x90, key, 100], len: 3 }
    }

    /// What the fake ports were sent: each port's name and the message.
    type Written = Arc<Mutex<Vec<(String, Vec<u8>)>>>;

    /// A system whose output ports record what is written to them.
    #[derive(Default)]
    struct Fake {
        written: Written,
    }

    struct FakeOut {
        name: String,
        written: Written,
    }

    impl MidiOut for FakeOut {
        fn send(&self, bytes: &[u8]) -> Result<(), String> {
            self.written.lock().unwrap().push((self.name.clone(), bytes.to_vec()));
            Ok(())
        }
    }

    impl MidiSystem for Fake {
        fn ports(&self) -> Result<Vec<(String, String)>, String> {
            Ok(Vec::new())
        }

        fn open(&self, _: &str, _: Arc<crate::LiveInput>) -> Result<Box<dyn std::any::Any + Send>, String> {
            Err("no inputs".into())
        }

        fn open_output(&self, name: &str) -> Result<Box<dyn MidiOut>, String> {
            Ok(Box::new(FakeOut { name: name.into(), written: Arc::clone(&self.written) }))
        }
    }

    #[test]
    fn the_ports_tracks_send_to_are_opened_and_closed_with_all_notes_off() {
        let fake = Fake::default();
        let written = Arc::clone(&fake.written);
        let system: Arc<dyn MidiSystem> = Arc::new(fake);
        let mut outputs = TrackOutputs::default();
        let available = vec!["Synth".to_string(), "Other".to_string()];
        // A port that is not there is not opened, and one plugged in later is.
        outputs.sync(Some(&system), &["Gone".into()], &available, &[]);
        assert!(!outputs.is_open("Gone"));
        outputs.sync(Some(&system), &["Synth".into()], &available, &[]);
        assert!(outputs.is_open("Synth") && !outputs.is_open("Other"));
        // No track sends to it any more: closed, every channel told all notes off.
        outputs.sync(Some(&system), &[], &available, &[]);
        assert!(!outputs.is_open("Synth"));
        let offs: Vec<_> = written.lock().unwrap().clone();
        assert_eq!(offs.len(), 16);
        assert!(offs.iter().all(|(port, bytes)| port == "Synth" && bytes[1] == 123));
        // Unplugged, then back: closed, then opened again.
        outputs.sync(Some(&system), &["Synth".into()], &available, &[]);
        outputs.sync(Some(&system), &["Synth".into()], &[], &[]);
        assert!(!outputs.is_open("Synth"));
        outputs.sync(Some(&system), &["Synth".into()], &available, &["Synth".into()]);
        assert!(outputs.is_open("Synth"));
    }

    #[test]
    fn messages_wait_for_their_time_and_keep_their_order() {
        let mut waiting = vec![message(300, 3), message(100, 1), message(100, 2), message(0, 0)];
        let mut sent = Vec::new();
        due(&mut waiting, 100, |m| sent.push(m.bytes[1]));
        assert_eq!(sent, vec![0, 1, 2]);
        assert_eq!(waiting.len(), 1);
        due(&mut waiting, 299, |m| sent.push(m.bytes[1]));
        assert_eq!(sent.len(), 3);
        due(&mut waiting, 300, |m| sent.push(m.bytes[1]));
        assert_eq!(sent, vec![0, 1, 2, 3]);
    }
}
