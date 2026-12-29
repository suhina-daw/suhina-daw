// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Durable export jobs. A worker dispatches the same commands as a session, taking the
//! project's current state only for `queue.add`. Running and editing work on the capture
//! even when the session now belongs to another project (docs/spec/export-matrix.md).

mod capture;
mod presets;
mod store;
pub use presets::preset;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use suhina_model::Project;

use crate::commands::{Args, check_params, optional, param};
use crate::{
    CommandError, CommandKind, CommandSpec, EXPORT_CANCELLED, Effect, ExportData, ExportProgress, Param, ParamType,
    PathKind, Policy, Session, Target, export_from_with_progress, export_preview,
};
use capture::Capture;
pub use capture::{media_origins, media_problems};
use store::{Index, Store};

const NAME: Param = param("name", ParamType::Text, "export preset name");
const JOB: Param = param("job", ParamType::Integer, "the job number from queue.list");
const PATH: Param = param("path", ParamType::Path(PathKind::WriteFolder), "the destination folder");
const MATRIX: Param =
    param("matrix", ParamType::ExportMatrix, "the same ranges, formats and file pattern as project.export");
const OVERWRITE: Param = optional("overwrite", ParamType::Bool, "true allows replacing existing outputs for this run");
const EDIT_PATH: Param = Param { required: false, ..PATH };
const EDIT_MATRIX: Param = Param { required: false, ..MATRIX };
const CHANGE: CommandKind = CommandKind::on(Target::Project, Effect::Change);

pub(crate) const COMMANDS: &[CommandSpec] = &[
    CommandSpec {
        id: "queue.presets",
        label: "List reusable export presets and the default",
        params: &[],
        kind: CommandKind::READ,
        policy: Policy::UNHEARD,
        run: |s, p| preset(s.project(), "queue.presets", p),
    },
    CommandSpec {
        id: "queue.presetSave",
        label: "Save reusable export settings and named sources without audio or a destination",
        params: &[
            NAME,
            MATRIX,
            optional("replace", ParamType::Bool, "update an existing preset"),
            optional("default", ParamType::Bool, "apply on opening a fresh export dialog"),
            optional("single", ParamType::Bool, "use the compact view"),
            optional("followSelection", ParamType::Bool, "use the current time selection for a single range"),
        ],
        kind: CHANGE,
        policy: Policy::UNHEARD,
        run: |s, p| preset(s.project(), "queue.presetSave", p),
    },
    CommandSpec {
        id: "queue.presetLoad",
        label: "Match preset sources against the current project and return its export matrix",
        params: &[NAME, optional("tracks", ParamType::Integers, "explicit track IDs in returned binding order")],
        kind: CommandKind::READ,
        policy: Policy::UNHEARD,
        run: |s, p| preset(s.project(), "queue.presetLoad", p),
    },
    CommandSpec {
        id: "queue.presetRemove",
        label: "Remove an export preset without changing queued jobs",
        params: &[NAME],
        kind: CHANGE,
        policy: Policy::UNHEARD,
        run: |s, p| preset(s.project(), "queue.presetRemove", p),
    },
    CommandSpec {
        id: "queue.add",
        label: "Capture this project and its export settings as a new render job",
        params: &[PATH, MATRIX, OVERWRITE],
        kind: CHANGE,
        policy: Policy::UNHEARD,
        run: |s, p| execute(&s.export_data(), "queue.add", p, &ExportProgress::default()),
    },
    CommandSpec {
        id: "queue.list",
        label: "List render jobs, output paths and any problems in queue order",
        params: &[],
        kind: CommandKind::READ,
        policy: Policy::UNHEARD,
        run: |_, _| list(),
    },
    CommandSpec {
        id: "queue.edit",
        label: "Change a render job's output settings while keeping its captured project",
        params: &[JOB, EDIT_PATH, EDIT_MATRIX, OVERWRITE],
        kind: CHANGE,
        policy: Policy::UNHEARD,
        run: |s, p| manage(s, "queue.edit", p),
    },
    CommandSpec {
        id: "queue.duplicate",
        label: "Make another job from a capture, choosing free names if needed",
        params: &[JOB, EDIT_PATH, EDIT_MATRIX],
        kind: CHANGE,
        policy: Policy::UNHEARD,
        run: |s, p| manage(s, "queue.duplicate", p),
    },
    CommandSpec {
        id: "queue.move",
        label: "Move a render job to another position in the queue",
        params: &[JOB, param("index", ParamType::Integer, "new position, starting at zero")],
        kind: CHANGE,
        policy: Policy::UNHEARD,
        run: |s, p| manage(s, "queue.move", p),
    },
    CommandSpec {
        id: "queue.run",
        label: "Render pending jobs in queue order or start a specific job",
        params: &[Param { required: false, ..JOB }],
        kind: CHANGE,
        policy: Policy::UNHEARD,
        run: |s, p| manage(s, "queue.run", p),
    },
    CommandSpec {
        id: "queue.retry",
        label: "Recheck the captured files and resume a paused or failed job",
        params: &[JOB],
        kind: CHANGE,
        policy: Policy::UNHEARD,
        run: |s, p| manage(s, "queue.retry", p),
    },
    CommandSpec {
        id: "queue.cancel",
        label: "Stop a render job and leave it paused",
        params: &[JOB],
        kind: CHANGE,
        policy: Policy::UNHEARD,
        run: |s, p| manage(s, "queue.cancel", p),
    },
    CommandSpec {
        id: "queue.remove",
        label: "Remove a render job and release any private files only it needs",
        params: &[JOB],
        kind: CHANGE,
        policy: Policy::UNHEARD,
        run: |s, p| manage(s, "queue.remove", p),
    },
    CommandSpec {
        id: "queue.relink",
        label: "Find the missing media of a render job at a new path",
        params: &[
            JOB,
            param("source", ParamType::Text, "a file key from the job's missing list"),
            param("path", ParamType::Path(PathKind::File), "the recovered file"),
        ],
        kind: CHANGE,
        policy: Policy::UNHEARD,
        run: |s, p| manage(s, "queue.relink", p),
    },
];

