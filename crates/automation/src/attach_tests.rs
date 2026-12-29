// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;

#[tokio::test]
async fn disabling_access_cancels_an_unfinished_handshake_even_after_reenable() {
    let (events, received) = mpsc::channel();
    let shared = Arc::new(Shared { connections: Mutex::new(HashMap::new()), events, wake: Arc::new(|| {}) });
    let (enabled, access) = watch::channel(true);
    let (_client, stream) = tokio::io::duplex(4096);
    let handshake = serve_agent(1, Box::new(stream), mpsc::channel().0, shared.clone(), access);
    tokio::pin!(handshake);
    tokio::select! {
        biased;
        () = &mut handshake => panic!("handshake should wait for the client"),
        () = std::future::ready(()) => {}
    }
    enabled.send(false).unwrap();
    enabled.send(true).unwrap();
    tokio::select! {
        biased;
        () = &mut handshake => {}
        () = std::future::ready(()) => panic!("old handshake survived access revocation"),
    }
    assert!(received.try_recv().is_err());
    assert!(shared.connections().is_empty());
}

#[tokio::test]
async fn reenable_discards_an_already_waiting_connection() {
    let (enabled, mut access) = watch::channel(true);
    enabled.send(false).unwrap();
    enabled.send(true).unwrap();
    assert_eq!(accept_while_enabled(&mut access, std::future::ready(1)).await, None);
    assert_eq!(accept_while_enabled(&mut access, std::future::ready(2)).await, Some(2));
}

fn test_endpoints() -> (AppEndpoints, watch::Receiver<bool>, Arc<Notify>) {
    let (job_sender, jobs) = mpsc::channel();
    let (events_tx, events) = mpsc::channel();
    let (enabled, access) = watch::channel(true);
    let wake = Arc::new(Notify::new());
    let signal = wake.clone();
    let app = AppEndpoints {
        runtime: tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap(),
        shared: Arc::new(Shared {
            connections: Mutex::new(HashMap::new()),
            events: events_tx,
            wake: Arc::new(move || signal.notify_one()),
        }),
        jobs,
        job_sender,
        pending: Default::default(),
        events,
        opens: mpsc::channel().1,
        enabled,
    };
    (app, access, wake)
}

#[test]
fn revocation_blocks_queued_edits_and_cleans_up_pending_work_once() {
    enum Revoke {
        Disconnect,
        Disable,
        Reapprove,
    }
    for revoke in [Revoke::Disconnect, Revoke::Disable, Revoke::Reapprove] {
        let (app, _access, wake) = test_endpoints();
        let connect = |id| {
            let (sender, consent) = watch::channel(Consent::Allowed);
            app.shared
                .connections()
                .insert(id, Connection { client: "test".into(), consent: sender, end: Arc::new(Notify::new()) });
            AppHost { jobs: app.job_sender.clone(), wake: app.shared.wake.clone(), consent }
        };
        let host = connect(1);
        let other = connect(2);
        let mut projects = Projects::new();
        projects.add(suhina_session::Session::new(suhina_session::blank_project()), None).unwrap();
        let snapshot = |projects: &mut Projects| {
            let session = projects.session_mut(None).unwrap();
            (session.project().clone(), session.undo_steps())
        };
        let before = snapshot(&mut projects);
        let add_track =
            |projects: &mut Projects| projects.execute("track.add", &json!({"kind":"audio"})).map_err(String::from);
        let (events, observed) = mpsc::channel();
        let worker = host.clone();
        let pending = app.runtime.spawn(async move {
            worker
                .poll(move |_, cancelled| {
                    events.send(cancelled).unwrap();
                    cancelled.then_some(Err::<(), _>("released".into()))
                })
                .await
        });
        app.runtime.block_on(wake.notified());
        assert_eq!(app.run_jobs(&mut projects), 1);
        assert!(!observed.try_recv().unwrap());
        // Drain the frame wake before waiting for the second job.
        app.runtime.block_on(wake.notified());
        let edit = app.runtime.spawn(async move { host.run(add_track).await });
        app.runtime.block_on(wake.notified());
        match revoke {
            Revoke::Disable => {
                app.set_enabled(false);
                app.set_enabled(true);
            }
            Revoke::Disconnect => app.disconnect(1),
            Revoke::Reapprove => {
                app.reask_allowed();
                app.answer(1, true);
            }
        }
        // Neither response future has been dropped.
        assert_eq!(app.run_jobs(&mut projects), 2);
        assert_eq!(app.run_jobs(&mut projects), 0);
        assert!(observed.try_recv().unwrap());
        assert_eq!(app.runtime.block_on(pending).unwrap().unwrap_err(), "released");
        assert_eq!(app.runtime.block_on(edit).unwrap().unwrap_err(), "the request was cancelled");
        assert_eq!(snapshot(&mut projects), before);
        if matches!(revoke, Revoke::Disconnect) {
            let allowed = app.runtime.spawn(async move { other.run(add_track).await });
            app.runtime.block_on(wake.notified());
            assert_eq!(app.run_jobs(&mut projects), 1);
            app.runtime.block_on(allowed).unwrap().unwrap();
            assert_eq!(snapshot(&mut projects).0.tracks.len(), before.0.tracks.len() + 1);
        }
    }
}

#[test]
fn stale_approval_cannot_revive_one_of_two_same_name_clients() {
    let (app, access, wake) = test_endpoints();
    // With the runtime paused between calls, cleanup cannot race the late answer.
    let _clients = [1, 2].map(|id| {
        app.runtime.block_on(async {
            let (mut client, server) = tokio::io::duplex(65536);
            let session = tokio::spawn(serve_agent(
                id,
                Box::new(server),
                app.job_sender.clone(),
                app.shared.clone(),
                access.clone(),
            ));
            let hello = json!({"jsonrpc":"2.0","method":"initialize","id":1,"params":{
                "protocolVersion":"2025-06-18","clientInfo":{"name":"same","version":"1"},"capabilities":{}}});
            client.write_all(format!("{hello}\n").as_bytes()).await.unwrap();
            client.write_all(b"{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n").await.unwrap();
            tokio::select! {
                () = wake.notified() => {}
                result = session => panic!("session ended before approval: {result:?}"),
            }
            assert!(matches!(app.events.try_recv(), Ok(AppEvent::Ask { connection, .. }) if connection == id));
            app.answer(id, true);
            client
        })
    });
    assert_eq!(app.connected().len(), 2);
    app.disconnect(1);
    app.answer(1, true);
    assert_eq!(app.connected().iter().map(|row| row.0).collect::<Vec<_>>(), vec![2]);
    app.answer(2, false);
    app.answer(2, true);
    assert!(app.connected().is_empty());
}
