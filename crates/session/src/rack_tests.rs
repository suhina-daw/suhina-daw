// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

/// A listing timestamp far enough ahead that synthetic fixtures with no control half stay fresh
/// regardless of scheduler delay; listing expiry is tested separately.
fn fresh_listing() -> Instant {
    Instant::now() + Duration::from_secs(86_400)
}

/// Simulates the host read a pending fresh mapping request starts on a synthetic instance with
/// no control half, so a following `list_done` is that request's reply.
fn start_mapping_read(instance: &mut Instance) {
    let request = instance.mapping_listing.expect("a pending mapping listing request");
    assert!(!instance.listing, "no other listing is under way");
    instance.listing = true;
    instance.listing_mapping = Some(request.token);
    instance.list_tried = Some(Instant::now());
}

#[test]
fn a_hung_plug_in_is_given_up_on_only_after_the_grace() {
    let start = Instant::now();
    let mut since = None;
    assert!(still_in_grace(&mut since, 7, start), "the first hung look starts the grace");
    assert_eq!(since, Some((start, 7)));
    assert!(still_in_grace(&mut since, 7, start + HUNG_GRACE - Duration::from_millis(1)));
    assert!(!still_in_grace(&mut since, 7, start + HUNG_GRACE), "hung for the whole grace");
    // Running again clears it (the health check sets None), and a new hang starts afresh.
    since = None;
    assert!(still_in_grace(&mut since, 7, start + HUNG_GRACE * 2));
}

/// A host that answers between two looks at its health and stalls again before the second is
/// hung at both, but was not hung all the while: its count of answers tells, and the second hang
/// gets a whole grace of its own.
#[test]
fn a_plug_in_that_answered_between_two_hung_looks_gets_a_new_grace() {
    let start = Instant::now();
    let mut since = None;
    assert!(still_in_grace(&mut since, 7, start));
    let look = start + HUNG_GRACE - Duration::from_millis(100);
    assert!(still_in_grace(&mut since, 9, look), "it answered two blocks since the first look");
    assert_eq!(since, Some((look, 9)), "the grace starts again from this look");
    assert!(still_in_grace(&mut since, 9, start + HUNG_GRACE), "the first hang's grace no longer counts");
    assert!(!still_in_grace(&mut since, 9, look + HUNG_GRACE), "the second hang lasted a whole grace");
}

/// A restart puts the plug-in in a fresh host process: a hang of the old one, and the grace it
/// was being given, are not the new one's, nor is an audio half still waiting for the engine.
#[test]
fn a_restart_leaves_the_old_process_s_hang_behind() {
    let mut instance = Instance::new(PluginStatus::Running, None, 1);
    instance.hung_since = Some((Instant::now(), 7));
    instance.unsent = Some(Box::new(Half(Arc::new(std::sync::atomic::AtomicBool::new(false)))));
    instance.restarted(2);
    assert_eq!(instance.generation, 2);
    assert_eq!(instance.status, PluginStatus::Loading);
    assert!(instance.hung_since.is_none(), "the new process gets a grace of its own");
    assert!(instance.unsent.is_none());
}

#[test]
fn declining_a_restart_keeps_the_cached_state_for_the_next_attempt() {
    let mut rack = Rack::default();
    let mut instance = Instance::new(PluginStatus::Loading, None, 1);
    instance.last_state = Some(SavedState::from(vec![1]));
    rack.instances.insert(7, instance);
    let latest = SavedState { data: vec![2], controller: Some(vec![3]) };
    rack.sender
        .send(Started {
            key: 7,
            generation: 1,
            result: Err(PluginError::LaunchCanceled.to_string()),
            first_state: Some(latest.clone()),
            listed: None,
        })
        .unwrap();
    rack.receive(&mut Vec::new());
    assert_eq!(rack.known_states().get(&7), Some(&latest));
    rack.restart(7).unwrap();
    assert_eq!(rack.kept.get(&7), Some(&latest));
    assert!(!rack.rebinding.contains(&7));
}

#[test]
fn forgetting_a_faust_spec_leaves_other_instances_alone() {
    let mut rack = Rack::default();
    let mut old = Instance::new(PluginStatus::Loading, None, 1);
    old.spec = "faust:/old.dsp".into();
    let mut other = Instance::new(PluginStatus::Loading, None, 1);
    other.spec = "faust:/other.dsp".into();
    rack.instances.insert(1, old);
    rack.instances.insert(2, other);
    rack.forget_spec("faust:/old.dsp");
    assert!(!rack.instances.contains_key(&1), "the collected source's instance is let go");
    assert!(rack.instances.contains_key(&2), "another source keeps running");
}

#[test]
fn an_editor_s_title_is_its_track_and_the_plug_in_unless_the_track_says_it() {
    assert_eq!(editor_title("2 Serum 2", "Serum 2"), "2 Serum 2");
    assert_eq!(editor_title("2 Bass", "Serum 2"), "2 Bass – Serum 2");
    assert_eq!(editor_title("Main", "Limiter"), "Main – Limiter");
    assert_eq!(editor_title("", "Serum 2"), "Serum 2");
}

#[test]
fn retiring_a_superseded_start_does_not_wait_for_its_unload() {
    struct ReportDrop(std::sync::mpsc::Sender<std::thread::ThreadId>);
    impl Drop for ReportDrop {
        fn drop(&mut self) {
            let _ = self.0.send(std::thread::current().id());
        }
    }
    let (report, received) = std::sync::mpsc::channel();
    let caller = std::thread::current().id();
    retire_started(ReportDrop(report));
    assert_ne!(received.recv().unwrap(), caller, "unloading belongs to the retirement thread");
}

/// A pending read whose instance was detached while the host held its control.
fn detached_gather() -> Rack {
    Rack {
        state_gather: Some(StateGather {
            out: vec![1],
            deferred: Vec::new(),
            back: Default::default(),
            states: Default::default(),
            fallback: [(1, SavedState::from(vec![1]))].into(),
            names: [(1, "Test instrument".to_string())].into(),
        }),
        ..Rack::default()
    }
}

#[test]
fn export_gather_consumes_a_detached_reply_without_using_the_cached_state() {
    let mut rack = detached_gather();
    let fresh = SavedState::from(vec![2]);
    rack.returned_sender
        .send(Returned { key: 1, generation: 0, control: None, done: Done::Saved(Some(fresh.clone())) })
        .unwrap();
    assert!(rack.gather_states(Instant::now() + SAVE_WAIT));
    assert_eq!(rack.known_states().get(&1), Some(&fresh));
    assert!(rack.notices.is_empty());
}

#[test]
fn export_gather_names_a_failed_read_before_using_its_fallback() {
    let mut rack = detached_gather();
    rack.returned_sender.send(Returned { key: 1, generation: 0, control: None, done: Done::Saved(None) }).unwrap();
    // A normal frame may receive the reply before the export pumps its gather.
    rack.take_returned(&mut Vec::new());
    assert!(rack.gather_states(Instant::now() + SAVE_WAIT));
    assert_eq!(rack.known_states().get(&1), Some(&SavedState::from(vec![1])));
    assert!(rack.notices.iter().any(|n| n.contains("Test instrument") && n.contains("failed")), "{:?}", rack.notices);
}

#[test]
fn a_backup_keeps_the_last_completed_state_while_a_worker_has_the_control_half() {
    let mut rack = Rack::default();
    let mut instance = Instance::new(PluginStatus::Running, None, 0);
    let state = SavedState::from(vec![3, 2, 1]);
    instance.last_state = Some(state.clone());
    rack.instances.insert(1, instance);
    assert_eq!(rack.known_states().get(&1), Some(&state));
}

/// An ARA render reads its editor's edit on the rack's own thread: while the control half is out
/// for other work, the window thread is told to ask again rather than wait for the host, whose
/// embedded editor may be waiting for the window thread.
#[test]
fn reading_an_ara_editor_whose_control_is_out_never_waits() {
    let mut rack = Rack::default();
    rack.instances.insert(1, Instance::new(PluginStatus::Running, None, 0));
    assert!(matches!(rack.read_capture(1), Ok(None)), "asked again on a later frame");
}

#[test]
fn reading_an_ara_editor_that_does_not_run_says_why() {
    let mut rack = Rack::default();
    assert!(rack.read_capture(7).is_err(), "no such plug-in");
    rack.instances.insert(1, Instance::new(PluginStatus::Loading, None, 0));
    let Err(e) = rack.read_capture(1) else { panic!("a starting plug-in has no edit to give") };
    assert!(e.message.contains("still starting"), "{}", e.message);
    rack.instances.insert(2, Instance::new(PluginStatus::Crashed("gone".into()), None, 0));
    let Err(e) = rack.read_capture(2) else { panic!("a crashed plug-in has no edit to give") };
    assert!(e.message.contains("crashed"), "{}", e.message);
}

#[test]
fn polling_a_busy_host_returns_without_waiting_and_finishes_at_the_deadline() {
    let mut rack = Rack::default();
    rack.instances.insert(1, Instance::new(PluginStatus::Running, None, 0));
    // With the deadline an hour away, a poll that waited for the host would not come back.
    rack.edit_check = Some((Instant::now() + Duration::from_secs(3600), 2));
    assert!(!rack.poll_edits());
    rack.edit_check = Some((Instant::now(), 2));
    assert!(rack.poll_edits());
    assert!(rack.edit_check.is_none());
    assert!(!rack.poll_edits(), "the next quit starts a fresh check");
}

/// A check paused past its deadline and then restarted is dropped: the next poll begins a fresh
/// one, both reads and a new deadline, rather than ending at once on the states read before the
/// pause.
#[test]
fn a_restarted_check_is_dropped_for_a_fresh_one() {
    let mut rack = Rack::default();
    rack.instances.insert(1, Instance::new(PluginStatus::Running, None, 0));
    // Begun, one read done, then paused until its deadline passed: polled now, it would end.
    rack.edit_check = Some((Instant::now(), 1));
    rack.restart_edit_check();
    assert!(rack.edit_check.is_none(), "the next poll starts a check of its own");
}

#[test]
fn checking_a_busy_host_has_one_shared_deadline() {
    let mut rack = Rack::default();
    // The control half is on a worker that never returns. This must not cost a wait
    // per read, per plug-in, or per host when the window is leaving the project.
    for key in 1..=8 {
        rack.instances.insert(key, Instance::new(PluginStatus::Running, None, 0));
    }
    let check = Some((Instant::now() + Duration::from_secs(3600), 2));
    rack.edit_check = check;
    for _ in 0..8 {
        assert!(!rack.poll_edits());
        assert_eq!(rack.edit_check, check, "a busy host starts no second wait or round");
    }
    rack.edit_check = None;
    // Past that one deadline it ends, with every host still busy.
    rack.check_edits();
    assert!(rack.edit_check.is_none());
}

#[test]
fn progress_counts_each_state() {
    let mut rack = Rack::default();
    let instance =
        |status: PluginStatus, name: &str| Instance::new(status, Some((name.to_string(), "V".into(), "same")), 0);
    rack.instances.insert(1, instance(PluginStatus::Running, "A"));
    rack.instances.insert(2, instance(PluginStatus::Loading, "C"));
    rack.instances.insert(3, instance(PluginStatus::Loading, "B"));
    rack.instances.insert(4, instance(PluginStatus::Missing, "D"));
    rack.instances.insert(5, instance(PluginStatus::Failed("no".into()), "E"));
    assert_eq!(
        rack.progress(),
        PluginProgress {
            total: 4,
            ready: 1,
            loading: vec!["B".into(), "C".into()],
            missing: 1,
            failed: vec!["E".into()]
        }
    );
    // A new catalog looks for the missing and failed ones again.
    rack.set_env(std::sync::Arc::new(PluginEnv::new(Catalog::new(), PathBuf::from("host"))));
    rack.set_env(std::sync::Arc::new(PluginEnv::new(Catalog::new(), PathBuf::from("host"))));
    assert_eq!(rack.progress().missing, 0);
    assert!(rack.progress().failed.is_empty());
    assert_eq!(rack.progress().total, 3);
}

/// A stand-in for a started plug-in's audio half that says when it is let go.
struct Half(Arc<std::sync::atomic::AtomicBool>);

impl Drop for Half {
    fn drop(&mut self) {
        self.0.store(true, std::sync::atomic::Ordering::SeqCst);
    }
}

impl suhina_engine::PluginProcessor for Half {
    fn process(&mut self, _: &mut [f32], _: &[(usize, suhina_device_api::NoteEvent)], _: Duration) -> bool {
        true
    }
}

/// A rack whose plug-in device 1 runs with its audio half still waiting for the engine's queue
/// (#1831), and whether that half was let go.
fn waiting_half() -> (Rack, Arc<std::sync::atomic::AtomicBool>) {
    let let_go = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let mut instance = Instance::new(PluginStatus::Running, None, 0);
    instance.unsent = Some(Box::new(Half(Arc::clone(&let_go))));
    let mut rack = Rack::default();
    rack.instances.insert(1, instance);
    (rack, let_go)
}

/// A player whose renderer renders nothing, kept beside it so the queues between them stay open.
fn idle_player() -> (Player, suhina_engine::Renderer) {
    let mut renderer =
        suhina_engine::Renderer::stopped(&Project::default(), &AudioPool::new(), 44_100, crate::devices()).unwrap();
    (Player::new(renderer.controller(), None), renderer)
}

fn was_let_go(half: &std::sync::atomic::AtomicBool) -> bool {
    half.load(std::sync::atomic::Ordering::SeqCst)
}

#[test]
fn a_waiting_audio_half_goes_to_the_engine_when_its_queue_has_room() {
    let (mut rack, let_go) = waiting_half();
    let (mut player, _renderer) = idle_player();
    rack.send_waiting(&mut player);
    assert!(rack.instances[&1].unsent.is_none(), "the engine's queue took it");
    assert!(!was_let_go(&let_go));
    assert_eq!(rack.instances[&1].status, PluginStatus::Running);
}

