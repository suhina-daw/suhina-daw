// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The detail area under or beside the views: the selected track's devices, the clip's piano roll, and the editors of plug-ins and ARA.

use super::*;

/// How soon a second Escape must follow the first to count as Escape twice, in seconds.
const DOUBLE_ESCAPE: f64 = 0.45;

/// The stable id of the device at `device` in `track`'s chain.
pub(super) fn device_id_at(session: &Session, track: TrackId, device: usize) -> Option<DeviceId> {
    session.project().channel_of_track(track)?.devices.get(device).map(|d| d.id)
}

/// The current index in `track`'s chain of the device with `device`'s id.
pub(super) fn device_index_of(session: &Session, track: TrackId, device: DeviceId) -> Option<usize> {
    session.project().channel_of_track(track)?.devices.iter().position(|d| d.id == device)
}

/// Stores the sample read heads `state` published for a Sampler panel. A busy publication leaves
/// the last coherent positions in place until the audio thread finishes writing the table.
pub(super) fn store_sample_positions(ctx: &egui::Context, id: egui::Id, state: suhina_engine::SamplePositions) {
    let positions = match state {
        suhina_engine::SamplePositions::Positions(positions) => positions,
        suhina_engine::SamplePositions::Absent => [None; 32],
        suhina_engine::SamplePositions::Busy => return,
    };
    ctx.data_mut(|d| d.insert_temp(id.with("position"), positions));
}

/// Only the assigned host may open here. A missing report means it is still loading.
pub(super) fn ara_editor(
    session: &Session,
    track: TrackId,
    clip: ClipId,
    mut editors: impl Iterator<Item = (usize, bool)>,
) -> Option<(TrackId, ClipId, usize, bool)> {
    let first = editors.next()?;
    let owner = session.clip_ara_device(track, clip)?;
    let (_, open) = std::iter::once(first).chain(editors).find(|(device, _)| *device == owner)?;
    Some((track, clip, owner, open))
}

impl App {
    /// A double-click on a track (an Arrangement header, a Launcher column's name or channel
    /// strip, Main's header or strip) selects it and shows its devices, opening the detail area; a clip selected on
    /// another track is no longer selected (`docs/spec/ui-clip-editor.md` › Where it opens).
    pub(super) fn devices_asked(&mut self) {
        let before = (self.track_devices, self.detail_showing, self.detail_open);
        if let Some(track) = self.arrangement.open_devices.take() {
            if self.arrangement.selected_clip().is_some_and(|(t, _)| t != track) {
                self.arrangement.clear_selected_clip();
            }
            if self.arrangement.selected_tracks.first() != Some(&track) {
                self.arrangement.selected_tracks = vec![track];
            }
            self.show_devices();
            self.track_devices = true;
        }
        if let Some(track) = self.view.open_devices.take() {
            self.view.selected = Some(track);
            if self.view.selected_slot.is_some_and(|(t, _)| t != track) {
                self.view.selected_slot = None;
            }
            self.show_devices();
            self.track_devices = true;
        }
        // A click anywhere on a track that is not a clip shows its devices too, the selection
        // as the click left it (#950). A hidden detail area stays hidden: opening it under the
        // pointer would move what a double-click's second click lands on.
        let clicked =
            std::mem::take(&mut self.arrangement.devices_clicked) | std::mem::take(&mut self.view.devices_clicked);
        // A header's click gives the edit keys to its tracks: a device picked before lets go, so
        // Delete removes the tracks, not that device.
        if clicked && self.track_keys_on() {
            self.selected_device = None;
            self.device_picks.clear();
        }
        // A click on a track keeps what the area shows: the devices view follows the track, the
        // clip view stays the clip view ("No clip selected" without one). A double-click on a
        // header shows its devices (above).

        // The editor shown (a double-click on a clip, the Clip part of the switch, a menu's Show
        // editor): the clip is in the detail area again.
        if self.detail_showing == detail_view::Showing::Clip {
            self.track_devices = false;
        }
        // This runs after the frame's detail area was drawn: what it changed is drawn next frame,
        // asked for at once rather than left to the next input.
        if (self.track_devices, self.detail_showing, self.detail_open) != before {
            self.detail_redraw = true;
        }
    }

    /// Publishes the detail area's state for a controller's Detail View and Clip/Device View
    /// LEDs, at the end of the frame after its actions and detail changes have settled.
    pub(super) fn publish_view_state(&mut self) {
        let state = suhina_session::ViewState {
            detail_open: self.detail_open,
            detail_devices: self.detail_open && self.detail_showing == detail_view::Showing::Devices,
        };
        if let Ok(session) = self.projects.session_mut(None) {
            session.set_view_state(state);
        }
    }

    /// Opens the selected clip's editor as a double-click on the clip does (the next frame shows
    /// it, opening a hidden detail area). For tests, whose frames are too far apart for a double-click.
    pub fn open_selected_clip(&mut self) {
        match self.shown {
            View::Arrangement => self.arrangement.clip_opened = true,
            View::Session => self.view.clip_opened = true,
        }
    }

    /// Shows the selected clip in its editor, switching to the view it sits in and opening the
    /// detail area when it was hidden (`view.clip`): a Launcher clip opens in the Launcher, an
    /// arrangement clip in the Arrangement.
    pub(super) fn show_clip_editor(&mut self) {
        let Some((track, clip)) = self.session().and_then(Session::selected_clip) else { return };
        let Some(place) = self.session().and_then(|session| session.project().clip_place(clip)) else { return };
        match place {
            suhina_engine::model::ClipPlace::Slot { column, slot } => {
                let Some(slot_track) = self
                    .session()
                    .and_then(|session| session.project().launcher.columns.get(column).map(|column| column.track))
                else {
                    return;
                };
                self.shown = View::Session;
                self.view.select_slot(slot_track, slot);
                self.view.clip_opened = true;
            }
            suhina_engine::model::ClipPlace::Lane { .. } => {
                self.shown = View::Arrangement;
                self.arrangement.select_clip(track, clip);
                self.arrangement.clip_opened = true;
            }
        }
        self.show_editor();
        self.detail_showing = detail_view::Showing::Clip;
        self.track_devices = false;
        self.clip_opened = true;
    }

    /// Selects `track` (Main too) and shows its devices, opening the detail area: after a device
    /// was dropped on it (#950).
    pub(super) fn show_devices_of(&mut self, track: TrackId) {
        self.select_tracks(vec![track]);
        self.show_devices();
    }

    /// Shows the shown track's devices in the detail area, opening it when it is hidden.
    pub(super) fn show_devices(&mut self) {
        self.detail_showing = detail_view::Showing::Devices;
        self.show_editor();
    }

    /// The Clip / Devices switch's key and menu entry, for a clip with an editor: the other part,
    /// or the devices when the detail area is hidden, which opens it.
    pub(super) fn toggle_devices(&mut self) {
        if self.piano_clip(self.shown_clip()).is_none()
            && self.ara_clip().is_none()
            && self.audio_clip(self.shown_clip()).is_none()
        {
            return;
        }
        self.detail_showing = match self.detail_showing {
            detail_view::Showing::Clip => detail_view::Showing::Devices,
            _ if !self.detail_open => detail_view::Showing::Devices,
            detail_view::Showing::Devices => detail_view::Showing::Clip,
        };
        self.show_editor();
    }

    /// The shown clip when its editor is a plug-in that edits clips (ARA, ADR 0033): an
    /// arrangement audio clip whose track runs such a plug-in. Its track, id and the plug-in's
    /// index in the track's chain.
    pub(super) fn ara_clip(&mut self) -> Option<(TrackId, ClipId, usize)> {
        let ClipRef::Arrangement(track, clip) = self.shown_clip()? else { return None };
        if self.piano_clip(Some(ClipRef::Arrangement(track, clip))).is_some() || !self.clip_uses_ara(track, clip) {
            return None;
        }
        let device = self.session()?.clip_ara_device(track, clip)?;
        Some((track, clip, device))
    }

    /// Whether `clip` on `track` plays through an ARA plug-in: it names one of its channel's clip
    /// hosts, or the track has none and its ARA plug-in is one from before clips named their own,
    /// which edits all of them (#990).
    pub(super) fn clip_uses_ara(&self, track: TrackId, clip: ClipId) -> bool {
        self.session().is_some_and(|s| {
            let p = s.project();
            p.clip_hosts(track).is_empty()
                || p.arrangement
                    .lanes
                    .iter()
                    .filter(|l| l.track == Some(track))
                    .flat_map(|l| &l.clips)
                    .any(|c| c.id == clip && (p.clip_host_of(track, c).is_some() || !c.audio.ara_stages.is_empty()))
        })
    }

    pub(super) fn end_other_ara_preview(&mut self, keep: Option<(TrackId, ClipId, usize)>) {
        if self.session().and_then(Session::ara_preview).is_some_and(|target| Some(target) != keep)
            && let Ok(session) = self.projects.session_mut(None)
            && let Err(e) = session.listen_ara(None)
        {
            self.status = Status::Error(e.message().to_owned());
        }
    }

    pub(super) fn start_ara_render(&mut self, track: TrackId, clip: ClipId, selected: Option<usize>, spec: &str) {
        if self.rendering_ara.is_some() {
            self.status = Status::Hint("An ARA render is already running".into());
            return;
        }
        let Some(project) = self.projects.active() else { return };
        self.end_other_ara_preview(None);
        let source = self
            .session()
            .and_then(|s| {
                let at = selected.or_else(|| s.clip_ara_device(track, clip))?;
                Some(s.project().channel_of_track(track)?.devices.get(at)?.name.clone())
            })
            .unwrap_or_else(|| "ARA".to_owned());
        let destination = (!spec.is_empty()).then(|| {
            self.session()
                .and_then(|s| s.ara_plugins().into_iter().find(|(_, id)| id == spec).map(|(name, _)| name))
                .unwrap_or_else(|| "ARA editor".to_owned())
        });
        let progress = std::sync::Arc::new(std::sync::atomic::AtomicU8::new(u8::MAX));
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let work = AraWork::Opening { spec: spec.to_owned(), announced: false };
        let request = RenderingAra { project, track, clip, progress, cancel, source, destination, work };
        if let Some(name) = &request.destination {
            self.status = Status::Hint(format!("Opening {name}… · Preparing {}", request.source));
            self.detail_showing = detail_view::Showing::Clip;
            self.show_editor();
            self.rendering_ara = Some(request);
            self.detail_redraw = true;
        } else {
            self.begin_ara_render(request, selected, spec);
        }
    }

    /// Asks the editor for its edit first; the render starts on the frame its answer comes
    /// ([`App::poll_ara_read`]). The window thread never waits for the editor's host: a host
    /// placing an embedded editor waits for this thread, so both would stand still.
    fn begin_ara_render(&mut self, mut request: RenderingAra, selected: Option<usize>, spec: &str) {
        request.work = AraWork::Reading { spec: spec.to_owned(), selected, answer: None };
        if request.destination.is_none() {
            self.status = Status::Hint("Rendering this ARA stage…".into());
        }
        self.rendering_ara = Some(request);
        self.detail_redraw = true;
    }

    /// One frame of waiting for the editor's edit: asks when the editor is free, and renders
    /// once it answered. Never blocks.
    fn poll_ara_read(&mut self, mut job: RenderingAra, ctx: &egui::Context) {
        let AraWork::Reading { spec, selected, answer } = &mut job.work else { return };
        let selected = *selected;
        if answer.is_none() {
            match self
                .projects
                .session_mut(Some(job.project))
                .and_then(|s| s.read_ara_editor(job.track, job.clip, selected))
            {
                Ok(read) => *answer = read,
                Err(e) => {
                    self.status = Status::Error(e.message().to_owned());
                    return;
                }
            }
        }
        let read = match answer.as_ref().map(std::sync::mpsc::Receiver::try_recv) {
            None | Some(Err(std::sync::mpsc::TryRecvError::Empty)) => None,
            Some(Ok(capture)) => Some(capture),
            Some(Err(std::sync::mpsc::TryRecvError::Disconnected)) => Some(None),
        };
        match read {
            None => {
                self.show_ara_progress(&job);
                self.rendering_ara = Some(job);
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
            }
            Some(Some(capture)) => {
                let spec = std::mem::take(spec);
                self.render_ara_capture(job, selected, &spec, capture);
                ctx.request_repaint();
            }
            Some(None) => {
                self.status = Status::Error(format!("{} did not give its edit; try again", job.source));
            }
        }
    }

