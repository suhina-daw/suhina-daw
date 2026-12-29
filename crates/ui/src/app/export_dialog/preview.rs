// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Preview the same request that is submitted. Keep a replacement decision tied to the
//! exact request, clearing it on any edit and after every submission.
use super::*;
use std::sync::{Arc, OnceLock};

#[derive(Default, Debug, Clone)]
pub(super) struct Preview {
    pub request: Value,
    result: Arc<OnceLock<Result<Files, String>>>,
    pub replace: bool,
    pub seconds: f64,
    pub bytes: f64,
}

#[derive(Debug)]
pub(super) struct Files {
    pub paths: Vec<PathBuf>,
    pub exists: usize,
    pub reserved: usize,
    pub free_suffix: Option<u32>,
}

fn check(paths: Vec<PathBuf>, reserved: &BTreeSet<String>, root: &Path) -> Result<Files, String> {
    let mut existing = 0;
    let mut queued = 0;
    let mut seen = BTreeSet::new();
    for path in &paths {
        for parent in path.ancestors().skip(1).take_while(|p| p.starts_with(root)) {
            if seen.insert(parent) {
                match parent.symlink_metadata() {
                    Ok(m) if !m.is_dir() => return Err(format!("{} is not a plain folder.", parent.display())),
                    Ok(_) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => return Err(format!("{} · {e}", parent.display())),
                }
            }
        }
        if reserved.contains(&path.to_string_lossy().to_lowercase()) {
            queued += 1;
        }
        match path.symlink_metadata() {
            Ok(meta) if !meta.is_file() => return Err(format!("{} is not a plain file.", path.display())),
            Ok(_) => existing += 1,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("{} · {e}", path.display())),
        }
    }
    let free_suffix = (existing + queued > 0)
        .then(|| {
            (2..=1024).find(|n| {
                paths.iter().all(|p| {
                    let Some(stem) = p.file_stem() else {
                        return false;
                    };
                    let Some(ext) = p.extension() else {
                        return false;
                    };
                    let candidate =
                        p.with_file_name(format!("{} ({n}).{}", stem.to_string_lossy(), ext.to_string_lossy()));
                    !reserved.contains(&candidate.to_string_lossy().to_lowercase())
                        && matches!(candidate.try_exists(), Ok(false))
                })
            })
        })
        .flatten();
    Ok(Files { paths, exists: existing, reserved: queued, free_suffix })
}

impl Preview {
    pub fn files(&self) -> Option<&Files> {
        self.result.get().and_then(|r| r.as_ref().ok())
    }
    pub fn ready(&self) -> bool {
        self.files().is_some_and(|f| f.reserved == 0 && (f.exists == 0 || self.replace))
    }
    pub fn message(&self) -> String {
        match self.result.get() {
            None => "Checking files…".into(),
            Some(Err(e)) => e.clone(),
            Some(Ok(f)) if f.reserved > 0 => format!("{} reserved in the queue", f.reserved),
            Some(Ok(f)) if f.exists > 0 && !self.replace => {
                format!("{} existing file{}", f.exists, if f.exists == 1 { "" } else { "s" })
            }
            Some(Ok(f)) => {
                let count = f.paths.len();
                let action = if self.replace { "Replace · " } else { "" };
                if self.seconds == 0.0 {
                    return format!("{action}{count} file{}", if count == 1 { "" } else { "s" });
                }
                let size = if self.bytes < 10_000.0 {
                    "<0.01 MB".to_owned()
                } else {
                    format!("≈ {:.2} MB", self.bytes / 1e6)
                };
                format!(
                    "{action}{count} file{} · {} · {size}",
                    if count == 1 { "" } else { "s" },
                    duration(self.seconds)
                )
            }
        }
    }
    pub fn show(&self, ui: &mut Ui, open: &mut bool, inks: &Inks) {
        let Some(files) = self.files() else {
            return;
        };
        controls::separator(ui);
        ui.horizontal(|ui| {
            controls::words(ui, &format!("Files · {}", files.paths.len()), inks.secondary);
            if files.paths.len() > 3 && controls::button(ui, if *open { "Show fewer" } else { "Show all" }).clicked() {
                *open = !*open;
            }
        });
        let count = if *open { files.paths.len() } else { files.paths.len().min(3) };
        egui::ScrollArea::vertical().id_salt("file-preview").max_height(240.0).show_rows(
            ui,
            theme::ROW,
            count,
            |ui, visible| {
                for path in files.paths.get(visible).unwrap_or_default() {
                    path_row(ui, &path.display().to_string(), inks);
                }
            },
        );
    }
}