static DATA_FOLDER: OnceLock<PathBuf> = OnceLock::new();

/// Set the desktop's data folder at startup, including its command-line override.
pub fn set_data_folder(folder: PathBuf) {
    let _ = DATA_FOLDER.set(folder);
}

fn directory() -> Result<PathBuf, CommandError> {
    DATA_FOLDER
        .get()
        .cloned()
        .or_else(suhina_plugins::library::data_folder)
        .map(|p| p.join("render-queue"))
        .ok_or_else(|| "no data folder for the render queue".into())
}

impl Session {
    /// Presets resolve track names without loading any plug-in state or audio.
    pub fn queue_command_context(&self, id: &str) -> ExportData {
        let mut data = self.queue_context();
        if matches!(id, "queue.presetSave" | "queue.presetLoad") {
            data.project = self.project().clone();
        }
        data
    }

    /// The environment for an existing job. No interaction with the current project's
    /// plug-ins, audio or history. Use the export gather for a new job instead.
    pub fn queue_context(&self) -> ExportData {
        ExportData {
            project: Project::default(),
            warnings: vec![],
            audio: Default::default(),
            assets: Default::default(),
            plugins: self.plugins.env_handle(),
            folder: None,
            trusted: Default::default(),
            title: String::new(),
            implicit_tones: false,
            frozen: Default::default(),
            origins: Default::default(),
            imported_media: vec![],
        }
    }
}

fn manage(session: &Session, id: &str, params: &Value) -> Result<Value, CommandError> {
    execute(&session.queue_context(), id, params, &ExportProgress::default())
}

/// Read the queue metadata. An interrupted worker leaves its job paused.
pub fn list() -> Result<Value, CommandError> {
    Store::desktop(directory()?).list()
}