    fn show_ara_progress(&mut self, job: &RenderingAra) {
        if self.projects.active() != Some(job.project) {
            return;
        }
        let target = job.destination.as_ref().map(|n| format!(" → {n}")).unwrap_or_default();
        let stage = match job.progress.load(std::sync::atomic::Ordering::Relaxed) {
            u8::MAX => "Preparing".to_owned(),
            100 => "Saving WAV".to_owned(),
            n => format!("Rendering {n}%"),
        };
        self.status = Status::Hint(format!("{stage} · {}{target}", job.source));
    }

    fn render_ara_capture(
        &mut self,
        mut request: RenderingAra,
        selected: Option<usize>,
        spec: &str,
        capture: suhina_session::AraCapture,
    ) {
        let job = self
            .projects
            .session_mut(Some(request.project))
            .and_then(|s| s.prepare_ara_render(request.track, request.clip, selected, spec.to_owned(), capture));
        let job = match job {
            Ok(job) => job,
            Err(e) => {
                self.status = Status::Error(e.message().to_owned());
                return;
            }
        };
        let device = selected
            .or_else(|| self.session()?.clip_ara_device(request.track, request.clip))
            .and_then(|device| device_id_at(self.session()?, request.track, device));
        let pending = self.ara_cache.claim(request.project, request.track, request.clip, device, &mut request.progress);
        let published = request.progress.clone();
        let cancel = request.cancel.clone();
        let (send, receive) = std::sync::mpsc::channel();
        match std::thread::Builder::new().name("suhina-ara-render".into()).spawn(move || {
            let cached = pending.and_then(|take| take());
            published.store(u8::MAX, std::sync::atomic::Ordering::Relaxed);
            let _unheard = send.send(job.render_cached_cancellable(cached, Some(cancel), |n| {
                published.store(n, std::sync::atomic::Ordering::Relaxed)
            }));
        }) {
            Ok(_) => {
                request.work = AraWork::Rendering(receive);
                if request.destination.is_none() {
                    self.status = Status::Hint("Rendering this ARA stage…".into());
                }
                self.rendering_ara = Some(request);
            }
            Err(e) => self.status = Status::Error(e.to_string()),
        }
    }

