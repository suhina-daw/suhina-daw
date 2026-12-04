// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The tracks' MIDI output ports (`docs/spec/midi-output.md`): the ports the active project's
//! tracks send to are kept open, and a thread of their own writes what the engine sends each
//! one when it is due. The engine stamps every message with the time its frame is heard on the
//! live clock ([`suhina_engine::live_now`]); the thread holds it until then, so notes keep the
//! spacing of the frames they were played on whatever the block size, and come out with the
//! sound of the block rather than as early as the engine renders ahead.
//!
//! The thread starts with the first port a track sends to, and sleeps without waking while no
//! port is wanted. It also opens and closes the ports: `sync` only leaves it a [`Plan`], so the
//! UI thread that calls it never waits for a driver, not even for a port the thread is blocked
//! writing to. The thread takes the shared lock only to move messages, look up ports and take
//! the plan: ports are opened, written and closed with the lock released.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use suhina_engine::{MidiOutMessage, MidiOutReceiver, live_now, port_id};

use crate::midi::{MidiOut, MidiSystem};

/// How long the thread sleeps at most between looks at the queue while a port is wanted: a
/// message is late by at most this when its time has come between two looks. The engine's
/// queue cannot wake it (the audio thread never signals), so it looks this often then.
const TICK: Duration = Duration::from_micros(500);
/// Messages waiting for their time; past that, the newest are dropped (never one sent early).
const WAITING: usize = 8192;

/// What the writing thread shares with the session: the engine's queue, the open ports by
/// [`port_id`] of their name, and whether any port is wanted.
#[derive(Default)]
struct Shared {
    receiver: Option<MidiOutReceiver>,
    ports: BTreeMap<u64, Arc<Port>>,
    /// A track sends to a port: the thread looks at the queue every [`TICK`]; else it sleeps
    /// until told.
    active: bool,
    /// The ports to open and close, left by [`TrackOutputs::sync`] for the thread.
    plan: Option<Plan>,
    /// The thread is carrying out a plan it took.
    carrying: bool,
    /// What the user should hear about from the last plans: a port that could not be opened.
    notices: Vec<String>,
    /// Ports that could not be opened, said once each.
    failed: Vec<String>,
}

/// Which ports should be open, for the thread to carry out: [`TrackOutputs::sync`]'s arguments.
struct Plan {
    system: Option<Arc<dyn MidiSystem>>,
    wanted: Vec<String>,
    available: Vec<String>,
    /// Ports that re-enumerated since the plan before was carried out: reopened even when open.
    renumbered: Vec<String>,
}

/// An open port. Its own lock lets the thread write it while `sync` closes another one.
struct Port {
    name: String,
    out: Mutex<Box<dyn MidiOut>>,
}

impl Port {
    fn send(&self, bytes: &[u8]) -> Result<(), String> {
        self.out.lock().unwrap_or_else(PoisonError::into_inner).send(bytes)
    }
}

/// The lock and the signal that wakes the thread when ports are wanted again or it is to stop.
#[derive(Default)]
struct Gate {
    shared: Mutex<Shared>,
    wake: Condvar,
}

/// The tracks' MIDI output ports and the thread that writes to them.
pub(crate) struct TrackOutputs {
    shared: Arc<Gate>,
    stop: Arc<AtomicBool>,
    started: bool,
    /// The ports the project's tracks send to, as last synced.
    wanted: Vec<String>,
}

impl Default for TrackOutputs {
    fn default() -> Self {
        Self {
            shared: Arc::new(Gate::default()),
            stop: Arc::new(AtomicBool::new(false)),
            started: false,
            wanted: Vec::new(),
        }
    }
}

impl Drop for TrackOutputs {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let _guard = lock(&self.shared.shared);
        self.shared.wake.notify_all();
    }
}

