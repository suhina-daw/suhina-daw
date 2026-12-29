// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! File › Export as a job: its data gathered over frames, rendered on a worker, and followed to the end.

use super::*;

/// The remembered dialog settings for a project, and whether they still come back after its
/// export finishes. Another project opening Export while the job runs keeps them to show the
/// running job, but clears this so they are not restored once it finishes.
#[derive(Debug, Clone)]
pub(super) struct RememberedExport {
    pub(super) project: ProjectId,
    pub(super) form: ExportDialog,
    pub(super) restore_after_finish: bool,
}

impl App {
    /// File › Export audio…: the dialog filled with the project's own name and folder, a .wav beside
    /// its .suhina file.
    pub(super) fn open_export(&mut self) {
        let Some(id) = self.projects.active() else { return };
        let name = self.projects.name(id).unwrap_or("Untitled").to_string();
        let folder = self
            .own_file(id)
            .and_then(|path| path.parent().map(Path::to_path_buf))
            .unwrap_or_else(|| self.projects_folder());
        if !self.close_settings() {
            return;
        }
        let running = self.export.is_some() || self.export_gather.is_some();
        let saved = match self.export_form.as_ref() {
            Some(remembered) if remembered.project == id && (remembered.restore_after_finish || running) => {
                Some(remembered.form.clone())
            }
            Some(remembered) if running => Some(remembered.form.clone()),
            Some(_) => None,
            None => None,
        };
        // Another project opening Export keeps the running job's form to show it now, but not
        // to restore once the job finishes. A form that is not restorable is dropped when the
        // job is no longer running.
        if running {
            if let Some(remembered) = self.export_form.as_mut()
                && remembered.project != id
            {
                remembered.restore_after_finish = false;
            }
        } else if self
            .export_form
            .as_ref()
            .is_some_and(|remembered| remembered.project != id || !remembered.restore_after_finish)
        {
            self.export_form = None;
        }
        let fresh = saved.is_none();
        let mut export = match saved {
            Some(mut form) => {
                form.focus = false;
                form
            }
            None => {
                let name = name.replace(['/', '\\', '{', '}'], "_");
                ExportDialog::new(folder.join(format!("{name}.wav")))
            }
        };
        // A restarted dialog over an export the worker is still running shows its settings and
        // progress; over one still gathering its states it shows Preparing… with a working Cancel.
        if !running && let Some(session) = self.session() {
            let rate = session.player().map_or(self.settings.audio_sample_rate, |p| p.sample_rate());
            let selection = self.arrangement.time_selection().map(|s| [s.start, s.end]);
            let tracks = if self.shown == View::Arrangement {
                self.arrangement.selected_tracks.clone()
            } else {
                self.view.header_tracks()
            };
            export.opened(session.project(), rate, selection, &tracks, self.own_file(id).is_none(), fresh);
        }
        self.fill_export_dialog(&mut export);
        self.export_dialog = Some(export);
    }

    /// A new export remembers its dialog settings for the project, restorable after it finishes.
    pub(super) fn remember_new_export_dialog(&mut self, state: ExportDialog) {
        if let Some(project) = self.projects.active() {
            self.export_form = Some(RememberedExport { project, form: state, restore_after_finish: true });
        }
    }

    /// Hides the dialog for an export continuing in the background, keeping its settings with
    /// the project that owns the job so File › Export audio… remembers them while it runs and after it
    /// finishes. A form another project already marked non-restorable stays that way.
    pub(super) fn remember_export_dialog(&mut self, state: ExportDialog) {
        let project = self
            .export_project
            .as_ref()
            .map(|(id, _)| *id)
            .or_else(|| self.export_gather.as_ref().map(|(id, ..)| *id))
            .or_else(|| self.projects.active());
        let Some(project) = project else { return };
        if self.projects.active() != Some(project) {
            return;
        }
        let restore_after_finish = match &self.export_form {
            Some(remembered) if remembered.project == project => remembered.restore_after_finish,
            _ => true,
        };
        self.export_form = Some(RememberedExport { project, form: state, restore_after_finish });
    }