#[test]
fn a_waiting_audio_half_is_let_go_when_its_plug_in_no_longer_plays() {
    // Its track rests (a frozen track plays its file): the processor goes, so the plug-in can stop.
    let (mut rack, let_go) = waiting_half();
    let (mut player, _renderer) = idle_player();
    rack.instances.get_mut(&1).unwrap().leaving = true;
    rack.send_waiting(&mut player);
    assert!(rack.instances[&1].unsent.is_none() && was_let_go(&let_go));

    // It crashed while it waited: a restart brings a new one.
    let (mut rack, let_go) = waiting_half();
    rack.instances.get_mut(&1).unwrap().status = PluginStatus::Crashed("it stopped answering".into());
    rack.send_waiting(&mut player);
    assert!(rack.instances[&1].unsent.is_none() && was_let_go(&let_go));
}

/// A retained renderer's processors are set to a new sample rate; one still waiting here is
/// not among them, so its plug-in starts again at the new rate rather than playing at the old.
#[test]
fn a_waiting_audio_half_does_not_outlive_a_change_of_sample_rate() {
    let (mut rack, let_go) = waiting_half();
    rack.instances.insert(2, Instance::new(PluginStatus::Running, None, 0));
    rack.retain_at_rate(rack.sample_rate);
    assert!(rack.instances.contains_key(&1), "the same rate keeps it");
    rack.retain_at_rate(rack.sample_rate + 4_000);
    assert!(!rack.instances.contains_key(&1) && was_let_go(&let_go));
    assert!(rack.instances.contains_key(&2), "one already in the engine stays");
    // Its control half is lent out here (a state read, an editor): it is stopped when it comes
    // back, and the start at the new rate waits for the state that stop reads.
    assert!(rack.rebinding.contains(&1), "its next start waits for its last state");
    let state = SavedState::from(vec![4, 2]);
    rack.returned_sender
        .send(Returned { key: 1, generation: 0, control: None, done: Done::Stopped(Some(state.clone())) })
        .unwrap();
    rack.take_returned(&mut Vec::new());
    assert!(!rack.rebinding.contains(&1), "its state is back: it may start again");
    assert_eq!(rack.kept.get(&1), Some(&state), "and starts with that state");
}

/// An instance taken out to start again with its last state (a change of sample rate, a
/// clip host loaded again with new clips) waits for that state also while its control half is
/// lent out, and its open editor opens again with it.
#[test]
fn a_plug_in_restarted_with_its_state_waits_for_a_lent_control_half() {
    let mut rack = Rack::default();
    let mut instance = Instance::new(PluginStatus::Running, None, 0);
    instance.editor_open = true;
    rack.instances.insert(1, instance);
    rack.restart_with_state(1);
    assert!(!rack.instances.contains_key(&1));
    assert!(rack.rebinding.contains(&1), "no start before the lent control half's state is back");
    assert!(rack.reopen_after_rebind.contains(&1), "its editor opens again");
    rack.restart_with_state(1);
    assert!(rack.rebinding.contains(&1), "taking out one already out changes nothing");
    // One that failed to start has no control half anywhere: no state comes for it to wait for.
    rack.instances.insert(2, Instance::new(PluginStatus::Failed("no host".into()), None, 0));
    rack.restart_with_state(2);
    assert!(!rack.instances.contains_key(&2) && !rack.rebinding.contains(&2));
}

/// Replacing the catalog environment marks the ARA plug-in menu cache stale; the same
/// environment does not.
#[test]
fn replacing_the_catalog_environment_advances_the_ara_plugins_revision() {
    let mut rack = Rack::default();
    let start = rack.ara_plugins_revision();
    let env = std::sync::Arc::new(PluginEnv::new(Catalog::new(), PathBuf::from("host")));
    rack.set_env(env.clone());
    let after = rack.ara_plugins_revision();
    assert_ne!(after, start);
    rack.set_env(env);
    assert_eq!(rack.ara_plugins_revision(), after);
}

/// A save during a restart reads the last state the removed instance had; the stop worker's
/// newer answer replaces it when it comes.
#[test]
fn restarting_keeps_the_last_read_state_until_the_stop_answers() {
    let mut rack = Rack::default();
    let mut instance = Instance::new(PluginStatus::Running, None, 0);
    let before = SavedState::from(vec![1, 2]);
    instance.last_state = Some(before.clone());
    rack.instances.insert(1, instance);
    rack.restart_with_state(1);
    assert_eq!(rack.known_states().get(&1), Some(&before));
    let after = SavedState::from(vec![3, 4]);
    rack.returned_sender
        .send(Returned { key: 1, generation: 0, control: None, done: Done::Stopped(Some(after.clone())) })
        .unwrap();
    rack.take_returned(&mut Vec::new());
    assert_eq!(rack.kept.get(&1), Some(&after), "the stop's newer state wins");
}

#[test]
fn a_failed_listing_is_tried_again_as_seldom_as_a_good_one() {
    let now = Instant::now();
    let mut instance = Instance::new(PluginStatus::Running, Some(("A".into(), "V".into(), "same")), 0);
    assert!(instance.list_due(now), "never listed");
    instance.listing = true;
    assert!(!instance.list_due(now + LIST_EVERY * 3), "one is under way");
    // The plug-in did not answer: nothing is listed, and it is not asked again at once.
    instance.list_done(None, now, &Default::default());
    assert!(!instance.listing && instance.listed.is_none());
    assert!(!instance.list_due(now), "not on the next frame");
    assert!(!instance.list_due(now + LIST_EVERY - Duration::from_millis(1)));
    assert!(instance.list_due(now + LIST_EVERY));
    // An answer is kept and waits as long.
    let param = suhina_plugins::ParamInfo {
        id: 7,
        name: "Gain".into(),
        group: String::new(),
        min: 0.0,
        max: 1.0,
        default: 0.5,
        value: 0.5,
        text: String::new(),
        steps: 0,
        list: false,
        automatable: true,
        read_only: false,
        hidden: false,
    };
    let later = now + LIST_EVERY;
    instance.list_done(Some(vec![param]), later, &Default::default());
    assert_eq!(instance.ranges, Some(vec![(7, 0.0, 1.0)]));
    assert!(!instance.list_due(later) && instance.list_due(later + LIST_EVERY));
    // A failure afterwards keeps the list it had.
    instance.list_done(None, later + LIST_EVERY, &Default::default());
    assert!(instance.listed.is_some());
    // A plug-in that does not run is not asked.
    instance.status = PluginStatus::Loading;
    assert!(!instance.list_due(later + LIST_EVERY * 9));
}

/// Parameters of one plug-in that want texts wait in line and are asked in turn, so a second
/// automated parameter is asked even while the first keeps wanting new values; values named
/// meanwhile are not asked again (#1482).
#[test]
fn parameters_wanting_texts_are_asked_in_turn() {
    let mut instance = Instance::new(PluginStatus::Running, None, 0);
    instance.wait_texts(1, vec![0.1]);
    instance.wait_texts(2, vec![0.2]);
    assert_eq!(instance.next_texts(), Some((1, vec![0.1])));
    // The first wants more while it is asked: it waits behind the second.
    instance.wait_texts(1, vec![0.11]);
    instance.wait_texts(2, vec![0.2, 0.21]);
    assert_eq!(instance.next_texts(), Some((2, vec![0.2, 0.21])));
    assert_eq!(instance.next_texts(), Some((1, vec![0.11])));
    assert_eq!(instance.next_texts(), None);
    // A value named while it waited is left out, and one wanting nothing leaves the line.
    instance.wait_texts(3, vec![0.3, 0.31]);
    instance.wait_texts(4, vec![0.4]);
    instance.wait_texts(4, Vec::new());
    texts_of(&instance.texts).insert((3, 0.3f64.to_bits()), "30 %".into());
    assert_eq!(instance.next_texts(), Some((3, vec![0.31])));
    assert_eq!(instance.next_texts(), None);
}

/// While its plug-in runs, the next parameter waiting in line is sent once the request before
/// it is answered and a moment has passed, with no lane or panel asking again (the view that
/// wanted it was closed); one request at a time (#1482).
#[test]
fn the_next_waiting_parameter_is_sent_without_another_ask() {
    let mut instance = Instance::new(PluginStatus::Running, None, 0);
    instance.wait_texts(1, vec![0.1]);
    instance.wait_texts(2, vec![0.2]);
    let now = Instant::now();
    assert_eq!(instance.take_request(now), Some((1, vec![0.1])));
    instance.sent_texts(now);
    assert_eq!(instance.take_request(now + TEXTS_EVERY), None, "one request at a time");
    instance.texts_done(1, &[0.1], Some(vec!["10 %".into()]));
    assert_eq!(instance.take_request(now), None, "not again before a moment has passed");
    assert_eq!(instance.take_request(now + TEXTS_EVERY), Some((2, vec![0.2])), "the second, unasked");
    instance.sent_texts(now + TEXTS_EVERY);
    instance.texts_done(2, &[0.2], Some(vec!["20 %".into()]));
    assert_eq!(instance.take_request(now + TEXTS_EVERY * 2), None, "the line is empty");
    // A plug-in that does not run is not asked.
    instance.wait_texts(3, vec![0.3]);
    instance.status = PluginStatus::Loading;
    assert_eq!(instance.take_request(now + TEXTS_EVERY * 3), None);
}

/// Texts waiting in line keep the window drawing only while they can be sent; once their
/// plug-in stops running the line empties without anyone asking again, so a closed lane or panel
/// leaves nothing waiting (#1482).
#[test]
fn a_text_line_empties_without_another_ask() {
    let mut rack = Rack::default();
    let mut instance = Instance::new(PluginStatus::Running, None, 0);
    instance.wait_texts(1, vec![0.1]);
    instance.wait_texts(2, vec![0.2]);
    rack.instances.insert(7, instance);
    assert!(rack.texts_pending(), "waiting to be sent");
    // Asked again later than a moment from now (a request it did not answer): not drawn for.
    if let Some(instance) = rack.instances.get_mut(&7) {
        instance.texts_next = Some(Instant::now() + TEXTS_AGAIN);
    }
    assert!(!rack.texts_pending());
    // The plug-in stops: the line is dropped by the regular poll, with no lane asking again.
    if let Some(instance) = rack.instances.get_mut(&7) {
        instance.texts_next = None;
        instance.status = PluginStatus::Loading;
    }
    rack.pump_texts();
    assert!(rack.instances.get(&7).is_some_and(|i| i.texts_waiting.is_empty()));
    assert!(!rack.texts_pending());
}

/// The engine holds the lanes of a plug-in's switches and lists of choices only; a knob listed
/// with steps (a filter's cutoff in 1024 steps) moves along the line (#1482).
#[test]
fn only_switches_and_lists_hold_their_lanes_values() {
    let param = |id: u32, steps: u32, list: bool| suhina_plugins::ParamInfo {
        id,
        name: String::new(),
        group: String::new(),
        min: 0.0,
        max: 1.0,
        default: 0.0,
        value: 0.0,
        text: String::new(),
        steps,
        list,
        automatable: true,
        read_only: false,
        hidden: false,
    };
    let list = [param(1, 0, false), param(2, 1024, false), param(3, 1, false), param(4, 3, true), param(5, 3, false)];
    assert_eq!(&*steps(&list), [3, 4]);
    // The knobs listed with steps move in them: their step, for a rounded report to match.
    assert_eq!(step_sizes(&list), [(2, 1.0 / 1024.0), (5, 1.0 / 3.0)]);
    let mut instance = Instance::new(PluginStatus::Running, None, 0);
    instance.list_done(Some(list.to_vec()), Instant::now(), &Default::default());
    assert_eq!(instance.steps.as_deref(), Some(&[3, 4][..]));
}

#[test]
fn releases_of_a_block_not_sent_are_kept_for_the_next() {
    let events = [
        Event::note_on(1, 0, 60, 1.0),
        Event::note_off(2, 0, 61, 0.5),
        Event { frame: 3, note: -1, kind: EventKind::Controller { channel: 0, number: SUSTAIN, value: 0.0 } },
        Event { frame: 3, note: -1, kind: EventKind::Controller { channel: 0, number: 1, value: 0.3 } },
    ];
    let mut carried = Vec::with_capacity(2);
    carry_releases(&events, &mut carried);
    assert_eq!(carried, [events[1], events[2]]);
    // Never past the room made for them.
    carry_releases(&events, &mut carried);
    assert_eq!(carried.len(), 2);
}

#[test]
fn carried_parameter_values_leave_room_for_the_songs_place_and_wait_for_the_next_block() {
    // A full carry of parameter values: the block takes all but the song's places, and the
    // rest waits; the vectors never grow past what they were made with.
    let mut carried: Vec<Event> = (0..8).map(|id| Event::param(5, id, 0.5)).collect();
    carried.push(Event::note_off(3, 0, 60, 0.0));
    let (mut params, mut notes) = (Vec::with_capacity(8), Vec::with_capacity(8));
    take_carried(&mut carried, &mut params, &mut notes, SONG_EVENTS);
    assert_eq!(params.len(), 8 - SONG_EVENTS);
    assert!(params.iter().all(|e| e.frame == 0));
    assert_eq!(notes, [Event::note_off(0, 0, 60, 0.0)]);
    assert_eq!(carried.len(), SONG_EVENTS, "the rest is kept for the next block");
    for _ in 0..SONG_EVENTS {
        params.push(Event::tempo(120.0));
    }
    assert_eq!(params.capacity(), 8);
}