impl ExportDialog {
    pub(super) fn request(&self) -> Result<Value, String> {
        let edit = self.queue.edit.as_ref();
        let matrix = self.matrix || edit.is_some();
        let output = edit.map_or(&self.output, |e| &e.output);
        let mut settings = output.settings(matrix)?;
        let mut request = json!({"path":output.folder.trim()});
        if let Some(edit) = edit {
            request["job"] = json!(edit.id);
            for field in ["project", "date", "ranges"] {
                if let Some(v) = edit.matrix.get(field) {
                    settings[field] = v.clone();
                }
            }
        } else {
            let mut columns = Vec::new();
            let mut cells = 0;
            let formats = output.count(matrix);
            let single = BTreeSet::from([self.single]);
            for (i, column) in self.ranges.iter().enumerate() {
                if !matrix && self.active != i {
                    continue;
                }
                let keys = if matrix { &column.cells } else { &single };
                if keys.is_empty() {
                    continue;
                }
                if !column.valid(&self.clock, self.unit) {
                    return Err(format!("Check the start and end of {}.", column.name));
                }
                cells += keys.len();
                if cells * formats > 4096 {
                    return Err("Choose at most 4096 files.".into());
                }
                let sources = keys
                    .iter()
                    .map(|k| k.params(&self.sources.mixes).ok_or("Select an available source."))
                    .collect::<Result<Vec<_>, _>>()?;
                columns.push(column.params(&self.clock, sources));
            }
            settings["ranges"] = Value::Array(columns);
            settings["project"] = json!(self.title);
            settings["date"] = json!(self.date);
        }
        request["matrix"] = settings;
        Ok(request)
    }

    pub(super) fn refresh(&mut self, project: &Project, ctx: &egui::Context) {
        let request = match self.request() {
            Ok(v) => v,
            Err(error) => {
                self.preview = Preview::default();
                let _ = self.preview.result.set(Err(error));
                return;
            }
        };
        if self.preview.request == request {
            return;
        }
        // A set of aligned stems has one duration. Only the space estimate
        // multiplies that duration by the number of sources and formats.
        let mut seconds = 0.0;
        let mut source_seconds = 0.0;
        if self.queue.edit.is_none() {
            for (i, range) in self.ranges.iter().enumerate() {
                let copies = if self.matrix { range.cells.len() } else { usize::from(i == self.active) };
                if copies > 0 {
                    let span = range.seconds(&self.clock, self.output.extra());
                    seconds += span;
                    source_seconds += span * copies as f64;
                }
            }
        }
        if !self.preview.request.is_null() {
            self.failure = None;
        }
        self.preview = Preview {
            request: request.clone(),
            seconds,
            bytes: source_seconds * self.output.bytes_per_second(self.matrix),
            ..Default::default()
        };
        let root = PathBuf::from(request["path"].as_str().unwrap_or_default());
        let job = request["job"].as_u64();
        let reserved = self.queue.reserved(job);
        let files = if job.is_none() {
            match suhina_session::export_preview(project, &self.title, &root, &request["matrix"]) {
                Ok(paths) if paths.len() <= 4 => {
                    let _ = self.preview.result.set(check(paths, &reserved, &root));
                    return;
                }
                Ok(paths) => Some(paths),
                Err(e) => {
                    let _ = self.preview.result.set(Err(e.message().to_string()));
                    return;
                }
            }
        } else {
            None
        };
        // Looking through a captured project and checking a large set of names are
        // worker operations. An old answer can only complete its own request.
        let result = Arc::downgrade(&self.preview.result);
        let ctx = ctx.clone();
        let spawned = std::thread::Builder::new().name("suhina-export-preview".into()).spawn(move || {
            if result.strong_count() == 0 {
                return;
            }
            let paths = match files {
                Some(paths) => Ok(paths),
                None => suhina_session::export_queue::preview(job.unwrap_or_default(), &root, &request["matrix"])
                    .map_err(String::from),
            };
            if let Some(target) = result.upgrade() {
                let _ = target.set(paths.and_then(|paths| check(paths, &reserved, &root)));
                ctx.request_repaint();
            }
        });
        if let Err(e) = spawned {
            let _ = self.preview.result.set(Err(e.to_string()));
        }
    }

    pub(super) fn keep_both(&mut self, n: u32) {
        let matrix = self.matrix || self.queue.edit.is_some();
        let output = self.queue.edit.as_mut().map_or(&mut self.output, |e| &mut e.output);
        let pattern = self.preview.request["matrix"]["pattern"].as_str().unwrap_or_default();
        let free = format!("{pattern} ({n})");
        if !output.suffix.is_empty() {
            output.suffix.push_str(&format!(" ({n})"));
        } else if matrix {
            output.pattern = free;
        } else {
            output.rename(&free);
        }
        self.preview = Preview::default();
    }
}

pub(super) fn path_row(ui: &mut Ui, path: &str, inks: &Inks) {
    let width = ui.available_width().min(ui.clip_rect().width()).max(0.0);
    let (row, response) = ui.allocate_exact_size(vec2(width, theme::ROW), Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, path));
    table::path_cell(
        ui,
        ui.painter(),
        row,
        response.id.with("path"),
        path,
        theme::ui_font(theme::TEXT_SMALL),
        inks.secondary,
    );
}