    /// Keeps an open export dialog in step with the running export: busy while its worker or
    /// its state gather is going, and the worker's progress snapshot while it is.
    pub(super) fn fill_export_dialog(&self, dialog: &mut ExportDialog) {
        dialog.busy = self.export.is_some() || self.export_gather.is_some();
        dialog.gathering = self.export_gather.is_some();
        dialog.stage_clock = self.export_progress.as_ref().and_then(|progress| progress.stage_clock());
        dialog.current_file = self.export_progress.as_ref().and_then(|progress| progress.current_file());
        dialog.progress = if dialog.busy {
            self.export_progress
                .as_ref()
                .map_or_else(suhina_session::ExportProgressSnapshot::default, |progress| progress.snapshot())
        } else {
            suhina_session::ExportProgressSnapshot::default()
        };
    }

    /// Runs `project.export` on a worker, so the window keeps living while it renders and a
    /// plug-in that answers slowly cannot freeze it. The dialog stays up showing its progress;
    /// [`App::poll_export`] takes the result in.
    pub(super) fn start_export(&mut self, job: ExportJob) {
        let Some(id) = self.projects.active() else { return };
        // One export at a time: starting another would replace the one running's receiver and
        // its result would be lost. The guard holds whatever the dialog says — even one the
        // user closed while its worker was still rendering — and shows the running job again.
        if self.export.is_some() || self.export_gather.is_some() {
            self.status = Status::Error("an export is already running".into());
            let gathering = self.export_gather.is_some();
            let progress = self
                .export_progress
                .as_ref()
                .map_or_else(suhina_session::ExportProgressSnapshot::default, |progress| progress.snapshot());
            if let Some(dialog) = self.export_dialog.as_mut() {
                dialog.busy = true;
                dialog.gathering = gathering;
                dialog.progress = progress;
            }
            return;
        }
        // The running plug-ins' states are gathered over this window's frames, never waited
        // for on its thread ([`App::gather_export`]): a plug-in that answers slowly keeps the
        // window drawing, and the export starts once the states are in, at most a second out.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(1);
        let Some(session) = self.projects.get_mut(id) else { return };
        self.export_progress = Some(std::sync::Arc::new(suhina_session::ExportProgress::default()));
        if !matches!(job.command, "project.export" | "queue.add") {
            let context = session.queue_context();
            self.launch_export(id, "Render queue".into(), job, context);
            return;
        }
        match session.begin_export_gather(deadline) {
            Err(e) => {
                self.export_progress = None;
                if let Some(dialog) = self.export_dialog.as_mut() {
                    dialog.failure = Some(e.message().to_owned());
                }
                self.status = Status::Error(e.message().to_owned());
            }
            Ok(ExportGather::Ready(data)) => {
                let name = self.projects.name(id).unwrap_or("the mix").to_string();
                self.launch_export(id, name, job, *data);
            }
            Ok(ExportGather::Pending) => {
                let name = self.projects.name(id).unwrap_or("the mix").to_string();
                self.export_gather = Some((id, job, deadline, name.clone()));
                if let Some(dialog) = self.export_dialog.as_mut() {
                    dialog.busy = true;
                    dialog.gathering = true;
                    dialog.progress = suhina_session::ExportProgressSnapshot::default();
                }
                self.status = Status::Hint(format!("Exporting {name}…"));
            }
        }
    }