#[test]
fn parameter_values_of_a_block_not_sent_are_kept_the_latest_of_each() {
    let events =
        [Event::param(0, 3, 0.1), Event::note_on(1, 0, 60, 1.0), Event::param(5, 3, 0.2), Event::param(6, 4, 1.0)];
    let mut carried = Vec::with_capacity(4);
    carry_releases(&events, &mut carried);
    assert_eq!(carried, [Event::param(5, 3, 0.2), Event::param(6, 4, 1.0)]);
}

#[test]
fn a_bend_and_pressure_of_a_block_not_sent_are_kept_the_latest_of_each_channel() {
    let bend = |frame, channel, value| Event { frame, note: -1, kind: EventKind::PitchBend { channel, value } };
    let pressure = |frame, channel, value| Event { frame, note: -1, kind: EventKind::Pressure { channel, value } };
    // The wheel let go (back to 0) and the key's pressure released, in the block not sent.
    let events = [bend(0, 0, 0.8), pressure(1, 0, 0.6), bend(2, 1, -0.5), bend(3, 0, 0.0), pressure(4, 0, 0.0)];
    let mut carried = Vec::with_capacity(8);
    carry_releases(&events, &mut carried);
    assert_eq!(carried, [bend(3, 0, 0.0), pressure(4, 0, 0.0), bend(2, 1, -0.5)]);
}

#[test]
fn parameter_values_and_notes_merge_in_frame_order() {
    let params = [Event::param(0, 1, 0.5), Event::param(4, 1, 0.75)];
    let notes = [Event::note_on(0, 0, 60, 1.0), Event::note_off(2, 0, 60, 0.5), Event::note_on(4, 0, 62, 1.0)];
    let mut out = Vec::with_capacity(8);
    merge(&params, &notes, &mut out);
    assert_eq!(out, [params[0], notes[0], notes[1], params[1], notes[2]]);
    // Never past the room made for them.
    let mut short = Vec::with_capacity(2);
    merge(&params, &notes, &mut short);
    assert_eq!(short, [params[0], notes[0]]);
}

#[test]
fn notes_become_the_hosts_events() {
    let mut out = Vec::with_capacity(8);
    push_event(&mut out, 3, DeviceEvent::On { key: 60, velocity: 2.0 }, 0);
    push_event(&mut out, 4, DeviceEvent::Off { key: 200, velocity: 0.5 }, 0);
    push_event(&mut out, 5, DeviceEvent::PitchBend(-3.0), 0);
    push_event(&mut out, 6, DeviceEvent::Pressure(0.5), 0);
    push_event(&mut out, 7, DeviceEvent::AllNotesOff, 0);
    assert_eq!(
        out,
        [
            Event { frame: 3, note: -1, kind: EventKind::NoteOn { channel: 0, key: 60, velocity: 1.0 } },
            Event { frame: 5, note: -1, kind: EventKind::PitchBend { channel: 0, value: -1.0 } },
            Event { frame: 6, note: -1, kind: EventKind::Pressure { channel: 0, value: 0.5 } },
            Event { frame: 7, note: -1, kind: EventKind::Controller { channel: 0, number: 64, value: 0.0 } },
            Event { frame: 7, note: -1, kind: EventKind::Controller { channel: 0, number: 123, value: 0.0 } },
        ]
    );
    // Never more than the room made for them.
    let mut full = Vec::with_capacity(1);
    push_event(&mut full, 0, DeviceEvent::AllNotesOff, 0);
    assert_eq!(full.len(), 1);
}

#[test]
fn notes_keep_their_channel_for_the_host() {
    let mut out = Vec::with_capacity(8);
    push_event(&mut out, 1, DeviceEvent::On { key: 60, velocity: 0.5 }, 2);
    push_event(&mut out, 2, DeviceEvent::Controller { number: 1, value: 1.0 }, 2);
    push_event(&mut out, 3, DeviceEvent::Off { key: 60, velocity: 0.5 }, 20);
    assert_eq!(
        out,
        [
            Event { frame: 1, note: -1, kind: EventKind::NoteOn { channel: 2, key: 60, velocity: 0.5 } },
            Event { frame: 2, note: -1, kind: EventKind::Controller { channel: 2, number: 1, value: 1.0 } },
            // A channel past 16 is the last one.
            Event { frame: 3, note: -1, kind: EventKind::NoteOff { channel: 15, key: 60, velocity: 0.5 } },
        ]
    );
    // A channel event gives the channel of the one event right after it at its frame.
    let on = DeviceEvent::On { key: 60, velocity: 0.5 };
    let events = [(0, DeviceEvent::Channel(3)), (0, on), (1, on), (2, DeviceEvent::Channel(5)), (3, on)];
    let channels: Vec<_> = with_channels(&events).map(|(frame, _, channel)| (frame, channel)).collect();
    assert_eq!(channels, [(0, 3), (1, 0), (3, 0)]);
}

#[test]
fn instruments_are_told_by_their_features() {
    let plugin = |features: &[&str]| PluginInfo {
        path: PathBuf::from("x.vst3"),
        id: "x".into(),
        name: "X".into(),
        vendor: "V".into(),
        version: "1".into(),
        features: features.iter().map(|f| f.to_string()).collect(),
        replaces: Vec::new(),
        ara: false,
    };
    assert!(is_instrument(&plugin(&["Instrument|Synth"])));
    assert!(is_instrument(&plugin(&["instrument", "stereo"])));
    assert!(!is_instrument(&plugin(&["Fx|Reverb"])));
    assert!(!is_instrument(&plugin(&[])));
    assert_eq!(device_kind(&plugin(&[])), DeviceKind::Vst3 { id: "x".into() });
}

/// #1262: the plug-in's processing times, as its host measured them, give its longest and its
/// average; nothing timed reads as 0.
#[test]
fn block_counts_keep_the_longest_and_the_average_processing_time() {
    let counts = BlockCounts::default();
    assert_eq!((counts.longest_process_us(), counts.average_process_us()), (0, 0));
    for us in [400, 1_000, 31_000, 600] {
        counts.processed(us);
    }
    assert_eq!(counts.longest_process_us(), 31_000);
    assert_eq!(counts.average_process_us(), 8_250);
    // The round trip is kept apart.
    assert_eq!(counts.longest_us(), 0);
}

/// The trace's memory breakdown counts every state copy the rack holds, controller states too.
#[test]
fn state_bytes_counts_the_states_kept() {
    let mut rack = Rack::default();
    assert_eq!(rack.state_bytes(), (0, 0));
    rack.kept.insert(1, SavedState { data: vec![0; 300], controller: None });
    rack.kept.insert(2, SavedState { data: vec![0; 50], controller: Some(vec![0; 20]) });
    assert_eq!(rack.state_bytes(), (2, 370));
}

/// The trace's list of loaded plug-ins names a device's plug-in, how it was found and its
/// status; a device the rack has no instance for is not in it.
#[test]
fn a_device_s_plug_in_is_described_for_the_trace() {
    let mut rack = Rack::default();
    assert_eq!(rack.loaded(7), None);
    let found = Some(("Sampler 8".to_string(), "A vendor".to_string(), "newer-version"));
    let mut instance = Instance::new(PluginStatus::Loading, found, 1);
    instance.spec = "vst3:/plug-ins/Sampler 8.vst3#id".into();
    rack.instances.insert(7, instance);
    rack.instances.insert(8, Instance::new(PluginStatus::Missing, None, 2));
    let loaded = rack.loaded(7).unwrap();
    assert_eq!((loaded.name.as_str(), loaded.found, loaded.status), ("Sampler 8", "newer-version", "loading"));
    assert_eq!(loaded.spec, "vst3:/plug-ins/Sampler 8.vst3#id");
    assert_eq!(loaded.process, None, "it has no control half, so no process, while it starts");
    let missing = rack.loaded(8).unwrap();
    assert_eq!((missing.name.as_str(), missing.found, missing.status), ("", "", "missing"));
}

/// The imported lanes a plug-in standing in has not listed are held back until a listing has
/// them, compared again with each listing; a notice follows each change while it runs, and is
/// not given again for the same (#1810).
#[test]
fn imported_lanes_wait_until_a_listing_has_their_parameters() {
    let param = |id: u32, name: &str| suhina_plugins::ParamInfo {
        id,
        name: name.into(),
        group: String::new(),
        min: 0.0,
        max: 1.0,
        default: 0.0,
        value: 0.0,
        text: String::new(),
        steps: 0,
        list: false,
        automatable: true,
        read_only: false,
        hidden: false,
    };
    let lanes = ["0", "1"].map(suhina_model::AutomationLane::new);
    let mark = Some(lanes[0].fingerprint());
    let mut rack = Rack::default();
    let mut instance = Instance::new(PluginStatus::Running, Some(("Effect".into(), String::new(), "vst3")), 0);
    instance.imported = vec![(0, "Gain".into(), mark), (1, "Mix".into(), None)];
    rack.instances.insert(1, instance);
    // Listed nothing yet: every imported lane waits, and the notice names them once.
    let mut notices = Vec::new();
    let held = rack.held_map(|_| &lanes, &mut notices);
    assert_eq!(&held[&1][..], [(0, mark), (1, None)]);
    assert_eq!(notices.len(), 1, "{notices:?}");
    assert!(notices[0].contains("Gain, Mix"), "{notices:?}");
    let mut again = Vec::new();
    assert_eq!(rack.held_map(|_| &lanes, &mut again), held);
    assert!(again.is_empty(), "the same lanes are not named again: {again:?}");
    // A later listing has Gain under its id, not Mix: Gain's lane plays.
    let listed = vec![param(0, "Gain"), param(1, "Width")];
    rack.instances.get_mut(&1).unwrap().list_done(Some(listed), Instant::now(), &Default::default());
    let mut notices = Vec::new();
    let held = rack.held_map(|_| &lanes, &mut notices);
    assert_eq!(&held[&1][..], [(1, None)]);
    assert!(notices.len() == 1 && notices[0].contains("Mix") && !notices[0].contains("Gain"), "{notices:?}");
    // One that has both: nothing waits, and nothing is said.
    rack.instances.get_mut(&1).unwrap().list_done(
        Some(vec![param(0, "Gain"), param(1, "Mix")]),
        Instant::now(),
        &Default::default(),
    );
    let mut notices = Vec::new();
    assert!(rack.held_map(|_| &lanes, &mut notices).is_empty());
    assert!(notices.is_empty(), "{notices:?}");
    // A list a command asked for ([`Rack::params`]) is recorded the same way: its lanes wait until
    // it has arrived, then play (#1810).
    rack.instances.get_mut(&1).unwrap().restarted(1);
    rack.instances.get_mut(&1).unwrap().status = PluginStatus::Running;
    let mut notices = Vec::new();
    assert_eq!(&rack.held_map(|_| &lanes, &mut notices)[&1][..], [(0, mark), (1, None)]);
    rack.instances.get_mut(&1).unwrap().keep_list(
        vec![param(0, "Gain"), param(1, "Mix")],
        Instant::now(),
        &Default::default(),
    );
    let mut notices = Vec::new();
    assert!(rack.held_map(|_| &lanes, &mut notices).is_empty(), "the command's list released them");
    assert!(notices.is_empty(), "{notices:?}");
}

/// A new engine gets the held lanes and the stepped parameters the rack already told the one
/// before, and a graph the engine had no room for is sent again with the next sync (#1810).
#[test]
fn a_new_player_is_told_what_the_one_before_it_knew() {
    let mut project = Project::default();
    let mut channel = suhina_model::Channel::new(suhina_model::ChannelId(1), "C");
    channel.devices.push(Device::new("Gain", suhina_model::DeviceKind::Vst2 { id: 1, inputs: None }));
    project.channels.push(channel);
    let key = plugin_devices(&project)[0].key;
    let mut rack = Rack::default();
    rack.set_env(Arc::new(PluginEnv::new(Catalog::default(), PathBuf::from("no-such-host"))));
    rack.sample_rate = 44_100;
    let mut instance = Instance::new(PluginStatus::Failed("test".into()), None, 0);
    instance.imported = vec![(0, "Gain".into(), None)];
    instance.steps = Some(Arc::from(vec![2u32]));
    let info: Arc<[suhina_engine::PluginParamInfo]> =
        Arc::from([suhina_engine::PluginParamInfo { id: 3, min: 0.0, max: 1.0, default: 0.5, value: 0.5 }]);
    instance.param_info = Some(Arc::clone(&info));
    rack.instances.insert(key, instance);
    for _ in 0..2 {
        let (mut player, _renderer) = idle_player();
        rack.sync(&project, &AudioPool::new(), Some(&mut player));
        assert_eq!(&player.plugin_held()[&key][..], [(0, None)]);
        assert_eq!(&player.plugin_steps()[&key][..], [2]);
        assert_eq!(&player.plugin_params()[&key][..], &info[..]);
    }
    // Its renderer takes nothing, so its queue of graphs fills up.
    let (mut player, mut renderer) = idle_player();
    while player.update(&project).is_ok() {}
    let notices = rack.sync(&project, &AudioPool::new(), Some(&mut player));
    assert!(rack.graph_due && notices.is_empty(), "{notices:?}");
    renderer.process(&mut [0.0; 128]);
    rack.sync(&project, &AudioPool::new(), Some(&mut player));
    assert!(!rack.graph_due, "sent once there is room");
}