/// Preview an edit against the captured project, which may have since been closed.
pub fn preview(job: u64, path: &Path, matrix: &Value) -> Result<Vec<PathBuf>, CommandError> {
    let store = Store::desktop(directory()?);
    let (_lock, index) = store.read()?;
    let item = index.find(job)?;
    let project = item.capture()?.project(&store)?;
    export_preview(&project, &item.title, path, &dated(matrix, item.matrix.get("date"))?)
}

/// Worker entry point for the desktop and CLI.
pub fn execute(data: &ExportData, id: &str, params: &Value, progress: &ExportProgress) -> Result<Value, CommandError> {
    Store::desktop(directory()?).dispatch(data, id, params, progress)
}

/// Worker entry point for an agent. The workspace supplies its canonical roots on each
/// call. An agent never sees or runs a desktop job, even when the output folder is shared.
pub fn execute_confined(
    data: &ExportData,
    id: &str,
    params: &Value,
    progress: &ExportProgress,
    read_roots: &[PathBuf],
    write_roots: &[PathBuf],
) -> Result<Value, CommandError> {
    Store::confined(directory()?, read_roots, write_roots)?.dispatch(data, id, params, progress)
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Status {
    Pending,
    Running,
    Paused,
    Attention,
    Finished,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Job {
    job: u64,
    title: String,
    path: PathBuf,
    matrix: Value,
    overwrite: bool,
    files: Vec<PathBuf>,
    status: Status,
    error: String,
    missing: Vec<String>,
    capture: Option<Capture>,
    warnings: Vec<String>,
}

impl Job {
    fn capture(&self) -> Result<&Capture, CommandError> {
        self.capture.as_ref().ok_or_else(|| "this job is finished and its private files have been released".into())
    }

    fn problem(&mut self, error: impl Into<String>) {
        self.status = Status::Attention;
        self.error = error.into();
    }

    fn check(&mut self, store: &Store, project: &Project, index: &Index, duplicate: bool) -> Result<(), CommandError> {
        let mut files = export_preview(project, &self.title, &self.path, &self.matrix)?;
        store.outputs(&self.path, &files)?;
        if duplicate
            && (index.conflict(self.job, &files).is_some()
                || files.iter().any(|file| file.try_exists().unwrap_or(true)))
        {
            let key = if self.matrix["suffix"].as_str().is_some_and(|s| !s.is_empty()) { "suffix" } else { "pattern" };
            let pattern = self.matrix[key].as_str().unwrap_or("{range} - {source}").to_string();
            for n in 2..=1024 {
                self.matrix[key] = json!(format!("{pattern} ({n})"));
                files = export_preview(project, &self.title, &self.path, &self.matrix)?;
                store.outputs(&self.path, &files)?;
                if index.conflict(self.job, &files).is_none()
                    && files.iter().all(|file| matches!(file.try_exists(), Ok(false)))
                {
                    break;
                }
            }
        }
        if let Some(file) = index.conflict(self.job, &files) {
            return Err(format!("another job writes {} — choose another name", file.display()).into());
        }
        self.files = files;
        self.status = Status::Pending;
        self.error.clear();
        if let Some(file) = self.files.iter().find(|f| !self.overwrite && f.try_exists().unwrap_or(true)) {
            self.problem(format!("{} already exists. Choose another name or confirm replacement.", file.display()));
        } else if !self.missing.is_empty() {
            self.problem("Missing media. Locate the file and retry.");
        } else if !self.warnings.is_empty() {
            self.problem(self.warnings.join("\n"));
        }
        Ok(())
    }
}

fn dated(matrix: &Value, old: Option<&Value>) -> Result<Value, CommandError> {
    let mut result = matrix.clone();
    let obj = result.as_object_mut().ok_or("matrix must be an object")?;
    if obj.get("date").is_none_or(Value::is_null) {
        let date =
            old.cloned().unwrap_or_else(|| json!(crate::backup::file_stamp_now().chars().take(10).collect::<String>()));
        obj.insert("date".into(), date);
    }
    Ok(result)
}

impl Store<'_> {
    fn dispatch(
        &self,
        data: &ExportData,
        id: &str,
        params: &Value,
        progress: &ExportProgress,
    ) -> Result<Value, CommandError> {
        if id.starts_with("queue.preset") {
            return self.preset(&data.project, id, params);
        }
        let spec = COMMANDS.iter().find(|s| s.id == id).ok_or("unknown render queue command")?;
        check_params(id, spec.params, params)?;
        let args = Args::new(params);
        let job = args.opt_index("job", "from queue.list")?.map(|n| n as u64);
        match id {
            "queue.list" => return self.list(),
            "queue.run" | "queue.retry" => return self.run(data, job, progress),
            _ => {}
        }
        let (_lock, mut index) = self.read()?;
        let result = if id == "queue.add" {
            let path = self.destination(args.raw_str("path").ok_or("choose a folder")?)?;
            let matrix = dated(args.value("matrix").ok_or("choose export settings")?, None)?;
            let mut item = Job {
                job: index.allocate()?,
                title: data.title.clone(),
                path,
                matrix,
                overwrite: args.flag("overwrite")?,
                files: vec![],
                status: Status::Pending,
                error: String::new(),
                missing: vec![],
                capture: None,
                warnings: data.warnings.clone(),
            };
            item.check(self, &data.project, &index, false)?;
            let capture =
                Capture::new(self, data, &mut item.missing, progress).inspect_err(|_| self.collect(&index))?;
            if !item.missing.is_empty() {
                item.problem("Missing media. Locate the file and retry.");
            }
            item.capture = Some(capture);
            let number = item.job;
            index.jobs.push(item);
            number
        } else {
            self.modify(&mut index, job.ok_or("choose a job")?, id, args, progress)?
        };
        if let Err(error) = self.save(&index) {
            if id == "queue.add" {
                index.jobs.pop();
                self.collect(&index);
            }
            return Err(error);
        }
        Ok(index.summary(Some(result)))
    }

    fn modify(
        &self,
        index: &mut Index,
        job: u64,
        id: &str,
        args: Args<'_>,
        progress: &ExportProgress,
    ) -> Result<u64, CommandError> {
        let pos = index.position(job)?;
        let mut item = index.jobs.get(pos).cloned().ok_or("unknown job")?;
        if item.status == Status::Running && !matches!(id, "queue.cancel" | "queue.move") {
            return Err("cancel the running job before changing it".into());
        }
        match id {
            "queue.remove" => {
                index.jobs.remove(pos);
                return Ok(job);
            }
            "queue.move" => {
                let to = args.index("index", "from zero")?;
                if to >= index.jobs.len() {
                    return Err("index is outside the queue".into());
                }
                let moving = index.jobs.remove(pos);
                index.jobs.insert(to, moving);
                return Ok(job);
            }
            "queue.cancel" if item.status == Status::Running => {
                self.request_cancel(job)?;
                return Ok(job);
            }
            "queue.cancel" => {
                item.capture()?;
                item.status = Status::Paused;
            }
            "queue.edit" | "queue.duplicate" => {
                let project = item.capture()?.project(self)?;
                let duplicate = id == "queue.duplicate";
                if duplicate {
                    item.job = index.allocate()?;
                }
                if let Some(path) = args.raw_str("path") {
                    item.path = self.destination(path)?;
                }
                if let Some(matrix) = args.value("matrix") {
                    item.matrix = dated(matrix, item.matrix.get("date"))?;
                }
                item.overwrite = args.flag("overwrite")?;
                item.check(self, &project, index, duplicate)?;
                if duplicate {
                    let new = item.job;
                    index.jobs.push(item);
                    return Ok(new);
                }
            }
            "queue.relink" => {
                let source = args.raw_str("source").ok_or("select a missing file")?;
                let path = Path::new(args.raw_str("path").ok_or("choose a recovered file")?);
                if !item.missing.iter().any(|key| key == source) {
                    return Err("the job has no such missing file".into());
                }
                let capture = item.capture.as_mut().ok_or("this job has finished")?;
                capture.relink(self, source, path, progress)?;
                item.missing.retain(|key| key != source);
                if item.missing.is_empty() {
                    item.status = Status::Pending;
                    item.error.clear();
                }
            }
            _ => return Err("unknown queue operation".into()),
        }
        *index.jobs.get_mut(pos).ok_or("unknown job")? = item;
        Ok(job)
    }
}

impl Store<'_> {
    /// Claim one job at a time. Never hold the index lock while decoding or rendering:
    /// another window or process can list, cancel and manage the remaining jobs.
    fn run(
        &self,
        context: &ExportData,
        specific: Option<u64>,
        progress: &ExportProgress,
    ) -> Result<Value, CommandError> {
        let (lock, index) = self.read()?;
        let _runner = self.runner()?.ok_or("the render queue is already running")?;
        if let Some(number) = specific {
            index.find(number)?.capture()?;
        }
        let mut jobs: std::collections::HashSet<_> = index
            .jobs
            .iter()
            .filter(|item| specific.map_or(item.status == Status::Pending, |id| item.job == id))
            .map(|j| j.job)
            .collect();
        drop(lock);
        while !jobs.is_empty() {
            let (lock, mut index) = self.read()?;
            let Some(item) = index
                .jobs
                .iter_mut()
                .find(|j| jobs.contains(&j.job) && (specific.is_some() || j.status == Status::Pending))
            else {
                break;
            };
            let number = item.job;
            jobs.remove(&number);
            let _ = fs::remove_file(self.cancel_path(number));
            item.status = Status::Running;
            item.error.clear();
            item.missing.clear();
            let running = item.clone();
            self.save(&index)?;
            drop(lock);

            let mut missing = Vec::new();
            progress.preparing();
            let result = self.render(context, &running, progress, &mut missing);

            let (_lock, mut index) = self.read()?;
            let item = index.jobs.iter_mut().find(|j| j.job == number).ok_or("the running job has gone")?;
            item.missing = missing;
            // Each consent applies once. An interrupted or partly published set must be
            // inspected before any of its outputs can be replaced again.
            item.overwrite = false;
            match result {
                Ok(summary) => {
                    item.status = Status::Finished;
                    item.capture = None;
                    item.warnings = summary
                        .get("warnings")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect();
                }
                Err(e) if progress.cancelled() || e.message() == EXPORT_CANCELLED => {
                    item.status = Status::Paused;
                    item.error = EXPORT_CANCELLED.into();
                }
                Err(e) => item.problem(e.to_string()),
            }
            self.save(&index)?;
            let _ = fs::remove_file(self.cancel_path(number));
            if progress.cancelled() {
                break;
            }
        }
        let (_lock, index) = self.read()?;
        Ok(index.summary(specific))
    }

    fn render(
        &self,
        context: &ExportData,
        job: &Job,
        progress: &ExportProgress,
        missing: &mut Vec<String>,
    ) -> Result<Value, CommandError> {
        // Cross-process cancellation is translated to the same atomic flag a desktop
        // worker checks between blocks. No file I/O enters the engine callback.
        let cancel = self.cancel_path(job.job);
        std::thread::scope(|scope| {
            let (done, wait) = std::sync::mpsc::channel::<()>();
            let watcher = std::thread::Builder::new()
                .name("suhina-queue-cancel".into())
                .spawn_scoped(scope, move || {
                    while matches!(
                        wait.recv_timeout(Duration::from_millis(50)),
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout)
                    ) {
                        if cancel.exists() {
                            progress.cancel();
                            break;
                        }
                    }
                })
                .map_err(|e| e.to_string())?;
            let result = (|| {
                let input = job.capture()?.restore(self, context, job, progress, missing)?;
                let params = json!({"path":job.path,"matrix":job.matrix,"overwrite":job.overwrite});
                export_from_with_progress(&input, &params, progress)
            })();
            drop(done);
            watcher.join().map_err(|_| "queue cancellation watcher failed")?;
            result
        })
    }
}

#[cfg(test)]
mod tests;
