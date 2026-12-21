// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! One speculative render for the currently visible clip editor.

use super::{App, ClipId, DeviceId, ProjectId, TrackId};
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU8, Ordering},
    mpsc,
};
use std::time::{Duration, Instant};

const QUIET: Duration = Duration::from_millis(750);
const FAILED: u8 = 101;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Target {
    project: ProjectId,
    track: TrackId,
    clip: ClipId,
    device: DeviceId,
    stamp: (u64, u64, u64, u64),
}

struct Work {
    cancel: Arc<AtomicBool>,
    progress: Arc<AtomicU8>,
    result: mpsc::Receiver<Option<suhina_session::AraCache>>,
}

impl Drop for Work {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

#[derive(Default)]
pub(super) struct Cache {
    target: Option<Target>,
    since: Option<Instant>,
    work: Option<Work>,
    outdated: bool,
    retiring: Option<Work>,
}

impl Cache {
    fn reset(&mut self, target: Option<Target>, now: Instant) {
        self.outdated = self.target.zip(target).is_some_and(|(a, b)| {
            a.project == b.project && a.track == b.track && a.clip == b.clip && a.device == b.device
        });
        if let Some(work) = self.work.take() {
            work.cancel.store(true, Ordering::Relaxed);
            self.retiring = Some(work);
        }
        self.target = target;
        self.since = target.map(|_| now);
    }

    pub(super) fn status(&self, track: TrackId, clip: ClipId) -> Option<(DeviceId, String)> {
        let target = self.target.filter(|t| t.track == track && t.clip == clip)?;
        let text = match self.work.as_ref().map(|w| w.progress.load(Ordering::Acquire)) {
            Some(100) => "Ready".into(),
            Some(FAILED) => return None,
            Some(u8::MAX) => "Preparing…".into(),
            Some(n) => format!("Rendering {n}%"),
            None if self.outdated => "Outdated".into(),
            None => return None,
        };
        Some((target.device, text))
    }

    /// Hand off the same worker if the user requests its result before it finishes.
    pub(super) fn claim(
        &mut self,
        project: ProjectId,
        track: TrackId,
        clip: ClipId,
        device: Option<DeviceId>,
        progress: &mut Arc<AtomicU8>,
    ) -> Option<impl FnOnce() -> Option<suhina_session::AraCache> + use<>> {
        let target = self.target?;
        if (target.project, target.track, target.clip, Some(target.device)) != (project, track, clip, device) {
            self.reset(None, Instant::now());
            return None;
        }
        let work = self.work.take()?;
        self.target = None;
        if work.progress.load(Ordering::Acquire) == FAILED {
            return None;
        }
        *progress = work.progress.clone();
        Some(move || work.result.recv().ok().flatten())
    }
}

impl App {
    fn visible_ara_target(&self) -> Option<Target> {
        let (track, clip, device) = self.ara_told?;
        let session = self.session()?;
        if !self.detail_open || clip == ClipId::NONE || session.source().is_none() {
            return None;
        }
        let at = session.project().channel_of_track(track)?.devices.iter().position(|d| d.id == device)?;
        Some(Target {
            project: self.projects.active()?,
            track,
            clip,
            device,
            stamp: session.ara_cache_stamp(track, at)?,
        })
    }

    pub(super) fn poll_ara_cache(&mut self, ctx: &egui::Context) {
        if self.rendering_ara.is_some() {
            return;
        }
        let now = Instant::now();
        let target = self.visible_ara_target();
        let busy = self.export.is_some()
            || self.session().is_some_and(|s| {
                s.is_recording() || s.records_arrangement() || s.player().is_some_and(|p| p.monitor().running())
            });
        let cache = &mut self.ara_cache;
        if cache.target != target {
            cache.reset(target, now);
        }
        if let Some(work) = &cache.retiring {
            if matches!(work.result.try_recv(), Err(mpsc::TryRecvError::Empty)) {
                ctx.request_repaint_after(Duration::from_millis(100));
                return;
            }
            cache.retiring = None;
        }
        let Some(t) = target else { return };
        if let Some(work) = &cache.work {
            let percent = work.progress.load(Ordering::Acquire);
            if matches!(percent, 100 | FAILED) {
                return;
            }
            if busy {
                cache.reset(None, now);
            }
            ctx.request_repaint_after(Duration::from_millis(100));
            return;
        }
        if busy {
            cache.since = Some(now);
            return;
        }
        let Some(since) = cache.since else { return };
        let left = QUIET.saturating_sub(now.duration_since(since));
        if !left.is_zero() {
            ctx.request_repaint_after(left);
            return;
        }
        cache.since = None;
        let Ok(session) = self.projects.session_mut(Some(t.project)) else { return };
        let Some(at) =
            session.project().channel_of_track(t.track).and_then(|c| c.devices.iter().position(|d| d.id == t.device))
        else {
            return;
        };
        let Ok(job) = session.prepare_ara_cache(t.track, t.clip, at) else { return };
        let (send, result) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let progress = Arc::new(AtomicU8::new(u8::MAX));
        let work = Work { cancel: cancel.clone(), progress: progress.clone(), result };
        if std::thread::Builder::new()
            .name("suhina-ara-cache".into())
            .spawn(move || {
                let cached = job.prefetch(cancel, |n| progress.store(n, Ordering::Relaxed));
                let finished = if cached.is_some() { 100 } else { FAILED };
                let _ = send.send(cached);
                progress.store(finished, Ordering::Release);
            })
            .is_ok()
        {
            cache.work = Some(work);
            ctx.request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target() -> Target {
        Target { project: ProjectId(1), track: TrackId(1), clip: ClipId(2), device: DeviceId(3), stamp: (0, 0, 0, 0) }
    }

    #[test]
    fn ara_cache_a_new_edit_cancels_the_old_render() {
        let mut cache = Cache::default();
        let mut t = target();
        let now = Instant::now();
        cache.reset(Some(t), now);
        let cancel = Arc::new(AtomicBool::new(false));
        let (_send, result) = mpsc::channel();
        cache.work = Some(Work { cancel: cancel.clone(), progress: Arc::new(AtomicU8::new(42)), result });
        assert_eq!(cache.status(t.track, t.clip).unwrap().1, "Rendering 42%");
        t.stamp.2 += 1;
        cache.reset(Some(t), now + QUIET);
        assert!(cancel.load(Ordering::Relaxed));
        assert_eq!(cache.status(t.track, t.clip).unwrap().1, "Outdated");
        assert!(cache.status(t.track, ClipId(5)).is_none());
    }

    #[test]
    fn ara_cache_foreground_claim_continues_the_same_work() {
        let mut cache = Cache::default();
        let t = target();
        cache.reset(Some(t), Instant::now());
        let cancel = Arc::new(AtomicBool::new(false));
        let (send, result) = mpsc::channel();
        let progress = Arc::new(AtomicU8::new(55));
        cache.work = Some(Work { cancel: cancel.clone(), progress: progress.clone(), result });
        let mut shown = Arc::new(AtomicU8::new(0));
        let take = cache.claim(t.project, t.track, t.clip, Some(t.device), &mut shown).unwrap();
        assert!(!cancel.load(Ordering::Relaxed));
        assert!(Arc::ptr_eq(&shown, &progress));
        send.send(None).unwrap();
        assert!(take().is_none());
    }
}