/// A failed graph update (not the engine merely being busy) keeps a waiting audio half here
/// until a graph for the project is built, not sends it into the stale graph on the next sync.
#[test]
fn a_failed_graph_update_keeps_a_waiting_audio_half_until_a_graph_is_built() {
    let mut project = Project::default();
    let mut channel = suhina_model::Channel::new(suhina_model::ChannelId(1), "C");
    channel.devices.push(Device::new("Gain", suhina_model::DeviceKind::Vst2 { id: 1, inputs: None }));
    project.channels.push(channel);
    let key = plugin_devices(&project)[0].key;
    let mut rack = Rack::default();
    rack.set_env(Arc::new(PluginEnv::new(Catalog::default(), PathBuf::from("no-such-host"))));
    rack.sample_rate = 44_100;
    let let_go = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let mut instance = Instance::new(PluginStatus::Running, None, 0);
    instance.steps = Some(Arc::from(vec![2u32]));
    instance.unsent = Some(Box::new(Half(Arc::clone(&let_go))));
    rack.instances.insert(key, instance);
    let (mut player, _renderer) = idle_player();
    let mut broken = project.clone();
    broken.transport.tempo_bpm = 0.0;
    let notices = rack.sync(&broken, &AudioPool::new(), Some(&mut player));
    assert!(notices.iter().any(|notice| notice.contains("plug-ins:")), "{notices:?}");
    assert!(rack.graph_stale);
    assert!(rack.instances[&key].unsent.is_some(), "it waits for a graph that can be built");
    let notices = rack.sync(&broken, &AudioPool::new(), Some(&mut player));
    assert!(notices.is_empty(), "{notices:?}");
    assert!(rack.instances[&key].unsent.is_some(), "another sync alone does not release it");
    rack.graph_updated();
    rack.sync(&project, &AudioPool::new(), Some(&mut player));
    assert!(rack.instances[&key].unsent.is_none(), "a current graph lets it through");
    assert!(!was_let_go(&let_go));
}

/// Changing the output sample rate while suspended rebuilds the parked graph from the carried
/// maps; imported marks renewed by a suspended edit are refreshed into the player before it
/// resumes, so the held lane stays held at the new rate (#1810).
#[test]
fn a_suspended_edit_resumed_at_another_rate_carries_its_renewed_held_mark() {
    use suhina_model::{AutomationLane, AutomationPoint, Channel, ChannelId, DeviceKind, Extension};

    let old_lane = AutomationLane {
        param: "0".into(),
        points: vec![AutomationPoint::new(0.0, 0.0), AutomationPoint::new(4.0, 0.0)].into(),
        enabled: true,
    };
    let old_mark = old_lane.fingerprint();
    let mut new_lane = old_lane.clone();
    new_lane.points[1].beat = 8.0;
    let new_mark = new_lane.fingerprint();
    let mut device = Device::new("Gain", DeviceKind::Vst2 { id: 1, inputs: None });
    device.automation = vec![new_lane];
    device.extensions.0.push(Extension {
        format: "als".into(),
        key: "ParameterIds".into(),
        data: format!("0\tVolume\t{new_mark:016x}\n").into_bytes(),
    });
    let mut project = Project::default();
    let mut channel = Channel::new(ChannelId(1), "C");
    channel.devices.push(device);
    project.channels.push(channel);
    let mut session = crate::Session::new(project);
    let key = plugin_devices(session.project())[0].key;
    let mut instance = Instance::new(PluginStatus::Running, None, 0);
    instance.imported = vec![(0, "Volume".into(), Some(old_mark))];
    instance.imported_from = Some(format!("0\tVolume\t{old_mark:016x}\n").into_bytes());
    session.plugins.instances.insert(key, instance);
    let mut suspended =
        Player::prepare(session.project(), &AudioPool::new(), &suhina_engine::DeviceAssets::default(), 44_100).unwrap();
    let mut old_held = suhina_engine::PluginHeld::new();
    old_held.insert(key, Arc::from(vec![(0u32, Some(old_mark))]));
    suspended.set_plugin_held(old_held);
    session.sync.suspended = Some(suspended);

    struct Keep(Option<Box<suhina_engine::Renderer>>);
    impl crate::OutputHandle for Keep {
        fn exchange_renderer(
            &mut self,
            _next: Box<suhina_engine::Renderer>,
        ) -> Result<Box<suhina_engine::Renderer>, String> {
            self.0.take().ok_or_else(|| "already replaced".into())
        }
        fn close(self: Box<Self>) -> Option<(u32, Plugins)> {
            None
        }
    }
    let mut idle_renderer =
        suhina_engine::Renderer::stopped(&Project::default(), &AudioPool::new(), 48_000, crate::devices()).unwrap();
    let controller = idle_renderer.controller();
    let retired =
        suhina_engine::Renderer::stopped(&Project::default(), &AudioPool::new(), 44_100, crate::devices()).unwrap();
    let mut idle = Player::new(controller, Some(Box::new(Keep(Some(Box::new(retired))))));
    session.resume_output(&mut idle, 0.0).unwrap();
    let held = session.player().unwrap().plugin_held();
    assert_eq!(&held[&key][..], [(0, Some(new_mark))]);
}

/// A project saved by an import without a limit on a plug-in's lanes, whose parameters have no
/// marks: up to the limit each lane is checked by itself, past it they all wait (#1810).
#[test]
fn more_imported_lanes_than_are_checked_all_wait() {
    let most = suhina_plugins::protocol::MAX_PARAMS as u32;
    let reopened = |count: u32| {
        let mut device = Device::new("Effect", suhina_model::DeviceKind::Vst2 { id: 1, inputs: None });
        let lane = |id: u32| {
            let mut lane = suhina_model::AutomationLane::new(id.to_string());
            lane.points = vec![suhina_model::AutomationPoint::new(0.0, 0.25)].into();
            lane
        };
        device.automation = (0..count).map(lane).collect();
        let data = (0..count).map(|id| format!("{id}\tP{id}\n")).collect::<String>().into_bytes();
        device.extensions.0.push(suhina_model::Extension { format: "als".into(), key: "ParameterIds".into(), data });
        let mut project = Project::default();
        let mut channel = suhina_model::Channel::new(suhina_model::ChannelId(1), "C");
        channel.devices.push(device);
        project.channels.push(channel);
        let saved = suhina_project_file::to_json(&project);
        suhina_project_file::from_json(&saved).unwrap().channels.remove(0).devices.remove(0)
    };
    let stand_in = suhina_plugins::scan::PluginInfo {
        path: PathBuf::from("/Effect.vst3"),
        id: "effect".into(),
        name: "Effect".into(),
        vendor: String::new(),
        version: String::new(),
        features: vec![],
        replaces: vec![],
        ara: false,
    };
    let param = |id: u32, name: &str| suhina_plugins::ParamInfo {
        id,
        name: name.into(),
        group: String::new(),
        min: 0.0,
        max: 1.0,
        default: 0.0,
        value: 0.0,
        text: String::new(),
        steps: 0,
        list: false,
        automatable: true,
        read_only: false,
        hidden: false,
    };
    // The stand-in lists every parameter that is read, by its name.
    let listed: Vec<_> = (0..most).map(|id| param(id, &format!("P{id}"))).collect();
    let waiting = |device: &Device| {
        let imported = catalog::imported_parameters(device, &stand_in);
        assert!(imported.len() <= most as usize + 1, "the bound on reading stays");
        let unmatched = unmatched_parameters(&imported, Some(&listed));
        let held = suhina_engine::HeldBack::new(&held_lanes(&unmatched));
        let count = device.automation.iter().filter(|lane| held.contains(lane)).count();
        (count, unmatched_notice("Effect", &unmatched, &device.automation))
    };
    assert_eq!(waiting(&reopened(most)), (0, None));
    let over = reopened(most + 1);
    assert_eq!(over.automation.len(), most as usize + 1);
    let (count, notice) = waiting(&over);
    assert_eq!(count, over.automation.len(), "the one not read waits, and so do the others");
    assert!(notice.is_some_and(|n| n.contains("none of its automation is played")));
}

#[test]
fn clip_host_only_takes_over_playback_while_running() {
    let mut rack = Rack::default();
    let mut instance = Instance::new(PluginStatus::Loading, None, 0);
    instance.ara_layout =
        Some(crate::ara::Layout::of(&Project::default(), &AudioPool::new(), suhina_model::TrackId(1), 0));
    rack.instances.insert(1, instance);
    assert!(!rack.slot_info().contains_key(&1));
    rack.instances.get_mut(&1).unwrap().status = PluginStatus::Running;
    assert!(rack.slot_info().contains_key(&1));
    rack.instances.get_mut(&1).unwrap().status = PluginStatus::Crashed("exited".into());
    assert!(!rack.slot_info().contains_key(&1));
}

/// A live parameter listing keeps the first listed value as the stable base fallback for a
/// driven parameter, refreshes it for an undriven one, and drops non-modulatable parameters.
#[test]
fn a_live_listing_keeps_a_parameters_stable_base_and_drops_non_modulatable_ones() {
    let param = |id: u32, value: f64, hidden: bool, steps: u32| suhina_plugins::ParamInfo {
        id,
        name: String::new(),
        group: String::new(),
        min: 0.0,
        max: 1.0,
        default: 0.5,
        value,
        text: String::new(),
        steps,
        list: false,
        automatable: true,
        read_only: false,
        hidden,
    };
    let first = param_info(&[param(7, 0.25, false, 0), param(8, 0.5, true, 0), param(9, 0.5, false, 1)]);
    assert_eq!(first.len(), 1, "hidden parameters and switches are not modulation targets");
    assert_eq!(first[0].id, 7);
    let driven: std::collections::HashSet<u32> = [7].into_iter().collect();
    let merged = merged_param_info(
        Some(&first),
        &[param(7, 0.75, false, 0), param(8, 0.6, true, 0), param(10, 0.6, false, 0)],
        &driven,
    );
    assert_eq!(
        merged.iter().find(|p| p.id == 7).map(|p| p.value),
        Some(0.25),
        "the live effective value of a driven parameter does not replace its base fallback"
    );
    assert_eq!(
        merged.iter().find(|p| p.id == 10).map(|p| p.value),
        Some(0.6),
        "an undriven parameter takes the fresh listed value"
    );
    let undriven = merged_param_info(Some(&first), &[param(7, 0.75, false, 0)], &Default::default());
    assert_eq!(undriven[0].value, 0.75, "a preset or editor change refreshes an undriven base");
}

/// A mapped plug-in parameter without a stored project base reports its stable first listed
/// base (and no live text), while a stored base keeps the live listed report.
#[test]
fn a_mapped_plugin_report_uses_the_stable_base_when_the_project_stores_none() {
    use suhina_model::{ModulationMapping, TrackId};
    use suhina_plugins::ParamInfo;

    let mut project = suhina_test_support::ProjectBuilder::new().midi_track(1, "Keys").build_without_ids();
    project.channels[0].devices.push(Device::new("Verb", DeviceKind::Vst3 { id: "ABC".into() }));
    project.channels[0].devices.push(Device::new("LFO", DeviceKind::Builtin("lfo".into())));
    let mut project = suhina_test_support::with_ids(project);
    let source = project.channels[0].devices[1].id;
    let target = project.channels[0].devices[0].id;
    project.modulations.push(ModulationMapping {
        source,
        target,
        slot: 1,
        param: "7".into(),
        min: 0.0,
        max: 1.0,
        bipolar: true,
    });
    let mut session = crate::Session::new(project);
    let key = plugin_devices(session.project())[0].key;
    let listed = ParamInfo {
        id: 7,
        name: "Gain".into(),
        group: String::new(),
        min: 0.0,
        max: 1.0,
        default: 0.5,
        value: 0.75,
        text: "0.75".into(),
        steps: 0,
        list: false,
        automatable: true,
        read_only: false,
        hidden: false,
    };
    let mut instance = Instance::new(PluginStatus::Running, None, 1);
    instance.listed = Some((Arc::from([listed.clone()]), Instant::now()));
    instance.param_info =
        Some(Arc::from([suhina_engine::PluginParamInfo { id: 7, min: 0.0, max: 1.0, default: 0.5, value: 0.25 }]));
    session.plugins.instances.insert(key, instance);

    let report = session.plugin_report(TrackId(1), 0).expect("plug-in report");
    let param = &report.params.as_ref().unwrap()[0];
    assert_eq!(param.value, 0.25, "the stable base stands in for the modulated live value");
    assert_eq!(param.text, "", "text for the live effective value is cleared");

    session.project.channels[0].devices[0].params.push(suhina_model::DeviceParam::new("7", 0.4));
    let report = session.plugin_report(TrackId(1), 0).expect("plug-in report");
    let param = &report.params.as_ref().unwrap()[0];
    assert_eq!((param.value, param.text.as_str()), (0.75, "0.75"), "a stored base is not rewritten");
}

/// `lfo.map` records the plug-in's stable listed base, not the live automated value the fresh
/// parameter listing may carry while a lane is playing.
#[test]
fn mapping_a_plugin_parameter_uses_the_stable_base_not_a_live_automated_value() {
    use serde_json::json;
    use suhina_model::{Device, DeviceKind};
    use suhina_plugins::ParamInfo;

    let mut project = suhina_test_support::ProjectBuilder::new().midi_track(1, "Keys").build_without_ids();
    project.channels[0].devices.push(Device::new("Verb", DeviceKind::Vst3 { id: "ABC".into() }));
    project.channels[0].devices.push(Device::new("LFO", DeviceKind::Builtin("lfo".into())));
    project.channels[0].devices[0].automation.push(suhina_model::AutomationLane {
        param: "7".into(),
        points: vec![suhina_model::AutomationPoint::new(0.0, 0.5)].into(),
        enabled: true,
    });
    let project = suhina_test_support::with_ids(project);
    let mut session = crate::Session::new(project);
    let key = plugin_devices(session.project())[0].key;
    let listed = ParamInfo {
        id: 7,
        name: "Gain".into(),
        group: String::new(),
        min: 0.0,
        max: 1.0,
        default: 0.5,
        value: 0.9,
        text: "0.9".into(),
        steps: 0,
        list: false,
        automatable: true,
        read_only: false,
        hidden: false,
    };
    let mut instance = Instance::new(PluginStatus::Running, None, 1);
    instance.list_tried = Some(fresh_listing());
    instance.listed = Some((Arc::from([listed]), Instant::now()));
    instance.param_info =
        Some(Arc::from([suhina_engine::PluginParamInfo { id: 7, min: 0.0, max: 1.0, default: 0.5, value: 0.25 }]));
    session.plugins.instances.insert(key, instance);

    let mapped = session
        .execute("lfo.map", &json!({ "track": 1, "device": 1, "slot": 1, "target": 0, "param": "7" }))
        .expect("map plug-in parameter");
    assert_eq!(mapped["param"], "7");
    let stored = session.project().channels[0].devices[0].params.iter().find(|p| p.id == "7").map(|p| p.value);
    assert_eq!(stored, Some(0.25), "the stable listed base was recorded, not the live 0.9");

    // An older project can hold the mapping without storing the parameter's base; mapping the
    // already-mapped parameter again records the base instead of skipping it.
    session.project.channels[0].devices[0].params.clear();
    session
        .execute("lfo.map", &json!({ "track": 1, "device": 1, "slot": 2, "target": 0, "param": "7" }))
        .expect("remap plug-in parameter");
    let stored = session.project().channels[0].devices[0].params.iter().find(|p| p.id == "7").map(|p| p.value);
    assert_eq!(stored, Some(0.25), "remapping records the missing stable base");
}