    /// Pumps the gathering export once a frame: when the state reads are in (or their bounded
    /// wait is out), the export's worker starts with the whole data. The frames carry on the
    /// whole time; the waits the state read once made on the window's thread are gone.
    pub(super) fn gather_export(&mut self) {
        let Some((id, job, deadline, name)) =
            self.export_gather.as_ref().map(|(id, job, deadline, name)| (*id, job.clone(), *deadline, name.clone()))
        else {
            return;
        };
        let Some(session) = self.projects.get_mut(id) else {
            // The project was closed while the export gathered: the job stops, said with the
            // name it set out under, and nothing is lost silently. A later export starts over.
            self.export_gather = None;
            self.export_progress = None;
            self.export_project = None;
            self.export_form = None;
            self.export_dialog = None;
            self.status = Status::Error(format!("the export of {name} stopped: the project closed"));
            return;
        };
        if let ExportGather::Ready(data) = session.gather_export_data(deadline) {
            self.export_gather = None;
            self.launch_export(id, name, job, *data);
        }
    }

    /// The export dialog closed over a gathering export: the gather is cancelled — its reads
    /// stand where they are, the late replies change nothing and start nothing. A rendering
    /// export is cancelled by [`App::cancel_export`], which asks the worker to stop.
    pub(super) fn cancel_export_gather(&mut self) {
        let Some((id, _, _, name)) = self.export_gather.take() else { return };
        if let Some(session) = self.projects.get_mut(id) {
            session.cancel_export_gather();
        }
        self.export_progress = None;
        self.status = Status::Hint(format!("the export of {name} was cancelled"));
    }

    /// Cancels the export in flight: a gathering one stops reading its plug-ins' state, a
    /// rendering or encoding one is asked to stop at its next block and remove its staged file.
    /// Cancel reverts the next dialog to the project's defaults.
    pub(super) fn cancel_export(&mut self) {
        self.export_form = None;
        if self.export_gather.is_some() {
            self.cancel_export_gather();
            return;
        }
        let Some(progress) = self.export_progress.as_ref() else { return };
        progress.cancel();
        if let Some((_, name)) = &self.export_project {
            self.status = Status::Hint(format!("the export of {name} was cancelled"));
        }
    }

    /// Spawns the export's worker with already gathered data ([`ExportData`](suhina_session::ExportData)), so the render,
    /// the encoding and every plug-in's part run off the window's thread. The dialogs stay up
    /// showing the progress; [`App::poll_export`] takes the result in. The feedback names the
    /// project the export belongs to, whatever tab shows after.
    pub(super) fn launch_export(
        &mut self,
        id: suhina_session::ProjectId,
        name: String,
        job: ExportJob,
        data: suhina_session::ExportData,
    ) {
        let params = job.params;
        let progress = self
            .export_progress
            .get_or_insert_with(|| std::sync::Arc::new(suhina_session::ExportProgress::default()))
            .clone();
        let worker_progress = progress.clone();
        let (done, receive) = std::sync::mpsc::channel();
        let spawned = std::thread::Builder::new().name("suhina-export".into()).spawn(move || {
            let result = match job.command {
                "project.export" => suhina_session::export_from_with_progress(&data, &params, &worker_progress),
                "queue.relink" => relink_queued_files(&data, &params, &worker_progress),
                command => suhina_session::export_queue::execute(&data, command, &params, &worker_progress),
            };
            let _unheard = done.send(result.map_err(String::from));
        });
        match spawned {
            Ok(_) => {
                self.export = Some(receive);
                self.export_project = Some((id, name.clone()));
                if let Some(dialog) = self.export_dialog.as_mut() {
                    dialog.busy = true;
                    dialog.gathering = false;
                    dialog.progress = progress.snapshot();
                }
                self.status = Status::Hint(format!("Exporting {name}…"));
            }
            Err(e) => {
                self.export_progress = None;
                if let Some(dialog) = self.export_dialog.as_mut() {
                    dialog.busy = false;
                    dialog.gathering = false;
                    dialog.progress = suhina_session::ExportProgressSnapshot::default();
                }
                self.status = Status::Error(format!("could not start the export: {e}"));
            }
        }
    }

