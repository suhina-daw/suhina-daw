// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Queue rows own the identifiers and destinations from the durable queue.
//! Editing settings never changes which project's snapshot supplies the audio.
use super::*;
use std::sync::{Arc, OnceLock};

#[derive(Clone, Debug)]
pub(super) struct Edit {
    pub id: u64,
    pub matrix: Value,
    pub output: Output,
}
#[derive(Clone, Debug, Default)]
pub(super) struct Queue {
    pub open: bool,
    pub edit: Option<Edit>,
    pub jobs: Vec<Value>,
    pub error: Option<String>,
    expanded: BTreeSet<u64>,
    removing: Option<u64>,
    reload: bool,
    last_read: Option<Instant>,
    pending: Option<Arc<OnceLock<Result<Value, String>>>>,
}

impl Queue {
    pub fn load(&mut self) {
        self.reload = true;
    }

    /// Reading the queue can wait for an atomic edit held by another process.
    /// Keep a single outstanding read, also while following a running job.
    pub fn poll(&mut self, ctx: &egui::Context, running: bool) -> bool {
        if let Some(result) = self.pending.as_ref().and_then(|v| v.get()).cloned() {
            self.pending = None;
            match result {
                Ok(mut data) => {
                    self.error = None;
                    let jobs = data["jobs"].as_array_mut().map(std::mem::take).unwrap_or_default();
                    if self.jobs != jobs {
                        self.jobs = jobs;
                        return true;
                    }
                }
                Err(e) => self.error = Some(e),
            }
        }
        let following = running && self.open && self.edit.is_none();
        if self.pending.is_some()
            || !(self.reload || following && self.last_read.is_none_or(|t| t.elapsed().as_millis() > 500))
        {
            return false;
        }
        self.reload = false;
        self.last_read = Some(Instant::now());
        let target = Arc::new(OnceLock::new());
        self.pending = Some(target.clone());
        let ctx = ctx.clone();
        let worker = std::thread::Builder::new().name("suhina-queue-list".into()).spawn(move || {
            let _ = target.set(suhina_session::export_queue::list().map_err(String::from));
            ctx.request_repaint();
        });
        if let Err(e) = worker {
            self.pending = None;
            self.error = Some(e.to_string());
        }
        false
    }
    pub fn receive(&mut self, mut result: Value) {
        self.pending = None;
        self.reload = false;
        self.jobs = result["jobs"].as_array_mut().map(std::mem::take).unwrap_or_default();
        self.error = None;
        self.edit = None;
        self.removing = None;
    }
    pub fn reserved(&self, except: Option<u64>) -> BTreeSet<String> {
        self.jobs
            .iter()
            .filter(|j| j["job"].as_u64() != except && j["status"] != "finished")
            .flat_map(|j| j["files"].as_array().into_iter().flatten())
            .filter_map(Value::as_str)
            .map(str::to_lowercase)
            .collect()
    }
    pub fn rows(&mut self, ui: &mut Ui, inks: &Inks) -> Option<ExportChoice> {
        let mut action = None;
        if let Some(error) = self.error.as_ref() {
            controls::words(ui, error, inks.error);
        }
        if self.jobs.is_empty() && self.pending.is_some() {
            controls::note(ui, "Reading the render queue…");
        } else if self.jobs.is_empty() {
            controls::note(ui, "Add a job from Export audio to keep a private snapshot here.");
        }
        let count = self.jobs.len();
        for (i, job) in self.jobs.iter().enumerate() {
            let Some(id) = job["job"].as_u64() else {
                continue;
            };
            let state = job["status"].as_str().unwrap_or_default();
            let title = job["title"]
                .as_str()
                .filter(|s| !s.is_empty())
                .or_else(|| job["matrix"]["project"].as_str())
                .unwrap_or("Untitled");
            let files = job["files"].as_array().map(Vec::as_slice).unwrap_or_default();
            let (label, color) = match state {
                "attention" => ("Needs attention", inks.warning),
                "paused" => ("Paused", inks.secondary),
                "running" => ("Running", inks.accent),
                "finished" => ("Finished", inks.ok),
                _ => ("Pending", inks.secondary),
            };
            ui.push_id(id, |ui| {
                ui.horizontal_wrapped(|ui| {
                    controls::text(ui, &format!("{}  ·  {title}", i + 1));
                    controls::words(ui, label, color);
                    controls::note(ui, &format!("{} file{}", files.len(), if files.len() == 1 { "" } else { "s" }));
                    if files.len() > 1
                        && controls::button(ui, if self.expanded.contains(&id) { "Collapse" } else { "Show files" })
                            .clicked()
                        && !self.expanded.remove(&id)
                    {
                        self.expanded.insert(id);
                    }
                });
                if let Some(e) = job["error"].as_str().filter(|e| !e.is_empty()) {
                    controls::words(ui, e, inks.warning);
                }
                for warning in job["warnings"].as_array().into_iter().flatten().filter_map(Value::as_str) {
                    controls::words(ui, warning, inks.warning);
                }
                let visible = if self.expanded.contains(&id) { files.len() } else { files.len().min(1) };
                egui::ScrollArea::vertical().id_salt(("job-files", id)).max_height(180.0).show_rows(
                    ui,
                    theme::ROW,
                    visible,
                    |ui, range| {
                        for file in files.get(range).unwrap_or_default().iter().filter_map(Value::as_str) {
                            preview::path_row(ui, file, inks);
                        }
                    },
                );
                ui.horizontal_wrapped(|ui| {
                    let button = |ui: &mut Ui, text: &str| {
                        controls::button_named(ui, text, &format!("{text} job {id}")).clicked()
                    };
                    let run = |command| Some(ExportChoice::Export(ExportJob { command, params: json!({"job":id}) }));
                    if state != "finished" && state != "running" {
                        if state == "pending" && button(ui, "Run") {
                            action = run("queue.run");
                        }
                        if state != "pending" && button(ui, "Retry") {
                            action = run("queue.retry");
                        }
                        if button(ui, "Edit") {
                            self.edit =
                                Some(Edit { id, matrix: job["matrix"].clone(), output: Output::from_queue(job) });
                        }
                        if button(ui, "Duplicate") {
                            action = run("queue.duplicate");
                        }
                        if let Some(missing) = job["missing"].as_array().filter(|m| !m.is_empty())
                            && button(ui, "Missing files…")
                        {
                            action = Some(ExportChoice::Relink(
                                id,
                                missing.iter().filter_map(Value::as_str).map(str::to_owned).collect(),
                            ));
                        }
                    }
                    if matches!(state, "pending" | "running") && button(ui, "Pause") {
                        action = run("queue.cancel");
                    }
                    for (word, target) in
                        [("Move up", i.checked_sub(1)), ("Move down", (i + 1 < count).then_some(i + 1))]
                    {
                        if let Some(index) = target
                            && button(ui, word)
                        {
                            action = Some(ExportChoice::Export(ExportJob {
                                command: "queue.move",
                                params: json!({"job":id,"index":index}),
                            }));
                        }
                    }
                    if state != "running" {
                        if self.removing == Some(id) {
                            if button(ui, "Confirm removal") {
                                action = run("queue.remove");
                            }
                            if button(ui, "Keep") {
                                self.removing = None;
                            }
                        } else if button(ui, "Remove") {
                            self.removing = Some(id);
                        }
                    }
                });
                controls::separator(ui);
            });
        }
        action
    }
}