/// A plug-in parameter with no lane or mapping takes the fresh listing value as its base, so
/// mapping after a preset changed in the plug-in does not bring back the pre-preset value.
#[test]
fn mapping_a_plugin_parameter_after_a_preset_uses_the_fresh_listed_value() {
    use serde_json::json;
    use suhina_model::{Device, DeviceKind};
    use suhina_plugins::ParamInfo;

    let mut project = suhina_test_support::ProjectBuilder::new().midi_track(1, "Keys").build_without_ids();
    project.channels[0].devices.push(Device::new("Verb", DeviceKind::Vst3 { id: "ABC".into() }));
    project.channels[0].devices.push(Device::new("LFO", DeviceKind::Builtin("lfo".into())));
    let project = suhina_test_support::with_ids(project);
    let mut session = crate::Session::new(project);
    let key = plugin_devices(session.project())[0].key;
    let listed = ParamInfo {
        id: 7,
        name: "Gain".into(),
        group: String::new(),
        min: 0.0,
        max: 1.0,
        default: 0.5,
        value: 0.75,
        text: "0.75".into(),
        steps: 0,
        list: false,
        automatable: true,
        read_only: false,
        hidden: false,
    };
    let mut instance = Instance::new(PluginStatus::Running, None, 1);
    instance.list_tried = Some(fresh_listing());
    instance.listed = Some((Arc::from([listed.clone()]), Instant::now()));
    instance.param_info =
        Some(Arc::from([suhina_engine::PluginParamInfo { id: 7, min: 0.0, max: 1.0, default: 0.5, value: 0.25 }]));
    session.plugins.instances.insert(key, instance);

    let error = session
        .execute("lfo.map", &json!({ "track": 1, "device": 1, "slot": 1, "target": 0, "param": "7" }))
        .expect_err("mapping asks for a fresh plug-in listing");
    assert!(error.message().contains("listing its parameters in the background"), "{}", error.message());
    assert!(
        session.project().channels[0].devices[0].params.iter().all(|p| p.id != "7"),
        "the previous preset's value was not stored"
    );
    let instance = session.plugins.instances.get_mut(&key).expect("instance");
    start_mapping_read(instance);
    instance.list_done(Some(vec![listed]), Instant::now(), &Default::default());
    session
        .execute("lfo.map", &json!({ "track": 1, "device": 1, "slot": 1, "target": 0, "param": "7" }))
        .expect("map plug-in parameter after a preset change");
    let stored = session.project().channels[0].devices[0].params.iter().find(|p| p.id == "7").map(|p| p.value);
    assert_eq!(stored, Some(0.75), "the preset's fresh value becomes the stored base");
}

/// A preset changed silently after a successful listing is still not mapped from the old cached
/// value, and a failed refresh cannot make that old listing fresh again.
#[test]
fn mapping_waits_for_a_fresh_listing_after_a_silent_change_and_failed_refresh() {
    use serde_json::json;
    use suhina_model::{Device, DeviceKind};
    use suhina_plugins::ParamInfo;

    let param = |value: f64| ParamInfo {
        id: 7,
        name: "Gain".into(),
        group: String::new(),
        min: 0.0,
        max: 1.0,
        default: 0.5,
        value,
        text: String::new(),
        steps: 0,
        list: false,
        automatable: true,
        read_only: false,
        hidden: false,
    };
    let mut project = suhina_test_support::ProjectBuilder::new().midi_track(1, "Keys").build_without_ids();
    project.channels[0].devices.push(Device::new("Verb", DeviceKind::Vst3 { id: "ABC".into() }));
    project.channels[0].devices.push(Device::new("LFO", DeviceKind::Builtin("lfo".into())));
    let project = suhina_test_support::with_ids(project);
    let mut session = crate::Session::new(project);
    let key = plugin_devices(session.project())[0].key;
    let mut instance = Instance::new(PluginStatus::Running, None, 1);
    instance.list_tried = Some(fresh_listing());
    instance.listed = Some((Arc::from([param(0.25)]), Instant::now()));
    instance.param_info =
        Some(Arc::from([suhina_engine::PluginParamInfo { id: 7, min: 0.0, max: 1.0, default: 0.5, value: 0.25 }]));
    session.plugins.instances.insert(key, instance);

    let map = |session: &mut crate::Session| {
        session.execute("lfo.map", &json!({ "track": 1, "device": 1, "slot": 1, "target": 0, "param": "7" }))
    };
    let error = map(&mut session).expect_err("silent preset change needs a fresh listing");
    assert!(error.message().contains("listing its parameters in the background"), "{}", error.message());
    assert!(
        session.project().channels[0].devices[0].params.iter().all(|p| p.id != "7"),
        "the old listing's value was not stored"
    );

    let instance = session.plugins.instances.get_mut(&key).expect("instance");
    start_mapping_read(instance);
    instance.list_done(None, Instant::now(), &Default::default());
    let error = map(&mut session).expect_err("a failed refresh does not make the old listing fresh");
    assert!(error.message().contains("listing its parameters in the background"), "{}", error.message());
    assert!(
        session.project().channels[0].devices[0].params.iter().all(|p| p.id != "7"),
        "the retained old listing's value was not stored"
    );

    let instance = session.plugins.instances.get_mut(&key).expect("instance");
    start_mapping_read(instance);
    instance.list_done(Some(vec![param(0.75)]), Instant::now(), &Default::default());
    map(&mut session).expect("map after the successful refresh");
    let stored = session.project().channels[0].devices[0].params.iter().find(|p| p.id == "7").map(|p| p.value);
    assert_eq!(stored, Some(0.75), "the refreshed preset value becomes the stored base");
}

/// An abandoned mapping request's listing reply cannot become the base of another parameter's
/// mapping after a silent preset change; B waits for its own reply.
#[test]
fn a_mapping_reply_does_not_answer_another_parameters_mapping() {
    use serde_json::json;
    use suhina_model::{Device, DeviceKind};
    use suhina_plugins::ParamInfo;

    let param = |id: u32, name: &str, value: f64| ParamInfo {
        id,
        name: name.into(),
        group: String::new(),
        min: 0.0,
        max: 1.0,
        default: 0.5,
        value,
        text: String::new(),
        steps: 0,
        list: false,
        automatable: true,
        read_only: false,
        hidden: false,
    };
    let mut project = suhina_test_support::ProjectBuilder::new().midi_track(1, "Keys").build_without_ids();
    project.channels[0].devices.push(Device::new("Verb", DeviceKind::Vst3 { id: "ABC".into() }));
    project.channels[0].devices.push(Device::new("LFO", DeviceKind::Builtin("lfo".into())));
    let project = suhina_test_support::with_ids(project);
    let mut session = crate::Session::new(project);
    let key = plugin_devices(session.project())[0].key;
    let mut instance = Instance::new(PluginStatus::Running, None, 1);
    instance.list_tried = Some(fresh_listing());
    instance.listed = Some((Arc::from([param(7, "Gain A", 0.5), param(9, "Gain B", 0.25)]), Instant::now()));
    instance.param_info = Some(Arc::from([
        suhina_engine::PluginParamInfo { id: 7, min: 0.0, max: 1.0, default: 0.5, value: 0.5 },
        suhina_engine::PluginParamInfo { id: 9, min: 0.0, max: 1.0, default: 0.5, value: 0.25 },
    ]));
    session.plugins.instances.insert(key, instance);
    let map = |session: &mut crate::Session, param: &str| {
        session.execute("lfo.map", &json!({ "track": 1, "device": 1, "slot": 1, "target": 0, "param": param }))
    };
    let stored = |session: &crate::Session, id: &str| {
        session.project().channels[0].devices[0].params.iter().find(|p| p.id == id).map(|p| p.value)
    };

    let error = map(&mut session, "7").expect_err("mapping A asks for a fresh listing");
    assert!(error.message().contains("listing its parameters in the background"), "{}", error.message());
    let instance = session.plugins.instances.get_mut(&key).expect("instance");
    start_mapping_read(instance);
    instance.list_done(
        Some(vec![param(7, "Gain A", 0.5), param(9, "Gain B", 0.25)]),
        Instant::now(),
        &Default::default(),
    );
    // Skip retrying A. A preset changes B silently, then B is mapped before another listing.
    let error = map(&mut session, "9").expect_err("B cannot use A's abandoned reply");
    assert!(error.message().contains("listing its parameters in the background"), "{}", error.message());
    assert_eq!(stored(&session, "9"), None, "B's old value from A's reply was not stored");
    assert_eq!(stored(&session, "7"), None, "A's base was not stored");
    assert!(session.project().modulations.is_empty(), "neither parameter was mapped");

    let instance = session.plugins.instances.get_mut(&key).expect("instance");
    start_mapping_read(instance);
    instance.list_done(
        Some(vec![param(7, "Gain A", 0.5), param(9, "Gain B", 0.75)]),
        Instant::now(),
        &Default::default(),
    );
    map(&mut session, "9").expect("map B after its own reply");
    assert_eq!(stored(&session, "9"), Some(0.75), "B's own fresh value becomes its stored base");
    assert_eq!(stored(&session, "7"), None, "A's base stays unset");
    assert!(
        session
            .project()
            .modulations
            .iter()
            .any(|mapping| mapping.target == session.project().channels[0].devices[0].id && mapping.param == "9"),
        "B was mapped"
    );
    assert!(session.project().modulations.iter().all(|mapping| mapping.param != "7"), "A remains unmapped");
}

/// A fresh mapping reply belongs to its source LFO, resolved slot and target parameter: changing
/// only the slot or only the source LFO starts a new read, while a genuine retry consumes its
/// own reply.
#[test]
fn a_mapping_reply_does_not_answer_a_different_slot_or_source() {
    use serde_json::json;
    use suhina_model::{Device, DeviceKind};
    use suhina_plugins::ParamInfo;

    fn cutoff(value: f64) -> ParamInfo {
        ParamInfo {
            id: 7,
            name: "Cutoff".into(),
            group: String::new(),
            min: 0.0,
            max: 1.0,
            default: 0.5,
            value,
            text: String::new(),
            steps: 0,
            list: false,
            automatable: true,
            read_only: false,
            hidden: false,
        }
    }
    fn background(result: Result<serde_json::Value, crate::CommandError>) {
        let error = result.expect_err("mapping asks for a fresh listing");
        assert!(error.message().contains("listing its parameters in the background"), "{}", error.message());
    }
    let setup = || -> (crate::Session, u64) {
        let mut project = suhina_test_support::ProjectBuilder::new().midi_track(1, "Keys").build_without_ids();
        project.channels[0].devices.push(Device::new("Verb", DeviceKind::Vst3 { id: "ABC".into() }));
        project.channels[0].devices.push(Device::new("LFO A", DeviceKind::Builtin("lfo".into())));
        project.channels[0].devices.push(Device::new("LFO B", DeviceKind::Builtin("lfo".into())));
        let project = suhina_test_support::with_ids(project);
        let mut session = crate::Session::new(project);
        let key = plugin_devices(session.project())[0].key;
        let mut instance = Instance::new(PluginStatus::Running, None, 1);
        instance.list_tried = Some(fresh_listing());
        instance.listed = Some((Arc::from([cutoff(0.25)]), Instant::now()));
        instance.param_info =
            Some(Arc::from([suhina_engine::PluginParamInfo { id: 7, min: 0.0, max: 1.0, default: 0.5, value: 0.25 }]));
        session.plugins.instances.insert(key, instance);
        (session, key)
    };
    let map = |session: &mut crate::Session, lfo: u32, slot: u8| {
        session.execute("lfo.map", &json!({ "track": 1, "device": lfo, "slot": slot, "target": 0, "param": "7" }))
    };
    let reply = |session: &mut crate::Session, key: u64, value: f64| {
        let instance = session.plugins.instances.get_mut(&key).expect("instance");
        start_mapping_read(instance);
        instance.list_done(Some(vec![cutoff(value)]), Instant::now(), &Default::default());
    };
    let stored = |session: &crate::Session| {
        session.project().channels[0].devices[0].params.iter().find(|p| p.id == "7").map(|p| p.value)
    };

    // Old reply arrives before the slot changes.
    let (mut session, key) = setup();
    background(map(&mut session, 1, 1));
    reply(&mut session, key, 0.25);
    background(map(&mut session, 1, 2));
    assert_eq!(stored(&session), None, "slot 2 does not take slot 1's reply");
    assert!(session.project().modulations.is_empty(), "neither slot is mapped yet");
    reply(&mut session, key, 0.75);
    map(&mut session, 1, 2).expect("map slot 2 after its own reply");
    assert_eq!(stored(&session), Some(0.75), "slot 2's fresh value becomes the stored base");
    assert_eq!(session.project().modulations.len(), 1);
    assert_eq!(session.project().modulations[0].slot, 2);

    // Old reply arrives after the slot changes.
    let (mut session, key) = setup();
    background(map(&mut session, 1, 1));
    {
        let instance = session.plugins.instances.get_mut(&key).expect("instance");
        start_mapping_read(instance);
    }
    background(map(&mut session, 1, 2));
    assert_eq!(stored(&session), None);
    assert!(session.project().modulations.is_empty());
    {
        let instance = session.plugins.instances.get_mut(&key).expect("instance");
        instance.list_done(Some(vec![cutoff(0.25)]), Instant::now(), &Default::default());
    }
    assert_eq!(stored(&session), None, "the first read's reply is discarded");
    assert!(session.project().modulations.is_empty(), "slot 2 still waits for its own read");
    background(map(&mut session, 1, 2));
    reply(&mut session, key, 0.75);
    map(&mut session, 1, 2).expect("map slot 2 after its own reply");
    assert_eq!(stored(&session), Some(0.75));
    assert_eq!(session.project().modulations.len(), 1);
    assert_eq!(session.project().modulations[0].slot, 2);

    // Slot 1 stays fixed and only the source LFO changes, with both reply orders.
    let (mut session, key) = setup();
    background(map(&mut session, 1, 1));
    reply(&mut session, key, 0.25);
    background(map(&mut session, 2, 1));
    assert_eq!(stored(&session), None, "the new source does not take the old source's reply");
    assert!(session.project().modulations.is_empty());
    reply(&mut session, key, 0.75);
    map(&mut session, 2, 1).expect("map the new source after its own reply");
    assert_eq!(stored(&session), Some(0.75));
    assert_eq!(session.project().modulations.len(), 1);
    assert_eq!(session.project().modulations[0].source, session.project().channels[0].devices[2].id);

    let (mut session, key) = setup();
    background(map(&mut session, 1, 1));
    {
        let instance = session.plugins.instances.get_mut(&key).expect("instance");
        start_mapping_read(instance);
    }
    background(map(&mut session, 2, 1));
    assert_eq!(stored(&session), None);
    assert!(session.project().modulations.is_empty());
    {
        let instance = session.plugins.instances.get_mut(&key).expect("instance");
        instance.list_done(Some(vec![cutoff(0.25)]), Instant::now(), &Default::default());
    }
    assert_eq!(stored(&session), None, "the old source's read reply is discarded");
    assert!(session.project().modulations.is_empty());
    background(map(&mut session, 2, 1));
    reply(&mut session, key, 0.75);
    map(&mut session, 2, 1).expect("map the new source after its own reply");
    assert_eq!(stored(&session), Some(0.75));
    assert_eq!(session.project().modulations.len(), 1);
    assert_eq!(session.project().modulations[0].source, session.project().channels[0].devices[2].id);

    // A genuine retry with source, slot and parameter unchanged consumes its own reply.
    let (mut session, key) = setup();
    background(map(&mut session, 1, 1));
    reply(&mut session, key, 0.25);
    map(&mut session, 1, 1).expect("the same mapping retry consumes its own reply");
    assert_eq!(stored(&session), Some(0.25));
    assert_eq!(session.project().modulations.len(), 1);
    assert_eq!(session.project().modulations[0].slot, 1);
}