    /// Stops a render of a project that was switched away from or closed, before its worker
    /// writes a WAV or its completion reaches the active project's status.
    pub(super) fn cancel_ara_render(&mut self) {
        if let Some(job) = self.rendering_ara.take() {
            job.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    }

    pub(super) fn poll_ara_render(&mut self, ctx: &egui::Context) {
        if self
            .rendering_ara
            .as_ref()
            .is_some_and(|job| self.projects.active() != Some(job.project) || self.projects.get(job.project).is_none())
        {
            self.cancel_ara_render();
        }
        let Some(mut job) = self.rendering_ara.take() else { return };
        let receive = match &mut job.work {
            AraWork::Opening { spec, announced } => {
                if self.projects.active() != Some(job.project) {
                    return;
                }
                if *announced {
                    let spec = std::mem::take(spec);
                    self.begin_ara_render(job, None, &spec);
                } else {
                    *announced = true;
                    self.rendering_ara = Some(job);
                }
                ctx.request_repaint();
                return;
            }
            AraWork::Reading { .. } => {
                self.poll_ara_read(job, ctx);
                return;
            }
            AraWork::Rendering(receive) => receive,
        };
        let result = match receive.try_recv() {
            Ok(result) => result,
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                self.show_ara_progress(&job);
                self.rendering_ara = Some(job);
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
                return;
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => Err("The ARA render stopped".into()),
        };
        match result
            .and_then(|render| self.projects.apply_ara_render(job.project, render).map_err(|e| e.message().to_owned()))
        {
            Ok(()) => {
                if self.projects.active() == Some(job.project)
                    && self.shown_clip() == Some(ClipRef::Arrangement(job.track, job.clip))
                {
                    self.detail_showing = detail_view::Showing::Clip;
                    self.show_editor();
                    self.ara_opened = None;
                    self.ara_armed = Some((job.track, job.clip));
                }
                self.status = Status::Done(match job.destination {
                    Some(name) => format!("Rendered {} for {name}", job.source),
                    None => "ARA stage rendered".into(),
                });
            }
            Err(e) => self.status = Status::Error(e),
        }
    }

    /// Opening a tab is navigation. Only a new stage needs a new audio source.
    pub(super) fn open_ara_in(&mut self, spec: &str) {
        if let Some((track, id, owner)) = self.ara_clip()
            && let Some(session) = self.session()
        {
            let owner_spec = session.device_spec(track, owner);
            let existing = session
                .ara_tabs(track, id)
                .into_iter()
                .find(|(i, _, _)| session.device_spec(track, *i).as_deref() == Some(spec));
            // Already the clip's live editor (or its printed stage): merely open/navigate it.
            let in_clip = existing.as_ref().is_some_and(|(device, _, _)| {
                owner_spec.as_deref() == Some(spec)
                    || session.ara_chain(track, id).iter().any(|(at, _, _)| at == device)
            });
            if in_clip && let Some((device, _, _)) = existing {
                self.focus_ara_stage(track, id, device);
                self.detail_showing = detail_view::Showing::Clip;
                self.show_editor();
                return;
            }
            // An existing editor on the track that belongs to other clips: the clip plays through
            // it from now on (`clip.setAra`), rather than showing another clip that uses it.
            if existing.is_some() {
                self.add_ara_plugin(Some(spec));
                return;
            }
            if session.project().clip(id).is_some_and(|c| c.ara.is_some()) {
                self.start_ara_render(track, id, None, spec);
                return;
            }
        }
        self.add_ara_plugin(Some(spec));
    }

    pub(super) fn focus_ara_stage(&mut self, track: TrackId, id: ClipId, device: usize) {
        let Some(project) = self.projects.active() else { return };
        let Some(device_id) = self.session().and_then(|s| device_id_at(s, track, device)) else { return };
        let clip = self.session().and_then(|s| s.ara_target(track, id, device)).unwrap_or(id);
        if clip != id && self.shown == View::Arrangement {
            self.arrangement.select_clip(track, clip);
        }
        self.ara_stage = Some((project, track, clip, device_id));
        self.ara_armed = Some((track, clip));
        self.ara_opened = None;
        self.ara_was_open = None;
        self.ara_open_asked = None;
    }

    /// Opens the selected clip in its track's plug-in that edits clips (ARA): the detail area
    /// shows the clip with the plug-in's editor in it, and the plug-in shows that clip.
    pub(super) fn open_ara_editor(&mut self) {
        let Some((track, clip, device)) = self.ara_clip() else {
            self.add_ara_plugin(None);
            return;
        };
        self.detail_showing = detail_view::Showing::Clip;
        self.show_editor();
        if let Ok(session) = self.projects.session_mut(None) {
            session.select_ara_clip(track, Some(clip));
        }
        self.ara_told = self.session().and_then(|s| device_id_at(s, track, device).map(|id| (track, clip, id)));
        self.ara_opened = None;
        let open = self.session_mut_report(track, device).is_some_and(|r| r.editor_open);
        if !open {
            self.run(&Action::new("device.openEditor", json!({ "track": track.0, "device": device })));
        }
    }

    /// For [`App::open_ara_editor`] when the selected clip plays through no plug-in that edits
    /// clips, and for [`App::open_ara_in`]: the clip plays through `spec`, or without it the
    /// installed one ([`Session::ara_plugin`], Melodyne first), as its track's clip host (added
    /// when the track has none of it), as a host that opens clips in it does. Its editor opens in
    /// the clip's place once it runs with the clip.
    pub(super) fn add_ara_plugin(&mut self, spec: Option<&str>) {
        let Some(ClipRef::Arrangement(track, clip)) = self.shown_clip() else {
            self.status = Status::Hint("Select an audio clip in the Arrangement first".into());
            return;
        };
        if self.piano_clip(Some(ClipRef::Arrangement(track, clip))).is_some() {
            self.status = Status::Hint("A MIDI clip opens in the piano roll; select an audio clip".into());
            return;
        }
        let chosen = match spec {
            Some(spec) => self
                .session()
                .and_then(|s| s.ara_plugins().into_iter().find(|(_, s)| s == spec))
                .or_else(|| Some((spec.to_string(), spec.to_string()))),
            None => self.session().and_then(Session::ara_plugin),
        };
        let Some((name, spec)) = chosen else {
            self.status = Status::Hint(
                "No plug-in that edits clips (such as Melodyne) is installed; Settings › Plug-ins scans for it".into(),
            );
            return;
        };
        self.detail_showing = detail_view::Showing::Clip;
        self.show_editor();
        // It opens on its own once it runs bound to the clips (`detail_area`).
        self.ara_opened = None;
        // The clip plays through it from now on: the track's clip host when it has one, else the
        // installed one becomes it (#990). Its editor opens with the clip once it runs.
        self.run(&Action::new("clip.setAra", json!({ "clips": [{ "clip": clip.0 }], "on": true, "plugin": spec })));
        if !matches!(self.status, Status::Error(_)) {
            self.ara_armed = Some((track, clip));
            self.status = Status::Hint(format!("{name} edits the clip; it opens with the clip when it is ready"));
        }
    }

    /// Draws the detail area where the window's grid puts it, beside or under the view, with its
    /// splitter in the gap between them while its size follows the splitter
    /// (`Window::detail_follows`), and returns what is left for the view. `geometry` is the view's
    /// rectangle, the area's and whether it follows. Its own rules (a track's devices at one height,
    /// the piano roll pulled to the top) set the size the grid gives it next (`detail_shown`).
    pub(super) fn detail_area(&mut self, ui: &mut Ui, actions: &mut Vec<Action>, geometry: (Rect, Rect, bool)) -> Rect {
        let (main, laid, follows) = geometry;
        // The room the view and the detail area share.
        let area = main.union(laid);
        let panel_style = crate::kit::element::WORKSPACE_PANEL.id("panel-detail").attribute("kind", "detail").enter();
        let styled_ui = panel_style.ui(ui);
        // The splitter lies in the gap beside the area: drawn and taking the pointer there too
        // (#1240).
        let splitter =
            if follows { crate::kit::native_css::splitter_between(laid, main, SPLITTER) } else { Rect::NOTHING };
        // The devices column beside a clip's editor is cut from the view's side, so the area
        // draws in the room it shares with the view; its panel clips what it holds (`overflow`).
        let mut styled_ui = styled_ui.clipped_to(area.union(splitter));
        let ui = &mut *styled_ui;
        // The detail view's track-scoped temp state (ARA tab, stage order) is per project.
        detail_view::set_list_project(ui.ctx(), self.projects.active().map_or(0, |project| project.0));
        let stacked = self.settings.device_layout == DeviceLayout::Stack;
        // The piano roll's Focus switch keeps the focus on the clip picked first.
        if self.piano_roll.focus_first
            && let Some(first) = self.arrangement.selected_clips().first().copied()
        {
            self.arrangement.focus_clip(first);
        }
        // What it shows: the selected clip, or the selected track's devices; a track's devices on
        // their own (`track_devices`) stay so with a clip selected, those of the clip's track.
        let (track, clip) = match self.shown {
            View::Session => (self.view.selected, self.view.selected_slot.map(|(t, s)| ClipRef::Slot(t, s))),
            View::Arrangement => (
                self.arrangement.selected_tracks.first().copied(),
                self.arrangement.selected_clip().map(|(t, i)| ClipRef::Arrangement(t, i)),
            ),
        };
        let (track, clip) = if self.track_devices { (clip.map(ClipRef::track).or(track), None) } else { (track, clip) };
        // Where each plug-in on the shown track stands, read first: reading it needs the session
        // itself, building the detail only the project; and an editor embedded in the panel
        // decides how tall the panel is.
        let mut reports = std::collections::HashMap::new();
        if let Some(shown_track) = clip.map(ClipRef::track).or(track)
            && let Ok(session) = self.projects.session_mut(None)
        {
            // Every device's path, inside device groups too.
            let paths: Vec<Vec<usize>> = session.project().channel_of_track(shown_track).map_or_else(Vec::new, |c| {
                suhina_engine::model::walk_devices(&c.devices).into_iter().map(|(path, _)| path).collect()
            });
            for path in paths {
                // Its generated panel follows the parameters it lists (#679).
                session.list_plugin_params_at(shown_track, &path);
                if let Some(report) = session.plugin_report_at(shown_track, &path) {
                    reports.insert((shown_track, path), report);
                }
            }
        }
        // An editor embedded in a panel: the area opens tall enough for it, once, as it opens;
        // after that the user sets the height and the editor is fitted to it (#689). An ARA
        // editor in the clip's place is fitted to the room there instead.
        let ara_tab = (clip.is_none() || self.detail_showing == detail_view::Showing::Devices)
            && clip.map(ClipRef::track).or(track).is_some_and(|t| {
                detail_view::ara_tab_shown(ui.ctx(), t)
                    && self.session().is_some_and(|session| !session.project().clip_hosts(t).is_empty())
            });
        let embedded: Vec<_> = reports
            .iter()
            .filter(|(_, r)| r.ara == ara_tab && r.editor_embedded.is_some())
            .map(|(k, r)| (k.clone(), r.editor_embedded))
            .collect();
        // The ARA tab keeps its adjustable height even while an editor floats.
        self.editor_in_chain = ara_tab || !embedded.is_empty();
        // What an editor in the chain needs at its full size: it may take the view's room above.
        let scale = ui.ctx().pixels_per_point();
        let editor_needs = embedded
            .iter()
            .filter_map(|(_, embedded)| *embedded)
            .map(|(_, height)| detail_view::row_height_with_editor(height, scale) + self.detail_insets.devices)
            .fold(0.0, f32::max);
        if !stacked {
            let needed = embedded
                .iter()
                .filter(|(key, _)| !self.fitted_editors.contains(key))
                .filter_map(|(_, embedded)| *embedded)
                .map(|(_, height)| detail_view::row_height_with_editor(height, scale) + self.detail_insets.devices)
                .fold(0.0, f32::max);
            self.detail_height = self.detail_height.max(needed);
        }
        self.fitted_editors = embedded.into_iter().map(|(key, _)| key).collect();
        // A MIDI clip shows its notes in the piano roll beside its properties; under the
        // Arrangement view it can be pulled to the top.
        let mut piano = self.piano_clip(clip);
        // The notes of other clips the piano roll draws behind this one's (› Ghost notes).
        if let (Some(piano), Some(clip), Some(session)) = (piano.as_mut(), clip, self.session()) {
            piano.ghosts =
                crate::detail::piano_roll_ghosts::ghosts(session.project(), clip, self.piano_roll.ghost_source);
            // Several MIDI clips picked: the others' notes faint where they play, the edited one
            // (the focus) the one picked last or chosen in the clip column (#1054).
            if self.shown == View::Arrangement && self.arrangement.selected_clips().len() > 1 {
                let picked: Vec<ClipRef> =
                    self.arrangement.selected_clips().iter().map(|(t, c)| ClipRef::Arrangement(*t, *c)).collect();
                crate::detail::piano_roll_ghosts::add_picked(session.project(), clip, &picked, &mut piano.ghosts);
            }
        }
        // An audio clip on a track whose plug-in edits clips (ARA) has that plug-in's editor in
        // the piano roll's place: the plug-in is told the clip is selected, and its editor opens
        // on its own the first time the clip is shown.
        let context = clip.map(ClipRef::track).or(track).and_then(|t| {
            let session = self.session()?;
            let preferred =
                self.arrangement.selected_clip().filter(|(tr, _)| *tr == t).map_or(ClipId::NONE, |(_, c)| c);
            let selected = self.ara_stage.filter(|(project, tr, id, _)| {
                self.projects.active() == Some(*project) && *tr == t && (*id == preferred || preferred == ClipId::NONE)
            });
            let device = selected
                .and_then(|(_, _, _, id)| device_index_of(session, t, id))
                .filter(|d| session.project().clip_hosts(t).contains(d))
                .or_else(|| session.clip_ara_device(t, preferred))
                .or_else(|| session.project().clip_hosts(t).first().copied())?;
            let target = session.ara_target(t, preferred, device);
            Some((t, target.unwrap_or(preferred), device, target.is_some()))
        });
        let steps = context.and_then(|(t, c, _, _)| self.session().map(|s| s.ara_tabs(t, c))).unwrap_or_default();
        let ara = match clip {
            Some(ClipRef::Arrangement(t, c)) if piano.is_none() => self.session().and_then(|session| {
                let editors = reports.iter().filter_map(|((track, path), report)| {
                    let &[device] = path.as_slice() else { return None };
                    (*track == t && report.ara).then_some((device, report.editor_open))
                });
                if let Some((project, track, id, stage)) = self.ara_stage
                    && self.projects.active() == Some(project)
                    && (track, id) == (t, c)
                    && let Some(index) = device_index_of(session, t, stage)
                    && steps.iter().any(|(i, _, _)| *i == index)
                {
                    let open = reports.get(&(t, vec![index])).is_some_and(|r| r.editor_open);
                    return Some((t, c, index, open));
                }
                ara_editor(session, t, c, editors).or_else(|| {
                    let owner = session.clip_ara_device(t, c)?;
                    if !session.project().clip_hosts(t).contains(&owner) {
                        return None;
                    }
                    let open = reports.get(&(t, vec![owner])).is_some_and(|r| r.editor_open);
                    Some((t, c, owner, open))
                })
            }),
            _ => None,
        };
        // An audio clip with no plug-in editor shows its waveform, large, in the piano roll's
        // place (`docs/spec/ui-audio-editor.md`).
        let audio = if piano.is_none() && ara.is_none() { self.audio_clip(clip) } else { None };
        // With the devices stacked, a clip's editor (the piano roll, an ARA plug-in's editor)
        // still lies along the bottom as in a row: only the devices stack, in a column of their
        // own beside the view, shown with Devices while the editor stays open (› Stacked in
        // `docs/spec/ui-clip-editor.md`).
        // Settings › Devices › Devices beside piano roll does the same in a row.
        let split = !ara_tab
            && (stacked || self.settings.view.stack_in_piano_roll)
            && (piano.is_some() || ara.is_some() || audio.is_some());
        let side_devices = split && self.detail_showing == detail_view::Showing::Devices;
        let stacked = stacked && !split;
        // With the switch on Devices the track's devices take the editor's place, pulled up as it
        // was (› Where it opens in `docs/spec/ui-clip-editor.md`).
        let switch = (piano.is_some() || ara.is_some() || audio.is_some()).then_some(self.detail_showing);
        let ara = ara.filter(|_| split || self.detail_showing == detail_view::Showing::Clip);
        let piano = piano.filter(|_| split || self.detail_showing == detail_view::Showing::Clip);
        let audio = audio.filter(|_| split || self.detail_showing == detail_view::Showing::Clip);
        let track_editor = context.filter(|_| ara_tab).map(|(t, c, d, _)| {
            let open = reports.get(&(t, vec![d])).is_some_and(|r| r.editor_open);
            (t, c, d, open)
        });
        let visible = track_editor.or(ara);
        let told = visible.and_then(|(t, c, device, _)| device_id_at(self.session()?, t, device).map(|id| (t, c, id)));
        if told != self.ara_told {
            if let Ok(session) = self.projects.session_mut(None) {
                // The track shown before shows nothing selected any more.
                if let Some((before, _, _)) = self.ara_told.filter(|(t, _, _)| told.is_none_or(|(now, _, _)| now != *t))
                {
                    session.select_ara_clip(before, None);
                }
                if let Some((t, c, device)) = told
                    && let Some(at) = device_index_of(session, t, device)
                {
                    session.select_ara_stage(t, Some(c), Some(at));
                }
            }
            self.ara_told = told;
        }
        // The editor opens in the clip's place on its own, and again until it is open: a plug-in
        // that is busy or loading again misses the first ask. Closed by the user while its clip
        // is shown, it stays closed for that clip (#719).
        // Only a double-clicked clip opens the editor on its own (#916).
        if let Some((t, c, _, _)) = ara
            && std::mem::take(&mut self.clip_opened)
        {
            self.ara_armed = Some((t, c));
            self.ara_opened = None;
        }
        match visible
            .filter(|(t, c, _, _)| {
                ara_tab || self.detail_showing == detail_view::Showing::Clip && self.ara_armed == Some((*t, *c))
            })
            .zip(visible.and_then(|(t, c, device, _)| device_id_at(self.session()?, t, device).map(|id| (t, c, id))))
        {
            Some(((t, _, device, open), key)) => {
                if open {
                    self.ara_was_open = Some(key);
                } else {
                    if self.ara_was_open == Some(key) {
                        self.ara_opened = Some(key);
                    }
                    self.ara_was_open = None;
                    if self.ara_opened.is_some_and(|closed| closed != key) {
                        self.ara_opened = None;
                    }
                    let now = ui.input(|i| i.time);
                    let due = self.ara_open_asked.is_none_or(|(asked, at)| asked != key || now - at >= 1.0);
                    if self.ara_opened != Some(key)
                        && due
                        && reports.get(&(t, vec![device])).is_some_and(|r| r.status == PluginStatus::Running)
                    {
                        self.ara_open_asked = Some((key, now));
                        actions.push(Action::new("device.openEditor", json!({ "track": t.0, "device": device })));
                        ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
                    }
                }
            }
            // No bound plug-in shown (a reload, another view): nothing was closed by hand.
            None => self.ara_was_open = None,
        }
        // Never taller than the room there is, however thick a theme's padding.
        let least = self.least_detail_height().min((area.height() - SPLITTER).max(0.0));
        // The piano roll, or an ARA plug-in's editor in the clip's place, can be pulled to the
        // top, the edited track's lane above it (Melodyne as a MIDI clip's notes are). Pulled up,
        // it stays so while the track's devices show instead: the switch on Devices, or a click on
        // the track's header (› Pulled to the top in `docs/spec/ui-clip-editor.md`).
        let track_devices = clip.is_none() && track.is_some();
        let base = follows && !stacked && self.shown == View::Arrangement;
        // Escape twice in a row pulls the editor (or the track's devices) to the top and lets it
        // go again.
        if std::mem::take(&mut self.escape_twice)
            && base
            && (piano.is_some() || ara.is_some() || audio.is_some() || track_devices)
        {
            self.detail_max = !self.detail_max;
        }
        let pullable =
            base && (piano.is_some() || ara.is_some() || audio.is_some() || (track_devices && self.detail_max));
        let pulled = pullable && self.detail_max;
        // An audio editor not on show (the switch on Devices, a MIDI clip, no clip) gives up the
        // keyboard, so the view's own keys work again after a click there.
        if audio.is_none() {
            self.audio_editor.set_focused(false);
        }
        let edits = piano.is_some() || ara.is_some() || audio.is_some();
        // What the boxes add around what they hold (#1336). The area keeps the height of what it
        // shows when a theme pads it: the height the user set grows by what the padding adds.
        let boxes = detail_view::box_insets();
        let [top, _, bottom, _] = panel_style.insets();
        let shown_device = detail_view::shown_device_insets(ui.ctx(), boxes.device);
        let editing = if piano.is_some() {
            Edits::PianoRoll
        } else if ara.is_some() {
            Edits::Plugin
        } else if audio.is_some() {
            Edits::Audio
        } else {
            Edits::None
        };
        let insets = DetailInsets::around(top + bottom, boxes, shown_device, editing);
        self.detail_height = (self.detail_height + insets.devices - self.detail_insets.devices).max(0.0);
        self.detail_insets = insets;
        let focus = match clip {
            _ if !pulled || self.settings.piano_roll_top != PianoRollTop::Track => None,
            Some(detail_view::ClipRef::Arrangement(track, _)) => Some(track),
            Some(detail_view::ClipRef::Slot(..)) => None,
            None => track,
        };
        // Leaving the one track pulled to the top (Escape twice, another clip or nothing picked), the
        // view keeps that track in sight, not the top of the whole list.
        if focus.is_none() && self.arrangement.focus.is_some() {
            self.arrangement.reveal = self.arrangement.focus;
        }
        self.arrangement.focus = focus;
        suhina_plugins::trace::state(
            "detail",
            format!(
                "ara {:?} piano {} pullable {pullable} pulled {pulled} detail_max {} focus {focus:?} showing {:?}",
                ara.map(|(t, c, d, open)| (t.0, c.0, d, open)),
                piano.is_some(),
                self.detail_max,
                self.detail_showing,
            ),
        );
        // The size the area's rules give it in the room there is, which the grid lays it out at
        // from the next frame on; a frame laid out at another size is drawn again at once.
        if follows {
            let shown = if stacked {
                self.detail_width = detail_width_in(detail_view::STACK_WIDTH, area.width());
                self.detail_width
            } else {
                // Only the chain shown: no taller than its panels, but never held under the area's
                // default height. A chain of short panels (a plug-in whose editor is not embedded,
                // or no devices at all) would otherwise keep the area too short to drag up.
                self.detail_height = detail_height_in(self.detail_height, area.height(), editor_needs, least);
                // A track's devices, reached by clicking the track, are open at one height or
                // closed; the height the user drags is the clip's, its editor's and the devices
                // reached from it. The clip view without a clip ("No clip selected") keeps the
                // clip's height, so the area does not jump as clips are picked.
                let track_devices = !stacked && clip.is_none() && self.track_devices && !edits && !self.editor_in_chain;
                if pulled {
                    // Above it only the edited track, or nothing.
                    let above = focus.map_or(0.0, |t| self.arrangement.focus_height(t));
                    // The gap the grid leaves over the area, where its splitter is.
                    let gap = (laid.top() - main.bottom()).max(0.0);
                    (area.height() - above.min(area.height() - least) - gap).max(least)
                } else if track_devices {
                    // One height for every device, a maintainer's decision: no panel may ask for
                    // more (`crates/ui/tests/window/detail_height.rs`).
                    self.device_row_height().min((area.height() - MIN_VIEW).max(least))
                } else {
                    self.detail_height
                }
            };
            // The grid adds the panel's own padding and border to the content size it is given.
            let [top, right, bottom, left] = panel_style.insets();
            if stacked {
                self.detail_shown.x = (shown - left - right).max(0.0);
            } else {
                self.detail_shown.y = (shown - top - bottom).max(0.0);
            }
            let laid_size = if stacked { laid.width() } else { laid.height() };
            // Once for each size: a sheet that holds the area to another (a `max-height`) does not
            // keep the window repainting.
            if (shown - laid_size).abs() > 0.5 && (shown - self.detail_asked).abs() > 0.5 {
                ui.ctx().request_repaint();
            }
            self.detail_asked = shown;
        }
        let (view, detail) = (main, laid);
        // The stacked devices beside a clip's editor: a column at the view's right, a stacked
        // panel wide, with its own splitter. As a track's devices in a row, it is open whole or
        // closed: a drag past half its width or a double-click closes it.
        let (view, side) = if side_devices {
            let width = detail_width_in(detail_view::STACK_WIDTH, view.width());
            let x = view.right() - width;
            let side_splitter = Rect::from_min_max(Pos2::new(x - SPLITTER, view.top()), Pos2::new(x, view.bottom()));
            let response = ui
                .interact(side_splitter, Id::unique("detail-side-splitter"), Sense::click_and_drag())
                .on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Unknown, true, "Devices column splitter"));
            if response.double_clicked() {
                self.detail_showing = detail_view::Showing::Clip;
            }
            if response.dragged_by(egui::PointerButton::Primary) {
                let dragged = self.side_drag.unwrap_or(width) - response.drag_delta().x;
                self.side_drag = Some(dragged);
                if dragged < width / 2.0 {
                    self.detail_showing = detail_view::Showing::Clip;
                }
            } else {
                self.side_drag = None;
            }
            let style = crate::kit::element::DIVIDER
                .id("detail-splitter")
                .attribute("kind", "detail-splitter")
                .response(&response)
                .enter();
            paint_splitter(ui, side_splitter, &style, true);
            (
                Rect::from_min_max(view.min, Pos2::new(side_splitter.left(), view.bottom())),
                Some(Rect::from_min_max(Pos2::new(x, view.top()), view.max)),
            )
        } else if split {
            // Closed beside the editor, the column keeps its splitter along the view's right edge:
            // dragged left past half its width, or double-clicked, it opens, as Devices does.
            let side_splitter =
                Rect::from_min_max(Pos2::new((view.right() - SPLITTER).max(view.left()), view.top()), view.max);
            let response = ui
                .interact(side_splitter, Id::unique("detail-side-splitter"), Sense::click_and_drag())
                .on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
            response
                .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Unknown, true, "Closed devices column splitter"));
            let width = detail_view::STACK_WIDTH;
            if response.double_clicked() {
                self.detail_showing = detail_view::Showing::Devices;
            }
            if response.dragged_by(egui::PointerButton::Primary) {
                let dragged = self.side_drag.unwrap_or(0.0) - response.drag_delta().x;
                self.side_drag = Some(dragged);
                if dragged >= width / 2.0 {
                    self.detail_showing = detail_view::Showing::Devices;
                    // The same drag goes on from the open column's width.
                    self.side_drag = Some(width);
                }
            } else {
                self.side_drag = None;
            }
            // Closed: `divider#detail-splitter[closed]`.
            let style = crate::kit::element::DIVIDER
                .id("detail-splitter")
                .attribute("kind", "detail-splitter")
                .response(&response)
                .attribute("closed", "")
                .enter();
            paint_splitter(ui, side_splitter, &style, true);
            (Rect::from_min_max(view.min, Pos2::new(side_splitter.left(), view.bottom())), None)
        } else {
            (view, None)
        };

        // The splitter: dragged to make the detail area bigger or smaller; under the
        // Arrangement view, past the view's least height the piano roll goes to the top, and a
        // double-click takes it there and back.
        if splitter.is_positive() {
            // A track's devices open at one height or close; the clip view, with or without a clip
            // ("No clip selected"), takes the height dragged.
            let open_or_closed = !stacked && clip.is_none() && self.track_devices && !edits && !self.editor_in_chain;
            let divider = crate::kit::divider::show(
                ui,
                crate::kit::divider::Divider {
                    name: "detail-splitter",
                    key: Id::unique("detail-splitter"),
                    strip: splitter,
                    across: stacked,
                    label: "Detail area splitter",
                    size: if stacked { detail.width() } else { detail.height() },
                    // Towards the view grows it, wherever the sheet puts the area.
                    grows_forward: if stacked {
                        detail.center().x < view.center().x
                    } else {
                        detail.center().y < view.center().y
                    },
                    bounds: (0.0, if stacked { area.width() } else { area.height() }),
                    closed: false,
                },
            );
            let response = &divider.response;
            // A double-click closes the detail area, as a double-click on a split view's divider does
            // on macOS; a double-click on the closed splitter opens it at its default size.
            if response.double_clicked() {
                self.detail_max = false;
                self.hide_editor();
            }
            if let Some(size) = divider.size {
                if stacked {
                    // Stacked, the area is open a panel wide or closed, as a track's devices in
                    // a row are: past half that width a drag closes it.
                    if size < detail_view::STACK_WIDTH / 2.0 {
                        self.hide_editor();
                    }
                } else {
                    self.detail_max = pullable && size > area.height() - MIN_VIEW;
                    let closes_under = if open_or_closed { self.device_row_height() } else { least };
                    if size < closes_under / 2.0 {
                        // Dragged down past half its least height, the detail area closes; the same
                        // drag going back up opens it again (`collapsed_splitter`).
                        self.detail_max = false;
                        self.hide_editor();
                    } else if !self.detail_max && !open_or_closed {
                        self.detail_height = size.max(least);
                    }
                }
            }
            // A theme's layout that follows the splitter holds the dragged size to the bounds the
            // native layout keeps, in the room the view and the detail area share: a drag neither
            // takes the area, and with it its splitter, away nor closes the view. Held here, after
            // the drag, as a size the layout gives no room hides the area until it is opened again.
            if follows {
                let room = area;
                if stacked {
                    self.detail_width = detail_width_in(self.detail_width, room.width());
                } else {
                    self.detail_height = detail_height_in(self.detail_height, room.height(), editor_needs, least);
                }
            }
            paint_splitter(ui, splitter, &divider.style, stacked);
        }
        // The panel's own box, its background and border, once its splitter beside it is drawn;
        // it clips what the detail area paints (`overflow`), and the detail area goes in its
        // content box (#1336).
        let detail = panel_style.paint(ui.painter(), detail).content;

        if let Some(shown_track) = clip.map(ClipRef::track).or(track) {
            self.detail_drop = Some((side.unwrap_or(detail), shown_track));
        }
        let nam_lists = self.nam_lists();
        // The device whose Configure dialog is open builds its full parameter catalog; no other
        // plug-in pays for one.
        let configured = detail_view::configured(ui.ctx()).map(|(track, at, _)| (track, at));
        let mut shown = self.session().map_or(detail_view::Detail::Nothing, |s| {
            detail_view::build_with_plugin_params(
                s.project(),
                track,
                clip,
                &mut |t, p| reports.remove(&(t, p.to_vec())),
                &mut |t, p| s.cached_plugin_params_at(t, p),
                nam_lists,
                configured,
            )
        });
        if clip.is_none() && !self.track_devices && self.detail_showing == detail_view::Showing::Clip {
            shown = detail_view::Detail::NoClip;
        }
        // Automated parameters show what plays at the playhead, running or stopped (#706, #811);
        // without a player, at the start.
        let mut wanted = Vec::new();
        if let Some(session) = self.session() {
            let beat = session.player().map_or(0.0, |p| p.monitor().beat());
            // A lane dragged in the Arrangement view: the knob follows the line as it is dragged.
            let dragged = self.arrangement.automation.dragged.as_ref().filter(|_| self.shown == View::Arrangement);
            // A plug-in's automated parameter shows the plug-in's own text for the value played,
            // asked from it in the background when it was not given yet (#1482).
            wanted = shown.follow_automation_texts(session.project(), beat, dragged, &mut |t, path| {
                session.plugin_texts_at(t, path)
            });
            shown.follow_modulation(session.project(), session.player().map(|p| p.meter_monitor()));
            if shown.has_modulation() && session.player().is_some() {
                // Mapped parameters move with the LFO while playing and with the stopped display
                // sweep while stopped; keep drawing their panels even when the LFO's own panel is
                // off screen. Without an engine there is no feedback to follow.
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
            }
            // An audio clip's panel: where the playhead is in the clip, for its Set buttons, and
            // what each source says its tempo is while its Find menu is open
            // (`docs/spec/clip-panel.md`).
            if let detail_view::Detail::Clip(info, _) = &mut shown
                && let Some(ClipRef::Arrangement(track, id)) = info.at
                && let Some(panel) = info.panel.as_mut()
            {
                let placed = session
                    .project()
                    .arrangement
                    .lanes
                    .iter()
                    .filter(|l| l.track == Some(track))
                    .flat_map(|l| &l.clips)
                    .find(|c| c.id == id);
                // Only while the playhead is in the clip: before or after it, Set would put a marker
                // at the clip's edge.
                panel.playhead = placed
                    .filter(|c| beat >= c.start && beat < c.start + c.length)
                    .map(|c| detail_view::content_beat_at(c, beat));
            }
            if let detail_view::Detail::Clip(info, _) = &mut shown
                && let Some(panel) = info.panel.as_mut()
                && ui.ctx().data(|d| d.get_temp::<ClipId>(detail_view::find_tempo_key())) == Some(panel.clip)
            {
                let key = detail_view::tempo_candidates_key(panel.clip);
                panel.candidates = ui.ctx().data(|d| d.get_temp::<[Option<f64>; 3]>(key)).or_else(|| {
                    let found = suhina_session::clip_tempo_candidates(session, panel.clip)?;
                    ui.ctx().data_mut(|d| d.insert_temp(key, found));
                    Some(found)
                });
            }
        }
        // The plug-ins are asked for the texts of the values their panels show and do not know.
        if !wanted.is_empty()
            && let Ok(session) = self.projects.session_mut(None)
        {
            let mut asks: Vec<(TrackId, Vec<usize>, u32, Vec<f64>)> = Vec::new();
            for (track, path, id, value) in wanted {
                match asks.iter_mut().find(|(t, p, i, _)| *t == track && *p == path && *i == id) {
                    Some((_, _, _, values)) => values.push(value),
                    None => asks.push((track, path, id, vec![value])),
                }
            }
            for (track, path, id, values) in asks {
                session.ask_plugin_texts_at(track, &path, id, &values);
            }
        }
        // What the host hands devices' canvases: whether the panel is open, and live values (a
        // band's level and gain change) while a player runs.
        if let detail_view::Detail::Devices(chain) | detail_view::Detail::Clip(_, chain) = &mut shown {
            let monitor = self.session().and_then(|s| s.player()).map(suhina_session::Player::meter_monitor);
            let open = detail_view::expanded(ui.ctx()).filter(|(track, _)| *track == chain.track).map(|(_, at)| at);
            let track = chain.track;
            let mut seen = Vec::new();
            let project = self.session().map(suhina_session::Session::project);
            let pages = |device| project.map_or(0, |p| p.panel_page(device));
            let live = detail_view::give_host_values(&mut chain.devices, open.as_ref(), &pages, &mut |at| {
                let values = monitor.and_then(|monitor| monitor.readouts(track, &at.0));
                if let Some(values) = &values {
                    seen.extend_from_slice(values);
                }
                values
            });
            if live {
                // Frames while they move; while they rest, often enough to catch a note that starts.
                let moved = ui.ctx().data_mut(|data| {
                    let last = data.get_temp_mut_or_default::<Vec<f32>>(egui::Id::unique("device-readouts"));
                    let moved = *last != seen;
                    *last = seen;
                    moved
                });
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(if moved { 33 } else { 100 }));
            }
        }
        let expanded = detail_view::expanded_device(ui.ctx(), &shown);
        detail_view::note_expanded_shown(
            ui.ctx(),
            expanded.as_ref().map(|(track, device)| (*track, device.at.clone())),
        );
        self.expanded_panel = expanded;
        self.plugin_configure = self.projects.active().and_then(|_| detail_view::configure_device(ui.ctx(), &shown));
        self.plugin_configure_project = self.plugin_configure.as_ref().and(self.projects.active());
        if let Some(session) = self.session() {
            for channel in session.project().channels.iter().filter(|channel| {
                session
                    .project()
                    .tracks
                    .iter()
                    .any(|t| Some(t.id) == clip.map(ClipRef::track).or(track) && t.channel == Some(channel.id))
            }) {
                let Some(track) =
                    session.project().tracks.iter().find(|t| Some(t.id) == clip.map(ClipRef::track).or(track))
                else {
                    continue;
                };
                for (path, device) in suhina_engine::model::walk_devices(&channel.devices) {
                    if device.sample_file().is_none()
                        && !matches!(&device.kind, suhina_engine::model::DeviceKind::Builtin(id) if matches!(id.as_str(), "sampler" | "instrument"))
                    {
                        continue;
                    }
                    let id = crate::detail::device_canvas::sample_source_id_at(track.id, &path);
                    ui.ctx().data_mut(|d| {
                        let version = (self.projects.active(), self.revision);
                        if d.get_temp::<(Option<ProjectId>, u64)>(id.with("manual-revision")) == Some(version) {
                            return;
                        }
                        d.insert_temp(id.with("manual-revision"), version);
                        if let Some(edits) =
                            device.sample_edit_data().and_then(suhina_device_api::sample_edits::SampleEdits::decode)
                        {
                            d.insert_temp(id.with("slice-edits"), std::sync::Arc::new(edits));
                        } else {
                            d.remove::<std::sync::Arc<suhina_device_api::sample_edits::SampleEdits>>(
                                id.with("slice-edits"),
                            );
                        }
                        if let Some(points) = device.sample_slices() {
                            d.insert_temp(id.with("manual-points"), std::sync::Arc::<[f64]>::from(points));
                        } else {
                            d.remove::<std::sync::Arc<[f64]>>(id.with("manual-points"));
                        }
                    });
                    let positions = session.player().map_or(suhina_engine::SamplePositions::Absent, |p| {
                        p.meter_monitor().sample_positions_state_at(track.id, &path)
                    });
                    store_sample_positions(ui.ctx(), id, positions);
                    let channels =
                        session.player().and_then(suhina_session::Player::output_info).map_or(0, |i| i.input_channels);
                    ui.ctx().data_mut(|d| {
                        d.insert_temp(id.with("input"), (track.audio_input, channels, session.is_armed(track.id)))
                    });
                    ui.ctx().data_mut(|d| {
                        d.insert_temp(
                            id.with("name"),
                            device
                                .sample_file()
                                .and_then(|file| std::path::Path::new(file).file_name())
                                .map(|name| name.to_string_lossy().into_owned())
                                .unwrap_or_default(),
                        )
                    });
                    ui.ctx().data_mut(|d| {
                        d.insert_temp(id.with("recording"), session.recording_sampler(track.id, device.id))
                    });
                    if let Some(data) = device.sample_file().and_then(|file| session.audio().files.get(file)) {
                        ui.ctx().data_mut(|d| d.insert_temp(id, data.clone()));
                    } else {
                        ui.ctx().data_mut(|d| d.remove::<std::sync::Arc<suhina_engine::AudioData>>(id));
                    }
                }
            }
        }
        // What the piano roll has selected, described for the clip column (› Clip column).
        if let (detail_view::Detail::Clip(info, _), Some(piano), Some(session)) = (&mut shown, &piano, self.session()) {
            info.selection = detail_view::SelectionInfo::of(
                &piano.notes,
                self.piano_roll.acting(),
                detail_view::bar_beats(session.project()),
            );
        }
        if let detail_view::Detail::Clip(info, _) = &mut shown {
            info.switch = switch;
            info.switch_both = side_devices;
            // Several arrangement clips picked: the column says how many, and its switches turn
            // them all.
            if self.shown == View::Arrangement && self.arrangement.selected_clips().len() > 1 {
                let this = match info.at {
                    Some(detail_view::ClipRef::Arrangement(_, clip)) => Some(clip),
                    _ => None,
                };
                info.others = self
                    .arrangement
                    .selected_clips()
                    .iter()
                    .filter(|(_, id)| Some(*id) != this)
                    .map(|(_, id)| id.0)
                    .collect();
                // The picked audio clips, as the MIDI ones below: a list in the title that picks the
                // one the panel and the audio editor show; the panel's audio settings set them all.
                if info.audio
                    && let Some(session) = self.session()
                {
                    let p = session.project();
                    let rows: Vec<(TrackId, ClipId, String, bool)> = self
                        .arrangement
                        .selected_clips()
                        .iter()
                        .filter_map(|&(track, id)| {
                            let shown = crate::detail::audio_editor::arrangement_clip(p, track, id)?;
                            let name = format!("{} - {}", p.shown_track_name(track), shown.name);
                            Some((track, id, name, Some(id) == this))
                        })
                        .collect();
                    info.audio_others = rows.iter().filter(|row| !row.3).map(|row| row.1.0).collect();
                    info.picked = rows;
                }
                // The picked MIDI clips, each a row that gives it the piano roll's focus (#1054).
                if !info.audio
                    && let Some(session) = self.session()
                {
                    let p = session.project();
                    info.picked = self
                        .arrangement
                        .selected_clips()
                        .iter()
                        .filter_map(|&(track, id)| {
                            let lane = p.arrangement.lanes.iter().find(|l| l.track == Some(track))?;
                            let clip = lane.clips.iter().find(|c| c.id == id)?;
                            let content = p.content(clip.content)?;
                            let notes = content
                                .lanes
                                .iter()
                                .any(|l| matches!(l.data, suhina_engine::model::LaneData::Notes(_)));
                            notes.then(|| {
                                let name = format!("{} - {}", p.shown_track_name(track), content.name);
                                (track, id, name, Some(id) == this)
                            })
                        })
                        .collect();
                }
            }
        }
        // A selected slot clip's follow action comes first, the rest of the detail beside or
        // under it.
        let follow = match (self.shown, self.view.selected_slot, self.session()) {
            (View::Session, Some((t, scene)), Some(s)) => follow_view::FollowInfo::build(s.project(), t, scene),
            _ => None,
        };
        let detail = match &follow {
            Some(info) => {
                let used = ui.scope_builder(egui::UiBuilder::new().max_rect(detail), |ui| {
                    follow_view::show(ui, detail, info, stacked, actions)
                });
                if stacked {
                    let top = (used.inner.bottom() + 1.0).min(detail.bottom());
                    Rect::from_min_max(Pos2::new(detail.left(), top), detail.max)
                } else {
                    let left = (used.inner.right() + 1.0).min(detail.right());
                    Rect::from_min_max(Pos2::new(left, detail.top()), detail.max)
                }
            }
            None => detail,
        };
        if piano.is_none() {
            // A note the audition sounds goes off with the piano roll, and the notes edited while
            // selected make room now.
            actions.extend(self.piano_roll.stop_audition());
            actions.extend(self.piano_roll.settle_on_hide());
            self.piano_roll.hide();
        }
        let rendering = self.rendering_ara.is_some();
        self.end_other_ara_preview(track_editor.or(ara).map(|(t, c, d, _)| (t, c, d)));
        let stage_info = context
            .and_then(|(t, c, _, _)| {
                let session = self.session()?;
                let project = session.project();
                let clip = project.clip(c)?;
                let devices = &project.channel_of_track(t)?.devices;
                let job = self
                    .rendering_ara
                    .as_ref()
                    .filter(|j| self.projects.active() == Some(j.project) && j.track == t && j.clip == c);
                Some(detail_view::StageInfo {
                    live: project.clip_host_of(t, clip),
                    printed: clip
                        .audio
                        .ara_stages
                        .iter()
                        .filter_map(|s| devices.iter().position(|d| d.clip_host && d.id == s.host))
                        .collect(),
                    preview: session.ara_preview().map(|(_, _, d)| d),
                    progress: job.map(|j| j.progress.load(std::sync::atomic::Ordering::Relaxed)),
                    opening: job.and_then(|j| Some((j.source.clone(), j.destination.clone()?))),
                    activity: session.rack().ara_activity(t),
                    cache: self.ara_cache.status(t, c).and_then(|(device, text)| {
                        let at = devices.iter().position(|d| d.id == device)?;
                        Some((at, text))
                    }),
                })
            })
            .unwrap_or_default();
        let mut places = Vec::new();
        let options = piano_roll::Options {
            toolbar_size: self.settings.toolbar_size,
            workflow: self.keymap.workflow(),
            bent_notes: self.settings.bent_notes,
            bent_width: self.settings.bent_width,
        };
        // The toolbar's tooltips show the keys the keymap has now, so a rebind (or a preset) is
        // visible on the button.
        let keymap = self.keymap.clone();
        let copied = self.session().and_then(Session::copied_notes);
        let note_search = self.projects.session_mut(None).ok().and_then(Session::note_search_view);
        // While the transport runs, the piano roll shows where playback is: for a slot's clip,
        // the beats since its launch (its placement starts at the launch and never ends); for
        // an arrangement clip, the transport's beat through the clip's placement.
        let playhead = match self.shown {
            View::Session => self.view.selected_slot.and_then(|(track, scene)| self.slot_playhead(track, scene)),
            View::Arrangement => {
                self.session().and_then(|s| s.player()).map(|p| p.monitor()).filter(|m| m.running()).map(|m| m.beat())
            }
        };
        // Where playback starts next, for an arrangement clip's piano roll (#951).
        let start_marker = (self.shown == View::Arrangement)
            .then(|| self.session().and_then(|s| s.player()).map(|p| p.monitor().start_beat()))
            .flatten();
        detail_view::set_list_vertical(ui.ctx(), self.settings.view.device_list_vertical);
        let picks = self.device_picks();
        let piano_roll = &mut self.piano_roll;
        let audio_editor = &mut self.audio_editor;
        let waveform_look = self.settings.view.audio_editor_theme_waveform;
        let waveforms = std::sync::Arc::clone(&self.waveforms);
        // Whether the audio editor drew its reset dialog this frame: the keys and the actions wait
        // for it as for the window's other dialogs (`App::dialog_holds_actions`).
        let mut reset_shown = false;
        let picked = ui.scope_builder(egui::UiBuilder::new().max_rect(detail), |ui| {
            if let Some((t, id, device, bound)) = context.filter(|_| ara_tab)
                && let detail_view::Detail::Devices(chain) | detail_view::Detail::Clip(_, chain) = &shown
                && !chain.frozen
            {
                let (area, picked) = if let detail_view::Detail::Clip(info, _) = &shown {
                    let editor = crate::kit::element::CLIP_EDITOR.enter();
                    detail_view::show_clip_column(ui, &editor, info, stacked, None, actions)
                } else {
                    (ui.available_rect_before_wrap(), detail_view::Picked::default())
                };
                let host_picked = ui
                    .scope_builder(egui::UiBuilder::new().max_rect(area), |ui| {
                        let (rest, host_picked) =
                            detail_view::ara_track_area(ui, chain, device, &picks, actions, &mut places);
                        let mut body = detail_view::show_ara_steps(
                            ui,
                            rest,
                            (t, id, device, bound),
                            &steps,
                            &stage_info,
                            rendering,
                            actions,
                        );
                        body.set_right(area.right());
                        detail_view::show_ara_editor(ui, body, chain, device, actions, &mut places);
                        host_picked
                    })
                    .inner;
                detail_view::Picked { clicked: host_picked.clicked, pressed: host_picked.pressed, ..picked }
            } else if let (Some(piano), detail_view::Detail::Clip(info, _)) = (&piano, &shown) {
                // The clip editor holds the clip's column, its note tools and the piano roll.
                let editor = crate::kit::element::CLIP_EDITOR.enter();
                let mut styled_ui = editor.ui(ui);
                let ui = &mut *styled_ui;
                // The clip's panel: the Clip part with what the tools act on under it, and the note
                // tools beside them while they are shown (the toolbar's three-slider button;
                // › Note tools).
                let selected = piano_roll.acting().clone();
                // A time selection with no note in it gives the tools nothing to act on.
                let nothing = selected.is_empty() && piano_roll.span_end().is_some();
                let tools = crate::detail::midi_tools::Tools {
                    address: &piano.address,
                    notes: &piano.notes,
                    selected: &selected,
                    length: piano.length,
                    bar_beats: piano.bar_beats,
                    nothing,
                };
                let show_tools = piano_roll.tools_open;
                let midi = (!info.audio).then_some(detail_view::MidiTools {
                    tools: &tools,
                    state: &mut *piano_roll,
                    show_tools,
                });
                let (rest, picked) = detail_view::show_clip_column(ui, &editor, info, stacked, midi, actions);
                let picked = detail_view::Picked { showing: picked.showing, ..detail_view::Picked::default() };
                let seeks = matches!(piano.address.get("clip"), Some(serde_json::Value::Number(_)));
                let cx = piano_roll::Context { options, keymap: &keymap, copied, playhead, start_marker, seeks };
                piano_roll::show(ui, rest, piano, piano_roll, cx, actions);
                // A press anywhere in a MIDI clip's detail area, its panel and note tools too,
                // keeps the keys with the piano roll: Ctrl+X, Ctrl+D and the others go on acting
                // on the notes, not on the Arrangement's clips (a typed field still takes them).
                if !info.audio
                    && ui.input(|i| i.pointer.any_pressed())
                    && crate::kit::widgets::pointer_over(ui, detail).is_some()
                {
                    piano_roll.focused = true;
                }
                picked
            } else if let (Some(audio), detail_view::Detail::Clip(info, _)) = (&audio, &shown) {
                let editor = crate::kit::element::CLIP_EDITOR.enter();
                let mut styled_ui = editor.ui(ui);
                let ui = &mut *styled_ui;
                let (rest, picked) = detail_view::show_clip_column(ui, &editor, info, stacked, None, actions);
                let env = crate::detail::audio_editor::Env {
                    waveforms: &waveforms,
                    theme_waveform: waveform_look,
                    line_drag: self.settings.view.audio_editor_line_drag,
                    playhead,
                    start_marker,
                    keymap: &keymap,
                    note_search: note_search.as_ref(),
                    piano_keys: (self.settings.piano_key_style, self.settings.piano_key_names),
                };
                crate::detail::audio_editor::show(ui, rest, audio, audio_editor, env, actions);
                reset_shown = audio_editor.reset_open();
                // A press anywhere in the clip's detail area, its panel too, keeps the edit keys
                // (Delete, Ctrl+1 to Ctrl+4) with the audio editor, as the piano roll keeps its
                // keys; a press anywhere else takes them away. Here, not only in the editor: one
                // whose waveform cannot be drawn (its audio not loaded) returns before it looks at
                // the press.
                if ui.input(|i| i.pointer.any_pressed()) {
                    audio_editor.set_focused(crate::kit::widgets::pointer_over(ui, detail).is_some());
                }
                picked
            } else if let (Some((_, id, device, _)), detail_view::Detail::Clip(info, chain)) = (ara, &shown) {
                let editor = crate::kit::element::CLIP_EDITOR.enter();
                let mut styled_ui = editor.ui(ui);
                let ui = &mut *styled_ui;
                let (rest, picked) = detail_view::show_clip_column(ui, &editor, info, stacked, None, actions);
                let rest = detail_view::show_ara_steps(
                    ui,
                    rest,
                    (chain.track, id, device, context.is_some_and(|(_, _, _, bound)| bound)),
                    &steps,
                    &stage_info,
                    rendering,
                    actions,
                );
                detail_view::show_ara_editor(ui, rest, chain, device, actions, &mut places);
                picked
            } else if stacked {
                detail_view::show_stack(ui, &shown, &picks, actions, &mut places)
            } else {
                detail_view::show_row(ui, &shown, &picks, actions, &mut places)
            }
        });
        // The stacked devices' column, beside the editor: above the panel, in the view's place, so
        // the panel's box is closed first and its `overflow` does not cut the column (#1336).
        panel_style.close_box();
        self.audio_reset_shown = reset_shown;
        // Notes copied with the Notes tab's Copy or Cut button are what Ctrl+V pastes next.
        self.note_copy_made();
        let (side_clicked, side_pressed) = match (side, &shown) {
            (Some(side), detail_view::Detail::Clip(_, chain)) => {
                let devices = detail_view::Detail::Devices(chain.clone());
                let side = ui
                    .scope_builder(egui::UiBuilder::new().max_rect(side), |ui| {
                        detail_view::show_stack(ui, &devices, &picks, actions, &mut places)
                    })
                    .inner;
                (side.clicked, side.pressed)
            }
            _ => (None, None),
        };
        if let Some(showing) = picked.inner.showing {
            self.detail_showing = showing;
        }
        if let Some((track, at)) = picked.inner.pressed.clone().or(side_pressed) {
            self.press_device(track, at, &picks, ui.input(|i| i.modifiers.command || i.modifiers.shift));
        }
        // A band pressed in an EQ picks the EQ, as a click on its panel does.
        let band_picked = crate::detail::eq_curve::take_picked(ui.ctx());
        if let Some((track, at)) = picked.inner.clicked.or(side_clicked) {
            let (add, run) = ui.input(|i| (i.modifiers.command, i.modifiers.shift));
            self.pick_device(track, at, add, run);
            // A fresh pick says where the user is now: a removal's undo or redo no longer
            // moves the selection for them.
            self.pending_device_remove = None;
        } else if let Some((track, at)) = band_picked
            && self.selected_device.as_ref() != Some(&(track, at.clone()))
        {
            self.pick_device(track, at, false, false);
            self.pending_device_remove = None;
        }
        // Native child windows otherwise cover egui menus, including nested ARA menus.
        detail_view::make_room_for_menus(ui.ctx(), &mut places);
        self.place_editors(&places);
        // The toolbar's × hides the editor.
        if std::mem::take(&mut self.piano_roll.hide_requested) {
            self.hide_editor();
        }
        // A workflow mode or setting picked in the piano roll's toolbar: kept in the keymap.
        if let Some(picked) = self.piano_roll.workflow_picked.take() {
            picked.apply(&mut self.keymap);
            self.keymap_changed = true;
        }
        // A choice in the corner's menu: kept in the settings.
        if let Some(picked) = self.piano_roll.view_picked.take() {
            match picked {
                piano_roll::ViewPick::KeyStyle(style) => self.settings.piano_key_style = style,
                piano_roll::ViewPick::KeyNames(names) => self.settings.piano_key_names = names,
                piano_roll::ViewPick::AllowStacked(on) => self.settings.view.notes_replace = !on,
                piano_roll::ViewPick::CoveredWhole(on) => self.settings.view.covered_whole = on,
                piano_roll::ViewPick::HighlightScale(on) => self.settings.highlight_scale = on,
                piano_roll::ViewPick::BentNotes(on) => self.settings.bent_notes = on,
            }
            self.settings_changed = true;
        }
        // A ghost note double-clicked with the right button: its clip takes over the editor.
        if let Some(clip) = self.piano_roll.open_ghost.take() {
            match clip {
                ClipRef::Arrangement(track, id) => {
                    self.shown = View::Arrangement;
                    self.arrangement.select_clip(track, id);
                }
                ClipRef::Slot(track, scene) => {
                    self.shown = View::Session;
                    self.view.select_slot(track, scene);
                }
            }
        }
        // A grid value picked in the piano roll's grid menu or with its keys: the piano roll's
        // own, apart from the control bar's launch quantisation.
        if let Some(picked) = self.piano_roll.grid_picked.take() {
            self.piano_grid = picked;
        }
        view
    }

    /// Whether the detail area lies along the bottom: in a row, or with the devices stacked
    /// while the shown clip has an editor (the piano roll, an ARA plug-in's, the audio editor),
    /// which stays there, as the area lays it out.
    pub(super) fn editor_along_bottom(&self) -> bool {
        self.settings.device_layout != DeviceLayout::Stack
            || self.piano_clip(self.shown_clip()).is_some()
            || matches!(self.shown_clip(), Some(ClipRef::Arrangement(t, c)) if self.clip_uses_ara(t, c))
            || self.audio_clip(self.shown_clip()).is_some()
    }

    /// The splitter of the closed detail area, in the gap the grid keeps between the `main` view
    /// and the area's empty place `detail`. Along the bottom, dragged up past half the least
    /// height, the area opens at the height the drag reaches; stacked beside the view, dragged left
    /// past half a stacked panel's width, it opens whole, as the stacked area is open a panel wide
    /// or closed. A double-click opens it at its default size.
    pub(super) fn collapsed_splitter(&mut self, ui: &mut Ui, main: Rect, detail: Rect) {
        let splitter = crate::kit::native_css::splitter_between(detail, main, SPLITTER);
        if !splitter.is_positive() {
            return;
        }
        let side = !self.editor_along_bottom();
        let room = main.union(detail);
        let divider = crate::kit::divider::show(
            ui,
            crate::kit::divider::Divider {
                name: "detail-splitter",
                key: Id::unique("detail-splitter"),
                strip: splitter,
                across: side,
                label: "Detail area splitter",
                size: 0.0,
                grows_forward: if side {
                    detail.center().x < main.center().x
                } else {
                    detail.center().y < main.center().y
                },
                bounds: (0.0, if side { room.width() } else { room.height() }),
                closed: true,
            },
        );
        if divider.response.double_clicked() {
            self.show_editor();
            // The default content height, with the area's border and padding round it (#1336).
            self.detail_height = DETAIL_HEIGHT + self.detail_insets.devices;
            self.detail_shown = Vec2::new(detail_view::STACK_WIDTH, self.detail_height);
            self.detail_width = detail_view::STACK_WIDTH;
        }
        if let Some(size) = divider.size {
            if side {
                if size >= detail_view::STACK_WIDTH / 2.0 {
                    self.show_editor();
                    // The same drag goes on from the open area's width, so it does not close it
                    // again.
                    crate::kit::divider::restart(ui, Id::unique("detail-splitter"), detail_view::STACK_WIDTH, true);
                }
            } else {
                let least = self.least_detail_height();
                // A track's devices open at their one height, at the point a drag down closes them.
                let track_devices = self.track_devices
                    || self.shown_clip().is_none() && self.detail_showing == detail_view::Showing::Devices;
                let opens_at = if track_devices { self.device_row_height() } else { least };
                if size >= opens_at / 2.0 {
                    self.show_editor();
                    // The height dragged is a clip's view's.
                    if !track_devices {
                        self.detail_height = size.max(least);
                    }
                    self.detail_shown.y = if track_devices { opens_at } else { self.detail_height };
                }
            }
        }
        paint_splitter(ui, splitter, &divider.style, side);
    }

    /// The least height of the detail area in a row: the device panels' compact height (the
    /// area's default), so a clip's panel, its piano roll or its editor never gets too short to
    /// use, or the piano roll's own when that is more (several clips picked add their strip).
    /// Dragged under half of it, the area closes (› Least height and closing).
    pub(super) fn least_detail_height(&self) -> f32 {
        // Stacked devices leave the piano roll along the bottom, whichever the switch shows.
        let piano = self.piano_roll_on_show() && self.piano_clip(self.shown_clip()).is_some();
        // Several clips picked: their strip takes room from the rows.
        let picked = self.arrangement.selected_clips().len();
        let rows = if picked > 1 { picked.min(crate::detail::piano_roll_ghosts::MAX_STRIP_ROWS) } else { 0 };
        let strip = piano_roll::CLIP_STRIP * rows as f32;
        let compact = self.device_row_height();
        let audio = self.audio_clip(self.shown_clip()).is_some() && self.piano_roll_on_show();
        if piano {
            (piano_roll::LEAST_HEIGHT + strip + self.detail_insets.piano).max(compact)
        } else if audio {
            (crate::detail::audio_editor::LEAST_HEIGHT + self.detail_insets.piano).max(compact)
        } else {
            compact
        }
    }

    /// The height a track's devices open at: a row of devices, and the boxes around it.
    fn device_row_height(&self) -> f32 {
        detail_view::device_row_height() + self.detail_insets.devices
    }

    /// The clip the detail area shows: the Arrangement view's selected clip, or the Launcher view's
    /// selected slot's.
    /// Whether Escape was pressed twice in a row this frame (the second press within
    /// [`DOUBLE_ESCAPE`] seconds of the first), with no text field taking the keys.
    pub(super) fn double_escape(&mut self, ui: &egui::Ui) -> bool {
        let (pressed, now) = ui.input(|i| (i.key_pressed(egui::Key::Escape) && i.modifiers.is_none(), i.time));
        if !pressed || ui.ctx().egui_wants_keyboard_input() {
            return false;
        }
        match self.last_escape.take() {
            Some(at) if now - at <= DOUBLE_ESCAPE => true,
            _ => {
                self.last_escape = Some(now);
                false
            }
        }
    }

    pub(super) fn shown_clip(&self) -> Option<ClipRef> {
        match self.shown {
            View::Session => self.view.selected_slot.map(|(t, s)| ClipRef::Slot(t, s)),
            View::Arrangement => self.arrangement.selected_clip().map(|(t, i)| ClipRef::Arrangement(t, i)),
        }
    }

    /// Hides the detail area as an editor: selecting a clip opens it again.
    pub(super) fn hide_editor(&mut self) {
        self.detail_open = false;
        self.editor_closed = true;
    }

    pub(super) fn show_editor(&mut self) {
        self.detail_open = true;
        self.editor_closed = false;
    }

    /// The piano roll for the selected arrangement clip, when it is a MIDI clip; its grid is its
    /// own grid value, apart from the control bar's launch quantisation.
    /// The piano roll for the shown clip: an arrangement clip's, or the Launcher view's selected
    /// slot's clip.
    pub(super) fn piano_clip(&self, clip: Option<detail_view::ClipRef>) -> Option<piano_roll::PianoClip> {
        let mut piano = match clip? {
            detail_view::ClipRef::Arrangement(track, clip) => {
                piano_roll::arrangement_clip(self.session()?.project(), track, clip)?
            }
            detail_view::ClipRef::Slot(track, scene) => {
                piano_roll::launcher_clip(self.session()?.project(), track, scene)?
            }
        };
        piano.grid_menu = self.piano_grid;
        piano.grid = self.piano_grid.fixed_step(piano.bar_beats);
        Some(piano)
    }

    /// The audio editor's clip: an arrangement clip or the Launcher view's selected slot's clip,
    /// when it is an audio clip.
    pub(super) fn audio_clip(
        &self,
        clip: Option<detail_view::ClipRef>,
    ) -> Option<crate::detail::audio_editor::AudioClip> {
        use crate::detail::audio_editor as editor;
        match clip? {
            detail_view::ClipRef::Arrangement(track, clip) => {
                let project = self.session()?.project();
                let mut shown = editor::arrangement_clip(project, track, clip)?;
                // The other audio clips picked with it, in the Arrangement: their warp markers move
                // with its (`AudioClip::others`).
                if self.shown == View::Arrangement && self.arrangement.selected_clips().len() > 1 {
                    shown.others = self
                        .arrangement
                        .selected_clips()
                        .iter()
                        .filter(|(_, id)| *id != clip)
                        .filter_map(|&(t, id)| editor::arrangement_clip(project, t, id))
                        .collect();
                }
                Some(shown)
            }
            detail_view::ClipRef::Slot(track, scene) => editor::launcher_clip(self.session()?.project(), track, scene),
        }
    }

    /// Whether a MIDI clip's piano roll is on show: with the switch on Clip, or with the devices
    /// stacked, where Devices opens them beside it and it stays open.
    pub(super) fn piano_roll_on_show(&self) -> bool {
        !self.track_devices
            && (self.detail_showing == detail_view::Showing::Clip
                || self.settings.device_layout == DeviceLayout::Stack
                || self.settings.view.stack_in_piano_roll)
    }

    /// The params that name the clip the piano roll shows in a `note.*` command, if it shows one.
    pub fn piano_roll_address(&self) -> Option<serde_json::Value> {
        if !self.piano_roll_on_show() {
            return None;
        }
        let clip = match self.shown {
            View::Session => self.view.selected_slot.map(|(t, s)| detail_view::ClipRef::Slot(t, s)),
            View::Arrangement => self.arrangement.selected_clip().map(|(t, i)| detail_view::ClipRef::Arrangement(t, i)),
        };
        self.piano_clip(clip).map(|c| c.address)
    }

    /// Whether the keyboard is the piano roll's: it was pressed last and shows one clip's notes.
    /// Then an edit key acts on those notes or on nothing, and never on the clip or the view
    /// behind; only a press in another view takes the keyboard from it.
    pub(super) fn piano_has_keyboard(&self) -> bool {
        self.piano_roll.focused && self.detail_open && self.piano_roll_on_show() && self.piano_shows_the_selection()
    }

    /// The EQ that has the keyboard: the one device picked, its panel (in the chain or expanded)
    /// pressed last, and it has a band selected (or Delete just took its last one) or its expanded
    /// panel is open. Then an edit key acts on its bands or on nothing, as the piano roll's do on
    /// its notes.
    pub(super) fn eq_with_keys(&self) -> Option<(TrackId, detail_view::DeviceAt)> {
        if !self.device_focus || self.device_picks().len() > 1 {
            return None;
        }
        let (track, at) = self.selected_device.clone()?;
        let ctx = self.frame_ctx.as_ref()?;
        let is_eq = self.session().is_some_and(|s| {
            s.project().channel_of_track(track).is_some_and(|ch| {
                suhina_engine::model::device_at(&ch.devices, &at.0)
                    .is_some_and(|d| matches!(&d.kind, suhina_engine::model::DeviceKind::Builtin(id) if id == "eq"))
            })
        });
        let expanded = detail_view::expanded(ctx).is_some_and(|open| open == (track, at.clone()));
        let pressed = crate::detail::eq_curve::pressed_last(ctx, track, &at);
        (is_eq && pressed && (expanded || crate::detail::eq_curve::has_selected_band(ctx, track, &at)))
            .then_some((track, at))
    }

    /// Whether the keyboard is the audio editor's: it, or its clip's panel, was pressed last and it
    /// is on show. Then an edit key acts on its warp markers or on nothing, never on the clip
    /// behind it, as for the piano roll.
    pub(super) fn audio_editor_has_keyboard(&self) -> bool {
        self.audio_editor.focused()
            && self.detail_open
            && self.piano_roll_on_show()
            && self.audio_clip(self.shown_clip()).is_some()
    }

    /// Whether the audio editor keeps the edit key `action` (it has the keyboard, and the key is
    /// not one it lets through). Copy, cut and paste go on to the Arrangement while the editor
    /// has no time selection of its own: a click in the editor to set the play start, then
    /// Ctrl+V, pastes the time selection copied from the tracks there, and Ctrl+C or Ctrl+X acts
    /// on the Arrangement's time selection. The other edit keys never act behind the editor.
    /// On the Notes tab copy and cut are the tab's own, and so is a paste of notes copied there
    /// (`audio_notes_take`).
    pub(super) fn audio_editor_keeps(&self, action: &str) -> bool {
        let passes = matches!(action, "selection.copy" | "selection.cut" | "selection.paste")
            && self.audio_editor.span().is_none();
        self.audio_editor_has_keyboard() && !passes
    }

    /// Whether the audio editor's Notes tab takes the key `action`: the tab is on show, the editor
    /// has the keyboard and the key is one of the piano roll's that the tab has a meaning for
    /// (`audio_editor::is_note_key`). A paste is the tab's only while notes copied on it came
    /// last; after another copy it goes where the editor's paste does.
    pub(super) fn audio_notes_take(&self, action: &str) -> bool {
        use crate::detail::audio_editor::{Tab, is_note_key};
        is_note_key(action)
            && self.audio_editor_has_keyboard()
            && self.audio_editor.tab() == Tab::Notes
            && (action != "selection.paste" || self.copied_last == CopiedLast::ChordNotes)
    }

    /// What a key the Notes tab takes does: it acts on the tab's picked notes, or chooses a tool.
    pub(super) fn audio_note_key(&mut self, action: &str) -> Vec<Action> {
        let Some(clip) = self.audio_clip(self.shown_clip()) else { return Vec::new() };
        let actions = self.audio_editor.note_key(action, &clip);
        self.note_copy_made();
        actions
    }

    /// Notes copied on the audio editor's Notes tab, by a key or by its Copy or Cut button, are
    /// what Ctrl+V pastes next, and the clipboard gets a line so that the window is sent the key
    /// (`clipboard_line`).
    pub(super) fn note_copy_made(&mut self) {
        if self.audio_editor.take_note_copy() {
            self.copied_last = CopiedLast::ChordNotes;
            self.clipboard_write = Some("Suhina: chord notes copied".into());
        }
    }

    /// What Delete does while the audio editor has the keyboard: removes its picked or hovered
    /// warp marker, or nothing.
    pub(super) fn audio_editor_delete(&self) -> Vec<Action> {
        let Some(clip) = self.audio_clip(self.shown_clip()) else { return Vec::new() };
        let action = self.audio_editor.delete_key(&clip);
        action.map(|action| crate::detail::audio_editor::for_joined(&clip, action)).unwrap_or_default()
    }

    /// Whether the piano roll shows the one clip selected: the Launcher's slot, or the only clip
    /// picked in the Arrangement.
    fn piano_shows_the_selection(&self) -> bool {
        match self.shown {
            View::Session => self
                .view
                .selected_slot
                .is_some_and(|(t, s)| self.piano_clip(Some(detail_view::ClipRef::Slot(t, s))).is_some()),
            View::Arrangement => {
                self.arrangement.selected_clips().len() == 1
                    && self
                        .arrangement
                        .selected_clip()
                        .is_some_and(|(t, i)| self.piano_clip(Some(detail_view::ClipRef::Arrangement(t, i))).is_some())
            }
        }
    }

    /// Whether Ctrl+V pastes copied notes into the piano roll although it does not have the keys:
    /// notes were copied last and the piano roll shows the one clip selected.
    pub(super) fn piano_takes_paste(&self) -> bool {
        self.copied_last == CopiedLast::Notes
            && self.session().is_some_and(|s| s.copied_notes().is_some())
            && self.detail_open
            && self.piano_roll_on_show()
            && self.piano_shows_the_selection()
    }

    /// Whether the edit keys act on the piano roll's selected notes although several clips are picked:
    /// it was pressed last and notes of the focused clip are selected. With none, the keys are the
    /// clips'.
    pub(super) fn piano_edits_focused_clip(&self) -> bool {
        self.piano_roll.focused
            && !self.piano_roll.selected.is_empty()
            && self.detail_open
            && self.piano_roll_on_show()
            && self.shown == View::Arrangement
            && self.arrangement.selected_clips().len() > 1
            && self.piano_clip(self.shown_clip()).is_some()
    }

    /// What the loop key (Ctrl+L) does in an audio clip's editor: loops the clip over the editor's
    /// time selection and starts it there, or turns its loop on or off (`AudioEditorState::loop_key`).
    pub(super) fn audio_editor_loop(&self) -> Vec<Action> {
        self.audio_clip(self.shown_clip()).map(|audio| self.audio_editor.loop_key(&audio)).unwrap_or_default()
    }

    /// `actions` with the transients the window found in the background given to the commands
    /// that look for them in a clip's file (`clip.addWarpMarkersAtTransients`,
    /// `clip.quantizeWarpMarkers`, as `transients`), so the analysis never runs on the window's
    /// thread. One whose file's transients are still being found waits, with the commands that
    /// waited before, and goes once they are (the analysis draws the window again then), in the
    /// project it was made in only. One that waits names its clip by id rather than by its slot,
    /// so another clip moved into the slot meanwhile is not the one it edits; a confirmed reset of
    /// a clip's warp (`clip.resetWarp`) drops those waiting for that clip, which would otherwise
    /// put markers back after the reset. One for a file the window holds no samples of goes as it
    /// is. Each frame runs it on the actions the views made, unless a dialog holds them (the
    /// waiting ones then stay); public for tests.
    pub fn with_transients(&mut self, ctx: &egui::Context, actions: Vec<Action>) -> Vec<Action> {
        const LOOKS: [&str; 2] = ["clip.addWarpMarkersAtTransients", "clip.quantizeWarpMarkers"];
        use crate::detail::audio_editor::Transients;
        let project = self.projects.active();
        let reset: Vec<ClipId> = actions
            .iter()
            .filter(|action| action.id == "clip.resetWarp")
            .filter_map(|action| self.addressed_clip(&action.params))
            .collect();
        let waited: Vec<Action> = std::mem::take(&mut self.transients_waiting)
            .into_iter()
            .filter(|(made_in, _)| *made_in == project)
            .map(|(_, action)| action)
            .filter(|action| self.addressed_clip(&action.params).is_none_or(|clip| !reset.contains(&clip)))
            .collect();
        let mut out = Vec::with_capacity(actions.len());
        for mut action in waited.into_iter().chain(actions) {
            if !LOOKS.contains(&action.id) || action.params.get("transients").is_some() {
                out.push(action);
                continue;
            }
            match self.clip_transients(ctx, &action.params) {
                Transients::Ready(seconds) => {
                    if let Some(params) = action.params.as_object_mut() {
                        params.insert("transients".into(), json!(seconds.as_slice()));
                    }
                    out.push(action);
                }
                Transients::Waiting => {
                    self.bind_to_clip(&mut action.params);
                    self.transients_waiting.push((project, action));
                }
                Transients::Unavailable => out.push(action),
            }
        }
        if !self.transients_waiting.is_empty() {
            self.status = Status::Hint("Finding where the notes start…".into());
        }
        out
    }

    /// The id of the clip a `clip.*` command's `params` name in the active project: its `clip`, or
    /// the clip in the slot its `track` and `scene` give.
    pub(super) fn addressed_clip(&self, params: &Value) -> Option<ClipId> {
        let number = |key: &str| params.get(key).and_then(Value::as_u64);
        if let Some(id) = number("clip") {
            return u32::try_from(id).ok().map(ClipId);
        }
        let track = number("track").and_then(|t| u32::try_from(t).ok()).map(TrackId)?;
        let scene = number("scene").and_then(|s| usize::try_from(s).ok())?;
        let project = self.session()?.project();
        let column = project.launcher.columns.iter().find(|c| c.track == track)?;
        column.slots.get(scene)?.clip.as_ref().map(|clip| clip.id)
    }

    /// `params` naming its clip by id (`clip`) in place of the slot (`track` and `scene`) it is in
    /// now, so a command held for later edits that clip wherever it is then, and never another
    /// moved into the slot (ADR 0025). Params that name the clip already, or a slot with no clip,
    /// stay.
    pub(super) fn bind_to_clip(&self, params: &mut Value) {
        if params.get("clip").is_some() || params.get("scene").is_none() {
            return;
        }
        let Some(id) = self.addressed_clip(params) else { return };
        if let Some(map) = params.as_object_mut() {
            map.remove("scene");
            map.remove("track");
            map.insert("clip".into(), json!(id.0));
        }
    }

    /// Where the transients of the file of the clip `params` names (`clip`, or `track` and
    /// `scene`) stand in the window's background analysis.
    fn clip_transients(&self, ctx: &egui::Context, params: &Value) -> crate::detail::audio_editor::Transients {
        use crate::detail::audio_editor::{self as editor, Transients};
        let Some(session) = self.session() else { return Transients::Unavailable };
        let project = session.project();
        let number = |key: &str| params.get(key).and_then(Value::as_u64);
        let track = number("track").and_then(|t| u32::try_from(t).ok()).map(TrackId);
        let clip = match (number("clip"), track, number("scene")) {
            // By id, wherever the clip is: on the arrangement or, for a command that waited, in a
            // slot (`bind_to_clip`).
            (Some(id), _, _) => u32::try_from(id).ok().and_then(|id| editor_clip_by_id(project, ClipId(id))),
            (None, Some(track), Some(scene)) => {
                usize::try_from(scene).ok().and_then(|scene| editor::launcher_clip(project, track, scene))
            }
            _ => None,
        };
        let Some(file) = clip.map(|clip| clip.view.file) else { return Transients::Unavailable };
        match self.waveforms.get(&file) {
            Some(peaks) => editor::file_transients(ctx, &file, peaks),
            None => Transients::Unavailable,
        }
    }

    /// What Quantize (Ctrl+U) does while an audio clip's editor is on show: quantizes its
    /// transients in the time selection, or the whole clip (`AudioEditorState::quantize_key`).
    /// `None` when no audio clip is on show.
    pub(super) fn audio_editor_quantize(&self) -> Option<Option<Action>> {
        if !(self.detail_open && self.piano_roll_on_show()) {
            return None;
        }
        let audio = self.audio_clip(self.shown_clip())?;
        Some(self.audio_editor.quantize_key(&audio))
    }

    /// What a key does in the piano roll, when it shows a clip and has the keyboard.
    pub(super) fn piano_key(&mut self, action: &str) -> Option<Action> {
        if !self.piano_roll_on_show() {
            return None;
        }
        // An audio clip's editor takes the grid keys (Ctrl+1 to Ctrl+4) for its own grid, and the
        // loop key (Ctrl+L) loops the clip over its time selection.
        if let Some(audio) = self.audio_clip(self.shown_clip()) {
            // The loop key is the editor's own (`audio_editor_loop`), as it sends two commands.
            if action == "pianoRoll.loop" {
                return None;
            }
            // Select all (Ctrl+A) selects the whole file, its warp markers picked with it.
            if action == "pianoRoll.selectAll" {
                self.audio_editor.select_all(&audio);
                return None;
            }
            if let Some(grid) = crate::detail::audio_editor::grid_key(action, self.audio_editor.grid()) {
                self.audio_editor.set_grid(grid);
                self.status = Status::Hint(format!("Audio editor grid: {}", grid.label()));
            }
            return None;
        }
        let clip = match self.shown {
            View::Session => self
                .view
                .selected_slot
                .map(|(t, s)| detail_view::ClipRef::Slot(t, s))
                .and_then(|clip| self.piano_clip(Some(clip)))?,
            View::Arrangement => self
                .arrangement
                .selected_clip()
                .map(|(t, i)| detail_view::ClipRef::Arrangement(t, i))
                .and_then(|clip| self.piano_clip(Some(clip)))?,
        };
        // Where playback is, in the clip's placement's input (the arrangement's beat, or the
        // beats since a slot clip's launch); 0.0 while the transport is stopped.
        let playhead = match self.shown {
            View::Arrangement => self.timeline.as_ref().map_or(0.0, |(_, _, t)| t.beat),
            View::Session => {
                let (track, scene) = self.view.selected_slot?;
                self.slot_playhead(track, scene).unwrap_or(0.0)
            }
        };
        let copied = self.session().and_then(Session::copied_notes);
        self.piano_roll.key_action(action, &clip, playhead, copied)
    }

    /// The beats the selected slot's clip has played, while the engine plays that very slot: the
    /// piano roll's playhead for a launcher clip, whose placement starts at the launch.
    pub(super) fn slot_playhead(&self, track: TrackId, scene: usize) -> Option<f64> {
        let monitor = self.session()?.player()?.monitor();
        let column = monitor.track_status(track)?;
        if !monitor.running() || column.status.playing != Some(scene) {
            return None;
        }
        column.elapsed_beats
    }

    /// The piano roll's state: its zoom, scroll and selected notes.
    /// The audio editor's state: its grid, zoom and whether it has the keyboard.
    pub fn audio_editor(&self) -> &crate::detail::audio_editor::AudioEditorState {
        &self.audio_editor
    }

    pub fn piano_roll(&self) -> &PianoRollState {
        &self.piano_roll
    }

    /// The piano roll's state, to change: the ignored render test opens its quantise block with
    /// this, where a click would toggle it back.
    #[doc(hidden)]
    pub fn piano_roll_mut(&mut self) -> &mut PianoRollState {
        &mut self.piano_roll
    }
}