fn lock(shared: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The all-notes-off a port gets on each of its channels when it is closed: a device that was
/// sent notes keeps none sounding.
fn all_notes_off(port: &Port) {
    for channel in 0..16u8 {
        let _ = port.send(&[0xB0 | channel, 123, 0]);
    }
}

impl TrackOutputs {
    /// Takes the engine's queue of a new player: what it sends from now on is written out once
    /// a track sends to a port (the thread starts with the first one).
    pub(crate) fn connect(&mut self, receiver: MidiOutReceiver) {
        lock(&self.shared.shared).receiver = Some(receiver);
    }

    /// Whether `name` is open for a track.
    pub(crate) fn is_open(&self, name: &str) -> bool {
        lock(&self.shared.shared).ports.values().any(|p| p.name == name)
    }

    /// Whether the writing thread has been started.
    #[cfg(test)]
    pub(crate) fn is_started(&self) -> bool {
        self.started
    }

    /// Has the writing thread open the ports in `wanted` that `available` lists and are not
    /// open, and close the ones no track sends to any more or that are gone (each with an
    /// all-notes-off first), or that re-enumerated (`renumbered`: its connection died with the
    /// device). Returns what the user should hear about from the plans the thread carried out
    /// so far: a port that could not be opened, once. Never calls the driver itself, so a
    /// driver blocked in a write never holds up the UI thread.
    pub(crate) fn sync(
        &mut self,
        system: Option<&Arc<dyn MidiSystem>>,
        wanted: &[String],
        available: &[String],
        renumbered: &[String],
    ) -> Vec<String> {
        self.wanted = wanted.to_vec();
        let active = !self.wanted.is_empty();
        let notices = {
            let mut shared = lock(&self.shared.shared);
            // Ports are opened only by the thread: before it starts none is open, so a plan
            // with nothing wanted has nothing to do.
            if self.started || active {
                let mut renumbered = renumbered.to_vec();
                if let Some(earlier) = shared.plan.take() {
                    for name in earlier.renumbered {
                        if !renumbered.contains(&name) {
                            renumbered.push(name);
                        }
                    }
                }
                shared.plan = Some(Plan {
                    system: system.cloned(),
                    wanted: wanted.to_vec(),
                    available: available.to_vec(),
                    renumbered,
                });
            }
            shared.active = active;
            self.shared.wake.notify_all();
            std::mem::take(&mut shared.notices)
        };
        if active {
            self.start();
        }
        notices
    }

    /// What the user should hear about from the plans the thread carried out since the last
    /// call: a port that could not be opened, once.
    pub(crate) fn take_notices(&mut self) -> Vec<String> {
        std::mem::take(&mut lock(&self.shared.shared).notices)
    }

    /// Waits until the thread has carried out the last plan: the signal tests wait on.
    #[cfg(test)]
    pub(crate) fn settle(&self) {
        let mut shared = lock(&self.shared.shared);
        while shared.plan.is_some() || shared.carrying {
            shared = self.shared.wake.wait(shared).unwrap_or_else(PoisonError::into_inner);
        }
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
/// writes it to its port, with the lock released. While no port is wanted and nothing waits, it
/// sleeps until [`TrackOutputs::sync`] wants one again. Ends when the session's
/// [`TrackOutputs`] is dropped.
fn write_loop(gate: &Gate, stop: &AtomicBool) {
    let mut waiting: Vec<MidiOutMessage> = Vec::with_capacity(WAITING);
    let mut sending: Vec<(Arc<Port>, MidiOutMessage)> = Vec::with_capacity(WAITING);
    let mut guard = lock(&gate.shared);
    while !stop.load(Ordering::Relaxed) {
        if let Some(plan) = guard.plan.take() {
            guard = carry_out(gate, guard, plan);
            continue;
        }
        if !guard.active && waiting.is_empty() {
            // Nothing to send to: dropped messages of a queue no port reads cannot pile up.
            if let Some(receiver) = guard.receiver.as_mut() {
                while receiver.pop().is_some() {}
            }
            guard = gate.wake.wait(guard).unwrap_or_else(PoisonError::into_inner);
            continue;
        }
        if let Some(receiver) = guard.receiver.as_mut() {
            while let Some(message) = receiver.pop() {
                take(&mut waiting, message);
            }
        }
        let now = live_now();
        due(&mut waiting, now, |message| {
            if let Some(port) = guard.ports.get(&message.port) {
                sending.push((Arc::clone(port), *message));
            }
        });
        // The earliest message still waiting says how long to sleep, at most a tick.
        let next = waiting.first().map_or(TICK, |m| Duration::from_micros(m.time.saturating_sub(now)).min(TICK));
        drop(guard);
        for (port, message) in sending.drain(..) {
            if let Err(e) = port.send(message.data()) {
                suhina_plugins::trace!("track midi out {}: {e}", port.name);
            }
        }
        guard = lock(&gate.shared);
        if guard.active || !waiting.is_empty() {
            guard = gate.wake.wait_timeout(guard, next).map_or_else(|e| e.into_inner().0, |(g, _)| g);
        }
    }
}

/// Carries out `plan` on the writing thread: closes the ports it no longer wants (each with an
/// all-notes-off first) and opens the missing ones, with the lock released, then tells whoever
/// waits for it (`TrackOutputs::settle` in tests).
fn carry_out<'a>(gate: &'a Gate, mut guard: MutexGuard<'a, Shared>, plan: Plan) -> MutexGuard<'a, Shared> {
    let Plan { system, wanted, available, renumbered } = plan;
    let gone: Vec<u64> = guard
        .ports
        .iter()
        .filter(|(_, p)| !wanted.contains(&p.name) || !available.contains(&p.name) || renumbered.contains(&p.name))
        .map(|(id, _)| *id)
        .collect();
    let gone: Vec<Arc<Port>> = gone.iter().filter_map(|id| guard.ports.remove(id)).collect();
    let missing: Vec<String> =
        wanted.iter().filter(|n| available.contains(n) && !guard.ports.contains_key(&port_id(n))).cloned().collect();
    let mut failed = guard.failed.clone();
    guard.carrying = true;
    drop(guard);
    for port in gone {
        all_notes_off(&port);
    }
    let mut opened = Vec::new();
    let mut notices = Vec::new();
    if let Some(system) = system {
        for name in missing {
            match system.open_output(&name) {
                Ok(out) => {
                    failed.retain(|f| *f != name);
                    opened.push(Arc::new(Port { name, out: Mutex::new(out) }));
                }
                Err(e) if !failed.contains(&name) => {
                    notices.push(format!("MIDI output {name} could not be opened: {e}"));
                    failed.push(name);
                }
                Err(_) => {}
            }
        }
    }
    let mut guard = lock(&gate.shared);
    for port in opened {
        guard.ports.insert(port_id(&port.name), port);
    }
    guard.failed = failed;
    guard.notices.extend(notices);
    guard.carrying = false;
    gate.wake.notify_all();
    guard
}

/// Adds `message` to `waiting`, or drops it when [`WAITING`] messages wait already: a message
/// is never sent before its time.
pub(crate) fn take(waiting: &mut Vec<MidiOutMessage>, message: MidiOutMessage) {
    if waiting.len() < WAITING {
        waiting.push(message);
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
        callers: Callers,
    }

    struct FakeOut {
        name: String,
        written: Written,
        callers: Callers,
    }

    /// The threads that called the fake driver.
    type Callers = Arc<Mutex<Vec<std::thread::ThreadId>>>;

    impl MidiOut for FakeOut {
        fn send(&self, bytes: &[u8]) -> Result<(), String> {
            self.callers.lock().unwrap().push(std::thread::current().id());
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
            self.callers.lock().unwrap().push(std::thread::current().id());
            Ok(Box::new(FakeOut {
                name: name.into(),
                written: Arc::clone(&self.written),
                callers: Arc::clone(&self.callers),
            }))
        }
    }

    #[test]
    fn the_ports_tracks_send_to_are_opened_and_closed_with_all_notes_off() {
        let fake = Fake::default();
        let written = Arc::clone(&fake.written);
        let callers = Arc::clone(&fake.callers);
        let system: Arc<dyn MidiSystem> = Arc::new(fake);
        let mut outputs = TrackOutputs::default();
        let available = vec!["Synth".to_string(), "Other".to_string()];
        // A session where no track sends to a port starts no thread.
        let mut renderer = suhina_engine::Renderer::stopped(
            &suhina_model::Project::default(),
            &suhina_engine::AudioPool::new(),
            48_000,
            crate::devices(),
        )
        .unwrap();
        outputs.connect(renderer.midi_out_receiver());
        let sync = |outputs: &mut TrackOutputs, wanted: &[&str], available: &[String], renumbered: &[&str]| {
            let owned = |names: &[&str]| names.iter().map(|n| (*n).to_string()).collect::<Vec<_>>();
            outputs.sync(Some(&system), &owned(wanted), available, &owned(renumbered));
            outputs.settle();
        };
        sync(&mut outputs, &[], &available, &[]);
        assert!(!outputs.is_started());
        // A port that is not there is not opened, and one plugged in later is.
        sync(&mut outputs, &["Gone"], &available, &[]);
        assert!(!outputs.is_open("Gone"));
        sync(&mut outputs, &["Synth"], &available, &[]);
        assert!(outputs.is_open("Synth") && !outputs.is_open("Other"));
        // No track sends to it any more: closed, every channel told all notes off.
        sync(&mut outputs, &[], &available, &[]);
        assert!(!outputs.is_open("Synth"));
        let offs: Vec<_> = written.lock().unwrap().clone();
        assert_eq!(offs.len(), 16);
        assert!(offs.iter().all(|(port, bytes)| port == "Synth" && bytes[1] == 123));
        // Unplugged, then back: closed, then opened again.
        sync(&mut outputs, &["Synth"], &available, &[]);
        sync(&mut outputs, &["Synth"], &[], &[]);
        assert!(!outputs.is_open("Synth"));
        sync(&mut outputs, &["Synth"], &available, &["Synth"]);
        assert!(outputs.is_open("Synth"));
        // The driver was opened and written only by the writing thread, never by the one that
        // syncs: that one cannot wait for a port the thread is blocked writing to.
        let callers = callers.lock().unwrap().clone();
        assert!(!callers.is_empty());
        assert!(callers.iter().all(|id| *id != std::thread::current().id()), "the syncing thread called the driver");
    }

    #[test]
    fn a_full_backlog_drops_the_newest_and_sends_nothing_early() {
        let mut waiting: Vec<MidiOutMessage> = (0..WAITING as u64).map(|t| message(1_000 + t, 1)).collect();
        take(&mut waiting, message(5, 2));
        assert_eq!(waiting.len(), WAITING);
        let mut sent = Vec::new();
        due(&mut waiting, 999, |m| sent.push(m.time));
        assert!(sent.is_empty(), "{sent:?}");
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