/// A read-only `lfo.list` answers from cached names even when several live listings are overdue,
/// instead of cycling background refreshes until replies keep expiring.
#[test]
fn lfo_list_returns_cached_names_for_stale_live_listings() {
    use serde_json::json;
    use suhina_model::{Device, DeviceKind, ModulationMapping};
    use suhina_plugins::ParamInfo;

    let mut project = suhina_test_support::ProjectBuilder::new().midi_track(1, "Keys").build_without_ids();
    project.channels[0].devices.push(Device::new("LFO", DeviceKind::Builtin("lfo".into())));
    for index in 0..3 {
        project.channels[0]
            .devices
            .push(Device::new(format!("Verb {index}"), DeviceKind::Vst3 { id: format!("ABC{index}") }));
    }
    let mut project = suhina_test_support::with_ids(project);
    let source = project.channels[0].devices[0].id;
    for index in 0..3 {
        let target = project.channels[0].devices[index + 1].id;
        project.modulations.push(ModulationMapping {
            source,
            target,
            slot: u8::try_from(index + 1).unwrap(),
            param: "7".into(),
            min: 0.0,
            max: 1.0,
            bipolar: true,
        });
    }
    let mut session = crate::Session::new(project);
    let keys: Vec<u64> = plugin_devices(session.project()).iter().map(|device| device.key).collect();
    assert_eq!(keys.len(), 3);
    for (index, key) in keys.iter().enumerate() {
        let listed = ParamInfo {
            id: 7,
            name: format!("Gain {index}"),
            group: String::new(),
            min: 0.0,
            max: 1.0,
            default: 0.5,
            value: 0.5,
            text: String::new(),
            steps: 0,
            list: false,
            automatable: true,
            read_only: false,
            hidden: false,
        };
        let mut instance = Instance::new(PluginStatus::Running, None, 1);
        instance.listed = Some((Arc::from([listed]), Instant::now()));
        instance.list_tried = Some(Instant::now() - LIST_EVERY * 3);
        instance.param_info =
            Some(Arc::from([suhina_engine::PluginParamInfo { id: 7, min: 0.0, max: 1.0, default: 0.5, value: 0.5 }]));
        session.plugins.instances.insert(*key, instance);
    }
    let listed = session
        .execute("lfo.list", &json!({ "track": 1, "device": 0 }))
        .expect("stale live listings still return cached names");
    let mappings = listed["mappings"].as_array().expect("mappings");
    assert_eq!(mappings.len(), 3);
    for (index, mapping) in mappings.iter().enumerate() {
        assert_eq!(mapping["param_name"], format!("Gain {index}"));
    }
}

/// While an editor preset change is still refreshing the plug-in's parameter listing, mapping
/// waits for the refresh instead of storing the previous preset's value as the base.
#[test]
fn mapping_while_a_listing_refreshes_does_not_store_the_old_preset_value() {
    use serde_json::json;
    use suhina_model::{Device, DeviceKind};
    use suhina_plugins::ParamInfo;

    let param = |value: f64| ParamInfo {
        id: 7,
        name: "Gain".into(),
        group: String::new(),
        min: 0.0,
        max: 1.0,
        default: 0.5,
        value,
        text: String::new(),
        steps: 0,
        list: false,
        automatable: true,
        read_only: false,
        hidden: false,
    };
    let mut project = suhina_test_support::ProjectBuilder::new().midi_track(1, "Keys").build_without_ids();
    project.channels[0].devices.push(Device::new("Verb", DeviceKind::Vst3 { id: "ABC".into() }));
    project.channels[0].devices.push(Device::new("LFO", DeviceKind::Builtin("lfo".into())));
    let project = suhina_test_support::with_ids(project);
    let mut session = crate::Session::new(project);
    let key = plugin_devices(session.project())[0].key;
    let mut instance = Instance::new(PluginStatus::Running, None, 1);
    instance.listed = Some((Arc::from([param(0.25)]), Instant::now() - LIST_EVERY));
    instance.param_info =
        Some(Arc::from([suhina_engine::PluginParamInfo { id: 7, min: 0.0, max: 1.0, default: 0.5, value: 0.25 }]));
    instance.listing = true;
    session.plugins.instances.insert(key, instance);

    let error = session
        .execute("lfo.map", &json!({ "track": 1, "device": 1, "slot": 1, "target": 0, "param": "7" }))
        .expect_err("the cached listing is being refreshed");
    assert!(error.message().contains("listing its parameters in the background"), "{}", error.message());
    assert!(
        session.project().channels[0].devices[0].params.iter().all(|p| p.id != "7"),
        "the previous preset's value was not stored"
    );
    assert!(session.project().modulations.is_empty(), "no mapping was made from the stale listing");

    let instance = session.plugins.instances.get_mut(&key).expect("instance");
    assert!(instance.listing_mapping.is_none(), "the running refresh was a panel read, not this mapping's");
    instance.list_done(Some(vec![param(0.25)]), Instant::now(), &Default::default());
    let error = session
        .execute("lfo.map", &json!({ "track": 1, "device": 1, "slot": 1, "target": 0, "param": "7" }))
        .expect_err("the panel read that predated the request cannot answer it");
    assert!(error.message().contains("listing its parameters in the background"), "{}", error.message());
    assert!(
        session.project().channels[0].devices[0].params.iter().all(|p| p.id != "7"),
        "the panel read's old value was not stored"
    );
    assert!(session.project().modulations.is_empty(), "no mapping was made from the panel read");

    let instance = session.plugins.instances.get_mut(&key).expect("instance");
    start_mapping_read(instance);
    instance.list_done(Some(vec![param(0.75)]), Instant::now(), &Default::default());
    session
        .execute("lfo.map", &json!({ "track": 1, "device": 1, "slot": 1, "target": 0, "param": "7" }))
        .expect("map after the refresh answered");
    let stored = session.project().channels[0].devices[0].params.iter().find(|p| p.id == "7").map(|p| p.value);
    assert_eq!(stored, Some(0.75), "the refreshed preset value becomes the stored base");
}

/// A mapping edit is allowed on a frozen track even when recording the plug-in's missing base
/// value adds a parameter to the locked device; the edit makes the freeze stale.
#[test]
fn mapping_a_plugin_parameter_on_a_frozen_track_records_its_base() {
    use serde_json::json;
    use suhina_model::{Device, DeviceKind};
    use suhina_plugins::ParamInfo;

    let mut project = suhina_test_support::ProjectBuilder::new().midi_track(1, "Keys").build_without_ids();
    project.channels[0].devices.push(Device::new("Verb", DeviceKind::Vst3 { id: "ABC".into() }));
    project.channels[0].devices.push(Device::new("LFO", DeviceKind::Builtin("lfo".into())));
    project.channels[0].devices[0].automation.push(suhina_model::AutomationLane {
        param: "7".into(),
        points: vec![suhina_model::AutomationPoint::new(0.0, 0.5)].into(),
        enabled: true,
    });
    let project = suhina_test_support::with_ids(project);
    let mut session = crate::Session::new(project);
    let key = plugin_devices(session.project())[0].key;
    let listed = ParamInfo {
        id: 7,
        name: "Gain".into(),
        group: String::new(),
        min: 0.0,
        max: 1.0,
        default: 0.5,
        value: 0.9,
        text: "0.9".into(),
        steps: 0,
        list: false,
        automatable: true,
        read_only: false,
        hidden: false,
    };
    let mut instance = Instance::new(PluginStatus::Running, None, 1);
    instance.list_tried = Some(fresh_listing());
    instance.listed = Some((Arc::from([listed]), Instant::now()));
    instance.param_info =
        Some(Arc::from([suhina_engine::PluginParamInfo { id: 7, min: 0.0, max: 1.0, default: 0.5, value: 0.25 }]));
    session.plugins.instances.insert(key, instance);
    session.execute("track.freeze", &json!({ "track": 1 })).expect("freeze track");
    // A track playing from its frozen file has rested its plug-in: its host is stopped and gone
    // from the rack, and only the kept listing remains for mapping metadata.
    let rested = session.plugins.instances.remove(&key).expect("running instance");
    session.plugins.remember_listing(key, &rested);
    let changes = session.history.changes;
    session
        .execute("lfo.map", &json!({ "track": 1, "device": 1, "slot": 1, "target": 0, "param": "7" }))
        .expect("a mapping edit is allowed on a frozen track");
    assert!(session.project().track(suhina_model::TrackId(1)).is_some_and(|t| t.frozen));
    assert_eq!(session.project().modulations.len(), 1);
    assert_eq!(session.history.changes, changes.wrapping_add(1), "the mapping edit makes the freeze stale");
    let stored = session.project().channels[0].devices[0].params.iter().find(|p| p.id == "7").map(|p| p.value);
    assert_eq!(stored, Some(0.25), "the stable listed base was recorded");
    assert!(!session.rack().listing_pending(key), "the resting listing needs no background probe");
    let listed = session.cached_plugin_params_at(suhina_model::TrackId(1), &[0]).expect("the resting listing answers");
    assert_eq!(listed[0].value, 0.25, "the serving listing carries the stable base");
    let list = session
        .execute("lfo.list", &serde_json::json!({ "track": 1, "device": 1 }))
        .expect("the frozen mapping lists from its kept listing");
    assert_eq!(list["mappings"][0]["param_name"], "Gain");
}

/// A resting frozen-track plug-in's cached listing survives a rack sync (the resting device is
/// filtered out of the engine device list) and still answers mapping/list requests without a host.
#[test]
fn resting_listings_survive_a_rack_sync() {
    use suhina_model::{Channel, ChannelId, Track, TrackId};
    use suhina_plugins::ParamInfo;

    let mut project = Project::default();
    let mut track = Track::new(TrackId(1), "Keys");
    track.content.notes = true;
    track.channel = Some(ChannelId(1));
    track.frozen = true;
    let mut channel = Channel::new(ChannelId(1), "Keys");
    channel.devices.push(Device::new("Verb", DeviceKind::Vst3 { id: "ABC".into() }));
    project.tracks.push(track);
    project.channels.push(channel);
    let key = plugin_devices(&project)[0].key;
    let listed = ParamInfo {
        id: 7,
        name: "Gain".into(),
        group: String::new(),
        min: 0.0,
        max: 1.0,
        default: 0.5,
        value: 0.9,
        text: "0.9".into(),
        steps: 0,
        list: false,
        automatable: true,
        read_only: false,
        hidden: false,
    };
    let cached = CachedListing {
        listed: Arc::from([listed]),
        param_info: Arc::from([suhina_engine::PluginParamInfo {
            id: 7,
            min: 0.0,
            max: 1.0,
            default: 0.5,
            value: 0.25,
        }]),
    };
    let mut rack = Rack::default();
    rack.set_env(Arc::new(PluginEnv::new(Catalog::default(), PathBuf::from("no-such-host"))));
    rack.sample_rate = 44_100;
    rack.resting_listings.insert(key, cached);
    rack.rest(vec![suhina_model::TrackId(1)], vec![]);
    let (mut player, _renderer) = idle_player();
    rack.sync(&project, &AudioPool::new(), Some(&mut player));
    let params = rack.params(key).expect("the resting listing stays cached across sync");
    assert_eq!(params[0].id, 7);
    assert_eq!(rack.param_base(key, 7), Some(0.25));
}