/// The audio editor's view of the clip `id`, wherever it is in `project`: on an arrangement lane
/// or in a launcher slot.
fn editor_clip_by_id(
    project: &suhina_engine::model::Project,
    id: ClipId,
) -> Option<crate::detail::audio_editor::AudioClip> {
    use crate::detail::audio_editor as editor;
    use suhina_engine::model::ClipPlace;
    match project.clip_place(id)? {
        ClipPlace::Lane { lane, .. } => {
            let track = project.arrangement.lanes.get(lane)?.track?;
            editor::arrangement_clip(project, track, id)
        }
        ClipPlace::Slot { column, slot } => {
            let track = project.launcher.columns.get(column)?.track;
            editor::launcher_clip(project, track, slot)
        }
    }
}

/// The width of a detail area stacked beside the view, in a `room` this wide shared with it: at
/// least 180 px, and leaving the view 240 px.
fn detail_width_in(width: f32, room: f32) -> f32 {
    width.clamp(180.0, (room - 240.0).max(180.0))
}

/// The height of a detail area in a row under the view, in a `room` this tall shared with it: at
/// least `least`, and no taller than leaves the view its least height, unless an embedded editor
/// `needs` more. A chain of short panels (a plug-in whose editor is not embedded, or no devices at
/// all) would otherwise keep the area too short to drag up.
fn detail_height_in(height: f32, room: f32, needs: f32, least: f32) -> f32 {
    let most = (room - MIN_VIEW).max(needs.min(room - SPLITTER)).max(least);
    height.clamp(least, most)
}