    /// Picks up a finished export.
    pub(super) fn poll_export(&mut self, ctx: &egui::Context) {
        self.gather_export();
        if self.export_gather.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(16));
        }
        let Some((_, name)) = self.export_project.as_ref().map(|(id, name)| (*id, name.clone())) else { return };
        let Some(receive) = self.export.take() else { return };
        match receive.try_recv() {
            Ok(result) => {
                let cancelled = self.export_progress.as_ref().is_some_and(|progress| progress.cancelled());
                self.export_progress = None;
                self.export_project = None;
                self.status = match result {
                    Ok(summary) if summary["jobs"].is_array() => {
                        let jobs = summary["jobs"].as_array().into_iter().flatten();
                        let attention = jobs.filter(|j| j["status"] == "attention").count();
                        if let Some(dialog) = self.export_dialog.as_mut() {
                            dialog.busy = false;
                            dialog.gathering = false;
                            dialog.queue_result(summary);
                        }
                        if attention > 0 {
                            Status::Hint(format!("Render queue · {attention} need attention"))
                        } else if cancelled {
                            Status::Hint("Render queue paused".into())
                        } else {
                            Status::Done("Render queue updated".into())
                        }
                    }
                    Ok(summary) => {
                        self.export_dialog = None;
                        let where_to = summary["path"].as_str().unwrap_or("the file").to_string();
                        let warnings = summary["warnings"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(serde_json::Value::as_str)
                            .collect::<Vec<_>>()
                            .join("; ");
                        if warnings.is_empty() {
                            Status::Done(format!("Exported {name} to {where_to}"))
                        } else {
                            Status::Hint(format!("Exported {name} to {where_to}. Warnings: {warnings}"))
                        }
                    }
                    // Cancellation is not a failure: the dialog is gone and the status says so.
                    Err(e) if cancelled && e == suhina_session::EXPORT_CANCELLED => {
                        self.export_dialog = None;
                        Status::Hint(format!("the export of {name} was cancelled"))
                    }
                    // A failed export keeps the dialog open with its settings.
                    Err(e) => {
                        if let Some(dialog) = self.export_dialog.as_mut() {
                            dialog.invalidate();
                            dialog.failure = Some(e.clone());
                            dialog.busy = false;
                            dialog.gathering = false;
                            dialog.progress = suhina_session::ExportProgressSnapshot::default();
                        }
                        Status::Error(format!("{name}: {e}"))
                    }
                };
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                self.export = Some(receive);
                // A frame every 16 ms while the dialog shows its progress bar; 100 ms while the
                // export runs in the background, enough to pick up its result promptly.
                let wait = if self.export_dialog.is_some() { 16 } else { 100 };
                ctx.request_repaint_after(std::time::Duration::from_millis(wait));
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.export_progress = None;
                self.export_project = None;
                if let Some(dialog) = self.export_dialog.as_mut() {
                    dialog.busy = false;
                    dialog.gathering = false;
                    dialog.progress = suhina_session::ExportProgressSnapshot::default();
                }
                self.status = Status::Error(format!("the export of {name} stopped without a result"));
            }
        }
    }
}

/// Keep each command's authority and identity checks. One Apply in Missing files can
/// resolve multiple dependencies, and never invokes the open project's relink command.
fn relink_queued_files(
    data: &suhina_session::ExportData,
    params: &serde_json::Value,
    progress: &suhina_session::ExportProgress,
) -> Result<serde_json::Value, suhina_session::CommandError> {
    let mut result = None;
    for pair in params["files"].as_array().into_iter().flatten() {
        if progress.cancelled() {
            return Err(suhina_session::EXPORT_CANCELLED.into());
        }
        let request = json!({"job":params["job"],"source":pair[0],"path":pair[1]});
        result = Some(suhina_session::export_queue::execute(data, "queue.relink", &request, progress)?);
    }
    result.ok_or_else(|| "Choose a replacement file.".into())
}