/// With no cached listing after a project reopen, params_for_project starts a background probe and
/// returns immediately instead of waiting on the host; an `only` restriction is respected, and a
/// completed probe's cached answer serves later requests.
#[test]
fn a_frozen_track_listing_probe_runs_in_the_background() {
    use suhina_model::{Channel, ChannelId, Track, TrackId};
    use suhina_plugins::ParamInfo;

    let mut project = Project::default();
    let mut track = Track::new(TrackId(1), "Keys");
    track.content.notes = true;
    track.channel = Some(ChannelId(1));
    track.frozen = true;
    let mut channel = Channel::new(ChannelId(1), "Keys");
    channel.devices.push(Device::new("Verb", DeviceKind::Vst3 { id: "ABC".into() }));
    project.tracks.push(track);
    project.channels.push(channel);
    let key = plugin_devices(&project)[0].key;
    let env = || {
        let plugin = suhina_plugins::scan::PluginInfo {
            path: PathBuf::from("/Verb.vst3"),
            id: "ABC".into(),
            name: "Verb".into(),
            vendor: String::new(),
            version: String::new(),
            features: Vec::new(),
            replaces: Vec::new(),
            ara: false,
        };
        let mut catalog = Catalog::default();
        catalog.insert(PathBuf::from("/Verb.vst3"), vec![plugin]);
        Arc::new(PluginEnv::new(catalog, PathBuf::from("no-such-host")))
    };
    let mut rack = Rack::default();
    rack.set_env(env());
    rack.sample_rate = 44_100;
    let error = rack.params_for_project(&project, key).expect_err("the first request asks for a retry");
    assert!(error.message.contains("listing its parameters in the background"), "{}", error.message);
    assert!(rack.probing.contains(&key), "a probe is under way");
    drop(rack);
    // A rack limited to another device does not probe this one.
    let mut restricted = Rack::default();
    restricted.set_env(env());
    restricted.sample_rate = 44_100;
    restricted.only(Some(key.wrapping_add(1)));
    let error = restricted.params_for_project(&project, key).expect_err("not running");
    assert!(!error.message.contains("background"), "{}", error.message);
    assert!(restricted.probing.is_empty());
    // A completed probe caches its listing and serves it on the next request.
    let mut completed = Rack::default();
    completed.set_env(env());
    completed.sample_rate = 44_100;
    let listed = ParamInfo {
        id: 7,
        name: "Gain".into(),
        group: String::new(),
        min: 0.0,
        max: 1.0,
        default: 0.5,
        value: 0.9,
        text: "0.9".into(),
        steps: 0,
        list: false,
        automatable: true,
        read_only: false,
        hidden: false,
    };
    completed
        .probe_sender
        .send(ProbedListing {
            key,
            result: Ok(CachedListing {
                listed: Arc::from([listed]),
                param_info: Arc::from([suhina_engine::PluginParamInfo {
                    id: 7,
                    min: 0.0,
                    max: 1.0,
                    default: 0.5,
                    value: 0.25,
                }]),
            }),
        })
        .unwrap();
    let mut notices = Vec::new();
    completed.receive_probes(&mut notices);
    assert!(notices.is_empty());
    let params = completed.params_for_project(&project, key).expect("the cached listing answers");
    assert_eq!(params[0].id, 7);
}

/// A frozen-track probe answer that fails is reported as a notice and remembered, so later
/// mapping or listing requests return the failure rather than starting the host again.
#[test]
fn a_failed_frozen_listing_probe_is_reported_and_not_retried() {
    use suhina_model::{Channel, ChannelId, Track, TrackId};

    let mut project = Project::default();
    let mut track = Track::new(TrackId(1), "Keys");
    track.content.notes = true;
    track.channel = Some(ChannelId(1));
    track.frozen = true;
    let mut channel = Channel::new(ChannelId(1), "Keys");
    channel.devices.push(Device::new("Verb", DeviceKind::Vst3 { id: "ABC".into() }));
    project.tracks.push(track);
    project.channels.push(channel);
    let key = plugin_devices(&project)[0].key;
    let plugin = suhina_plugins::scan::PluginInfo {
        path: PathBuf::from("/Verb.vst3"),
        id: "ABC".into(),
        name: "Verb".into(),
        vendor: String::new(),
        version: String::new(),
        features: Vec::new(),
        replaces: Vec::new(),
        ara: false,
    };
    let mut catalog = Catalog::default();
    catalog.insert(PathBuf::from("/Verb.vst3"), vec![plugin]);
    let mut rack = Rack::default();
    rack.set_env(Arc::new(PluginEnv::new(catalog, PathBuf::from("no-such-host"))));
    rack.sample_rate = 44_100;
    rack.probing.insert(key);
    rack.probe_sender.send(ProbedListing { key, result: Err("the host refused".into()) }).unwrap();
    let mut notices = Vec::new();
    rack.receive_probes(&mut notices);
    assert_eq!(notices.len(), 1);
    assert!(notices[0].contains("the host refused"), "{notices:?}");
    assert!(rack.probing.is_empty());
    let error = rack.params_for_project(&project, key).expect_err("the failure is kept");
    assert!(error.message.contains("the host refused"), "{}", error.message);
    assert!(rack.listing_blocked(key), "the failure blocks another probe");
    rack.params_for_project(&project, key).expect_err("the next request reports the failure too");
    assert!(rack.probing.is_empty(), "the host is not started again");
}

/// A background probe answer is taken in and cached by a rack sync even without a player.
#[test]
fn a_probe_answer_is_drained_without_a_player() {
    use suhina_model::{Channel, ChannelId, Track, TrackId};
    use suhina_plugins::ParamInfo;

    let mut project = Project::default();
    let mut track = Track::new(TrackId(1), "Keys");
    track.content.notes = true;
    track.channel = Some(ChannelId(1));
    track.frozen = true;
    let mut channel = Channel::new(ChannelId(1), "Keys");
    channel.devices.push(Device::new("Verb", DeviceKind::Vst3 { id: "ABC".into() }));
    project.tracks.push(track);
    project.channels.push(channel);
    let key = plugin_devices(&project)[0].key;
    let listed = ParamInfo {
        id: 7,
        name: "Gain".into(),
        group: String::new(),
        min: 0.0,
        max: 1.0,
        default: 0.5,
        value: 0.9,
        text: "0.9".into(),
        steps: 0,
        list: false,
        automatable: true,
        read_only: false,
        hidden: false,
    };
    let mut rack = Rack { sample_rate: 44_100, ..Rack::default() };
    rack.probing.insert(key);
    rack.probe_sender
        .send(ProbedListing {
            key,
            result: Ok(CachedListing {
                listed: Arc::from([listed]),
                param_info: Arc::from([suhina_engine::PluginParamInfo {
                    id: 7,
                    min: 0.0,
                    max: 1.0,
                    default: 0.5,
                    value: 0.25,
                }]),
            }),
        })
        .unwrap();
    let notices = rack.sync(&project, &AudioPool::new(), None);
    assert!(notices.is_empty(), "{notices:?}");
    assert!(rack.resting_listings.contains_key(&key), "the answer is cached without a player");
    assert!(!rack.listing_pending(key));
}

/// A cached listing with reversed bounds answers with ordered bounds instead of panicking when
/// a later value is clamped to them.
#[test]
fn cached_parameter_ranges_keep_ordered_bounds() {
    use suhina_plugins::ParamInfo;

    let listed = ParamInfo {
        id: 7,
        name: "Gain".into(),
        group: String::new(),
        min: 5.0,
        max: -2.0,
        default: 0.0,
        value: 0.0,
        text: String::new(),
        steps: 0,
        list: false,
        automatable: true,
        read_only: false,
        hidden: false,
    };
    let mut rack = Rack::default();
    rack.resting_listings.insert(1, CachedListing { listed: Arc::from([listed]), param_info: Arc::from([]) });
    assert_eq!(rack.param_range(1, 7), Some(Some((-2.0, 5.0))));
    assert_eq!(rack.param_range(1, 8), Some(None));
}

/// With a mapping to a frozen track's plug-in whose listing is not cached yet, `lfo.list`
/// reports the background probe retry rather than a numeric parameter name; a failed probe is
/// reported on the next request without starting another probe.
#[test]
fn lfo_list_surfaces_a_frozen_listing_retry_and_failure() {
    use suhina_model::{Channel, ChannelId, ModulationMapping, Track, TrackId};

    let mut project = Project::default();
    let mut track = Track::new(TrackId(1), "Keys");
    track.content.notes = true;
    track.channel = Some(ChannelId(1));
    track.frozen = true;
    let mut channel = Channel::new(ChannelId(1), "Keys");
    channel.devices.push(Device::new("Verb", DeviceKind::Vst3 { id: "ABC".into() }));
    channel.devices.push(Device::new("LFO", DeviceKind::Builtin("lfo".into())));
    project.tracks.push(track);
    project.channels.push(channel);
    project.assign_ids().unwrap();
    project.modulations.push(ModulationMapping {
        source: project.channels[0].devices[1].id,
        target: project.channels[0].devices[0].id,
        slot: 1,
        param: "7".into(),
        min: 0.0,
        max: 1.0,
        bipolar: true,
    });
    let plugin = suhina_plugins::scan::PluginInfo {
        path: PathBuf::from("/Verb.vst3"),
        id: "ABC".into(),
        name: "Verb".into(),
        vendor: String::new(),
        version: String::new(),
        features: Vec::new(),
        replaces: Vec::new(),
        ara: false,
    };
    let mut catalog = Catalog::default();
    catalog.insert(PathBuf::from("/Verb.vst3"), vec![plugin]);
    let mut session = crate::Session::new(project);
    session.rack_mut().set_env(Arc::new(PluginEnv::new(catalog, PathBuf::from("no-such-host"))));
    let key = plugin_devices(session.project())[0].key;
    session.rack_mut().probing.insert(key);
    let error = session
        .execute("lfo.list", &serde_json::json!({ "track": 1, "device": 1 }))
        .expect_err("the listing is still pending");
    assert!(error.message().contains("listing its parameters in the background"), "{}", error.message());
    assert!(session.rack().listing_pending(key));
    session.rack_mut().probe_sender.send(ProbedListing { key, result: Err("no host".into()) }).unwrap();
    let error = session
        .execute("lfo.list", &serde_json::json!({ "track": 1, "device": 1 }))
        .expect_err("the failed probe stays reported");
    assert!(error.message().contains("no host"), "{}", error.message());
    assert!(!session.rack().listing_pending(key), "the failed probe is not started again");
    let error = session
        .execute("lfo.list", &serde_json::json!({ "track": 1, "device": 1 }))
        .expect_err("the failure is remembered");
    assert!(error.message().contains("no host"), "{}", error.message());
    assert!(!session.rack().listing_pending(key), "no new probe");
}

/// A parameter map sent to the engine stays pending while its graph update fails as busy, and
/// follows once an update succeeds.
#[test]
fn plugin_parameter_maps_stay_pending_until_the_graph_update_succeeds() {
    let mut project = Project::default();
    let mut channel = suhina_model::Channel::new(suhina_model::ChannelId(1), "C");
    channel.devices.push(Device::new("Gain", suhina_model::DeviceKind::Vst2 { id: 1, inputs: None }));
    project.channels.push(channel);
    let key = plugin_devices(&project)[0].key;
    let mut rack = Rack::default();
    rack.set_env(Arc::new(PluginEnv::new(Catalog::default(), PathBuf::from("no-such-host"))));
    rack.sample_rate = 44_100;
    let info: Arc<[suhina_engine::PluginParamInfo]> =
        Arc::from([suhina_engine::PluginParamInfo { id: 3, min: 0.0, max: 1.0, default: 0.5, value: 0.5 }]);
    let params: suhina_engine::PluginParams = [(key, Arc::clone(&info))].into_iter().collect();
    let mut instance = Instance::new(PluginStatus::Failed("test".into()), None, 0);
    instance.param_info = Some(info);
    rack.instances.insert(key, instance);
    let (mut player, mut renderer) = idle_player();
    while player.update(&project).is_ok() {}
    let notices = rack.sync(&project, &AudioPool::new(), Some(&mut player));
    assert!(rack.graph_due, "a busy engine leaves the graph due: {notices:?}");
    assert!(notices.is_empty(), "{notices:?}");
    assert_eq!(player.plugin_params(), &params, "the map reached the controller");
    renderer.process(&mut [0.0; 128]);
    rack.sync(&project, &AudioPool::new(), Some(&mut player));
    assert!(!rack.graph_due, "the graph follows once the queue has room");
}