/// The detail area's splitter: a strip with a grip across its middle, `#detail-splitter` (a
/// `divider`, with `:hover` and `:active`). The strip takes the element's `background-color` and
/// the grip its `color`; without them, the control background and the hint color.
fn paint_splitter(ui: &Ui, splitter: Rect, style: &crate::kit::element::Entered, stacked: bool) {
    let painter = ui.painter_at(splitter);
    painter.rect_filled(splitter, 0.0, style.background());
    let grip = if stacked { Vec2::new(2.0, 32.0) } else { Vec2::new(32.0, 2.0) };
    painter.rect_filled(Rect::from_center_size(splitter.center(), grip), 0.0, style.color());
}

/// What the detail area edits a clip in, for [`DetailInsets::around`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Edits {
    /// Nothing: it shows a row of devices.
    None,
    /// The piano roll, in the clip editor.
    PianoRoll,
    /// A plug-in's editor that edits clips (ARA), in the clip editor with no piano roll round it.
    Plugin,
    /// The audio editor, in the clip editor with no piano roll round it.
    Audio,
}

/// What the detail area's boxes add above and below what they hold: their borders and padding.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct DetailInsets {
    /// Around what the area shows now: [`DetailInsets::devices`] or [`DetailInsets::piano`].
    pub area: f32,
    /// Around a row of devices: the workspace panel's, the detail area's and a device panel's.
    pub devices: f32,
    /// Around the piano roll: the workspace panel's, the clip editor's and the piano roll's.
    pub piano: f32,
}

impl DetailInsets {
    /// The insets inside a workspace panel whose border and padding take `panel` above and below:
    /// the detail area's and a device panel's (`device`, as shown) round a row of devices, the
    /// clip editor's and the piano roll's round the piano roll, and the clip editor's alone round
    /// a plug-in's editor, which no `piano-roll` box holds.
    pub(super) fn around(panel: f32, boxes: detail_view::BoxInsets, device: f32, edits: Edits) -> Self {
        let devices = panel + boxes.detail + device;
        let piano = panel + boxes.editor + boxes.piano;
        let area = match edits {
            Edits::None => devices,
            Edits::PianoRoll => piano,
            Edits::Plugin | Edits::Audio => panel + boxes.editor,
        };
        Self { area, devices, piano }
    }
}