/// An offline render asks a plug-in again for its parameter list when the first one was
/// missing or empty and a mapping or automation lane needs the metadata, while leaving
/// unrelated devices alone.
#[test]
fn an_offline_render_retries_a_missing_listing_when_a_mapping_or_lane_needs_it() {
    use suhina_model::{AutomationLane, DeviceId, DeviceParam, ModulationMapping};
    use suhina_plugins::ParamInfo;

    let make = |mapped: bool, automated: bool| {
        let mut device = Device::new("Verb", DeviceKind::Vst3 { id: "ABC".into() });
        device.id = DeviceId(5);
        if automated {
            device.automation.push(AutomationLane::new("gain"));
        }
        device.params.push(DeviceParam::new("gain", 0.5));
        let mut project = Project {
            channels: vec![suhina_model::Channel::new(suhina_model::ChannelId(1), "C")],
            ..Project::default()
        };
        project.channels[0].devices.push(device);
        if mapped {
            project.modulations.push(ModulationMapping {
                source: DeviceId(1),
                target: DeviceId(5),
                slot: 1,
                param: "gain".into(),
                min: 0.0,
                max: 1.0,
                bipolar: true,
            });
        }
        project
    };
    let listed = ParamInfo {
        id: 7,
        name: "Gain".into(),
        group: String::new(),
        min: 0.0,
        max: 1.0,
        default: 0.5,
        value: 0.5,
        text: String::new(),
        steps: 0,
        list: false,
        automatable: true,
        read_only: false,
        hidden: false,
    };
    let no = make(false, false);
    let device = &no.channels[0].devices[0];
    assert!(!super::offline::listing_needed_for_render(&no, device, false, None));
    assert!(super::offline::listing_needed_for_render(&no, device, true, None), "imported lanes need it");
    assert!(!super::offline::listing_needed_for_render(&no, device, false, Some(&[])), "nothing needs it");
    let auto = make(false, true);
    let device = &auto.channels[0].devices[0];
    assert!(super::offline::listing_needed_for_render(&auto, device, false, None), "a lane needs it");
    assert!(!super::offline::listing_needed_for_render(&auto, device, false, Some(std::slice::from_ref(&listed))));
    let mapped = make(true, false);
    let device = &mapped.channels[0].devices[0];
    assert!(super::offline::listing_needed_for_render(&mapped, device, false, None), "a mapping needs it");
    assert!(
        super::offline::listing_needed_for_render(&mapped, device, false, Some(&[])),
        "an empty list also retries for a mapping"
    );
    assert!(
        !super::offline::listing_needed_for_render(&mapped, device, false, Some(&[listed])),
        "a non-empty listing needs no retry"
    );
    let mut other = mapped.clone();
    other.modulations[0].target = DeviceId(99);
    let device = &other.channels[0].devices[0];
    assert!(
        !super::offline::listing_needed_for_render(&other, device, false, None),
        "a mapping to another device does not trigger this one"
    );
}

/// A value-only listing change on an unmapped plug-in parameter does not rebuild the graph,
/// while the same change on a mapping target still reaches the engine's parameter metadata.
#[test]
fn an_unmapped_plug_in_parameter_value_change_does_not_rebuild_the_graph() {
    use suhina_model::{Channel, ChannelId, DeviceId, DeviceKind, ModulationMapping};

    let mut project = Project::default();
    let mut channel = Channel::new(ChannelId(1), "C");
    let mut device = Device::new("Gain", DeviceKind::Vst2 { id: 1, inputs: None });
    device.id = DeviceId(5);
    channel.devices.push(device);
    project.channels.push(channel);
    let key = plugin_devices(&project)[0].key;
    let mut rack = Rack::default();
    let info = |value: f64| -> Arc<[suhina_engine::PluginParamInfo]> {
        Arc::from([suhina_engine::PluginParamInfo { id: 3, min: 0.0, max: 1.0, default: 0.5, value }])
    };
    let mut instance = Instance::new(PluginStatus::Running, None, 1);
    instance.param_info = Some(info(0.5));
    rack.instances.insert(key, instance);
    let (mut player, _renderer) = idle_player();
    let devices = plugin_devices(&project);
    let mut notices = Vec::new();
    assert!(rack.sync_player_maps(&project, &devices, &mut player, &mut notices), "the first map is sent");
    rack.instances.get_mut(&key).unwrap().param_info = Some(info(0.75));
    assert!(
        !rack.sync_player_maps(&project, &devices, &mut player, &mut notices),
        "an unmapped parameter's listed value is not graph input"
    );
    assert_eq!(player.plugin_params()[&key][0].value, 0.75, "the snapshot still advances past the unmapped value");
    assert!(
        !rack.sync_player_maps(&project, &devices, &mut player, &mut notices),
        "the same unmapped value does not rebuild lookups on later syncs"
    );
    let mut mapped = project.clone();
    mapped.modulations.push(ModulationMapping {
        source: DeviceId(1),
        target: DeviceId(5),
        slot: 1,
        param: "3".into(),
        min: 0.0,
        max: 1.0,
        bipolar: true,
    });
    let devices = plugin_devices(&mapped);
    rack.instances.get_mut(&key).unwrap().param_info = Some(info(0.9));
    assert!(
        rack.sync_player_maps(&mapped, &devices, &mut player, &mut notices),
        "a mapped parameter's listed value is graph input"
    );
    assert_eq!(player.plugin_params()[&key][0].value, 0.9, "the mapped value reached the engine");
}

/// Modulation echoes do not invalidate a fresh plug-in parameter listing; a manual editor edit
/// does, so the next mapping refreshes the listing.
#[test]
fn modulation_echoes_do_not_make_a_plugin_listing_stale() {
    use suhina_model::{Device, DeviceKind, ModulationMapping, TrackId};
    use suhina_plugins::ParamInfo;

    let mut project = suhina_test_support::ProjectBuilder::new().midi_track(1, "Keys").build_without_ids();
    project.channels[0].devices.push(Device::new("Verb", DeviceKind::Vst3 { id: "ABC".into() }));
    project.channels[0].devices.push(Device::new("LFO", DeviceKind::Builtin("lfo".into())));
    let mut project = suhina_test_support::with_ids(project);
    let plugin_device = project.channels[0].devices[0].id;
    let lfo_device = project.channels[0].devices[1].id;
    project.modulations.push(ModulationMapping {
        source: lfo_device,
        target: plugin_device,
        slot: 1,
        param: "7".into(),
        min: 0.0,
        max: 0.5,
        bipolar: false,
    });
    let mut session = crate::Session::new(project);
    let key = plugin_devices(session.project())[0].key;
    let listed = ParamInfo {
        id: 7,
        name: "Gain".into(),
        group: String::new(),
        min: 0.0,
        max: 1.0,
        default: 0.5,
        value: 0.25,
        text: String::new(),
        steps: 0,
        list: false,
        automatable: true,
        read_only: false,
        hidden: false,
    };
    let fresh = fresh_listing();
    let mut instance = Instance::new(PluginStatus::Running, None, 1);
    instance.list_tried = Some(fresh);
    instance.listed = Some((Arc::from([listed]), Instant::now()));
    instance.param_info =
        Some(Arc::from([suhina_engine::PluginParamInfo { id: 7, min: 0.0, max: 1.0, default: 0.5, value: 0.25 }]));
    session.plugins.instances.insert(key, instance);
    session.modulation_sent.push(crate::devices::SentModulation {
        key,
        id: 7,
        track: TrackId(1),
        device: plugin_device,
        values: vec![0.75],
        idle: 0,
    });
    session.deferred_plugin_edits.push((key, 7, 0.75));
    crate::devices::keep_plugin_params_in_step(&mut session);
    assert_eq!(session.plugins.instances[&key].list_tried, Some(fresh), "a modulation echo keeps the listing fresh");
    session.deferred_plugin_edits.push((key, 7, 0.5));
    crate::devices::keep_plugin_params_in_step(&mut session);
    assert!(session.plugins.instances[&key].list_tried.is_none(), "a manual editor edit makes the listing stale");
}

/// Ordinary automation-lane echoes do not invalidate a successful mapping listing, so another
/// parameter can be mapped; a real editor edit still makes the listing stale.
#[test]
fn ordinary_lane_echoes_do_not_block_mapping_another_parameter() {
    use serde_json::json;
    use suhina_model::{AutomationLane, AutomationPoint, Device, DeviceKind};
    use suhina_plugins::ParamInfo;

    let param = |id: u32, name: &str, value: f64| ParamInfo {
        id,
        name: name.into(),
        group: String::new(),
        min: 0.0,
        max: 1.0,
        default: 0.5,
        value,
        text: String::new(),
        steps: 0,
        list: false,
        automatable: true,
        read_only: false,
        hidden: false,
    };
    let mut project = suhina_test_support::ProjectBuilder::new().midi_track(1, "Keys").build_without_ids();
    let mut plugin = Device::new("Verb", DeviceKind::Vst3 { id: "ABC".into() });
    plugin.automation.push(AutomationLane {
        param: "7".into(),
        points: vec![AutomationPoint::new(0.0, 0.5)].into(),
        enabled: true,
    });
    project.channels[0].devices.push(plugin);
    project.channels[0].devices.push(Device::new("LFO", DeviceKind::Builtin("lfo".into())));
    let project = suhina_test_support::with_ids(project);
    let mut session = crate::Session::new(project);
    let (player, _renderer) = idle_player();
    session.attach_player(player);
    let key = plugin_devices(session.project())[0].key;
    let mut instance = Instance::new(PluginStatus::Running, None, 1);
    instance.listed = Some((Arc::from([param(7, "Gain A", 0.5), param(9, "Gain B", 0.25)]), Instant::now()));
    instance.list_tried = Some(fresh_listing());
    instance.param_info = Some(Arc::from([
        suhina_engine::PluginParamInfo { id: 7, min: 0.0, max: 1.0, default: 0.5, value: 0.5 },
        suhina_engine::PluginParamInfo { id: 9, min: 0.0, max: 1.0, default: 0.5, value: 0.25 },
    ]));
    session.plugins.instances.insert(key, instance);

    let map_b = |session: &mut crate::Session| {
        session.execute("lfo.map", &json!({ "track": 1, "device": 1, "slot": 1, "target": 0, "param": "9" }))
    };
    let error = map_b(&mut session).expect_err("mapping B asks for a fresh listing");
    assert!(error.message().contains("listing its parameters in the background"), "{}", error.message());
    let instance = session.plugins.instances.get_mut(&key).expect("instance");
    start_mapping_read(instance);
    instance.list_done(
        Some(vec![param(7, "Gain A", 0.5), param(9, "Gain B", 0.75)]),
        Instant::now(),
        &Default::default(),
    );
    let fresh = session.plugins.instances[&key].list_tried;
    for _ in 0..3 {
        session.deferred_plugin_edits.push((key, 7, 0.5));
        crate::devices::keep_plugin_params_in_step(&mut session);
        assert_eq!(session.plugins.instances[&key].list_tried, fresh, "lane echoes keep the listing fresh");
        assert!(
            session.plugins.instances[&key].mapping_listing.is_some_and(|request| request.ready),
            "the fresh mapping listing survives lane echoes"
        );
    }
    map_b(&mut session).expect("map B after lane echoes");
    let stored = session.project().channels[0].devices[0].params.iter().find(|p| p.id == "9").map(|p| p.value);
    assert_eq!(stored, Some(0.75), "B's fresh value becomes its stored base");
    assert!(
        session
            .project()
            .modulations
            .iter()
            .any(|m| m.target == session.project().channels[0].devices[0].id && m.param == "9"),
        "the mapping was added"
    );

    session.deferred_plugin_edits.push((key, 7, 0.6));
    crate::devices::keep_plugin_params_in_step(&mut session);
    assert!(session.plugins.instances[&key].list_tried.is_none(), "a manual editor edit still makes the listing stale");
}

/// A frozen track's Faust plug-in has no catalog entry: its background listing probe launches
/// the source spec in its own host group, while a relative path stays refused as it is live.
#[test]
fn a_frozen_faust_plug_in_probes_with_its_source_spec() {
    use suhina_model::{Channel, ChannelId, Track, TrackId};

    let make = |path: &str| {
        let mut project = Project::default();
        let mut track = Track::new(TrackId(1), "Keys");
        track.content.notes = true;
        track.channel = Some(ChannelId(1));
        track.frozen = true;
        let mut channel = Channel::new(ChannelId(1), "Keys");
        channel.devices.push(Device::new("Faust", DeviceKind::Faust { path: path.into() }));
        project.tracks.push(track);
        project.channels.push(channel);
        project
    };
    let mut rack = Rack::default();
    rack.set_env(Arc::new(PluginEnv::new(Catalog::default(), PathBuf::from("no-such-host"))));
    rack.sample_rate = 48_000;
    let source = std::env::temp_dir().join("gain.dsp");
    let absolute = make(&source.display().to_string());
    let key = plugin_devices(&absolute)[0].key;
    let (launch, _) = rack.resting_probe_launch(&absolute, key).expect("an absolute Faust source launches");
    let spec = format!("faust:{}", source.display());
    assert_eq!(launch.plugin, spec);
    assert_eq!(launch.group.as_deref(), Some(spec.as_str()), "the source groups its host process");
    let relative = make("gain.dsp");
    let key = plugin_devices(&relative)[0].key;
    assert!(rack.resting_probe_launch(&relative, key).is_none(), "a relative Faust source is not launched");
}

#[test]
fn parameter_presets_prefer_vst2_unless_a_valid_opener_was_saved() {
    use suhina_plugins::preset_file::PresetType;
    let catalog = Catalog::from_json(&serde_json::json!({"version": 7, "entries": [
        {"path": "test:vst2", "modified": 1, "size": 1, "plugins": [{"id": "73796C31", "name": "Synth"}]},
        {"path": "test:vst3", "modified": 1, "size": 1, "plugins": [{"id": "56535473796C3173796E746800000000", "name": "Synth"}]}
    ]}).to_string());
    let mut env = PluginEnv::new(catalog, PathBuf::new());
    let kind = PresetType::Vst2(0x7379_6C31);
    env.presets.insert(kind.key(), "missing".into());
    assert_eq!(env.preset_plugin(kind, false).unwrap().format(), "vst3");
    assert_eq!(env.preset_plugin(kind, true).unwrap().format(), "vst2");
    env.presets.insert(kind.key(), "test:vst3".into());
    assert_eq!(env.preset_plugin(kind, true).unwrap().format(), "vst3");
}
