// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Named templates are independent of project saves and queued captures.
//! Applying a preset reconstructs the form. It never submits a job.
use super::*;
use suhina_session::export_queue::preset;

#[derive(Clone, Debug, Default)]
pub(super) struct Presets {
    pub open: bool,
    pub applied: Option<String>,
    pub removing: bool,
    pub error: String,
    names: Vec<String>,
    default: Option<String>,
    name: String,
    use_default: bool,
    follow: bool,
    bindings: Vec<Value>,
}

impl Presets {
    fn list(&mut self, data: &Value) {
        self.names =
            data["presets"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect();
        self.default = data["default"].as_str().map(str::to_owned);
    }
    fn select(&mut self, name: String) {
        self.name = name;
        self.use_default = self.default.as_ref() == Some(&self.name);
        self.removing = false;
        self.bindings.clear();
        self.error.clear();
    }
}

impl ExportDialog {
    pub(super) fn open_default_preset(&mut self, project: &Project) {
        match preset(project, "queue.presets", &json!({})) {
            Ok(data) => {
                self.presets.list(&data);
                if let Some(name) = self.presets.default.clone() {
                    self.presets.select(name);
                    if let Err(e) = self.load_preset(project) {
                        self.presets.open = true;
                        self.presets.error = e;
                    }
                }
            }
            Err(e) => self.failure = Some(e.into()),
        }
    }

    fn preset_settings(&self) -> Result<Value, String> {
        let mut matrix = self.request()?;
        let mut m = matrix["matrix"].take();
        let keep = self
            .ranges
            .iter()
            .enumerate()
            .filter(|(i, r)| if self.matrix { !r.cells.is_empty() } else { *i == self.active });
        let columns = m["ranges"].as_array_mut().ok_or("Select an export range.")?;
        let follow = self.presets.follow && columns.len() == 1;
        for (r, (_, range)) in columns.iter_mut().zip(keep) {
            if (follow || range.whole())
                && let Some(obj) = r.as_object_mut()
            {
                obj.remove("start");
                obj.remove("end");
                obj.remove("frameRate");
            }
        }
        // Keep a project-derived name portable. Literal names entered by the
        // user are retained, and the extension still follows the chosen codec.
        if !self.matrix && m["pattern"] == self.title {
            m["pattern"] = json!("{project}");
        }
        Ok(json!({"name":self.presets.name.trim(),"matrix":m,"single":!self.matrix,
            "followSelection":follow,"default":self.presets.use_default}))
    }

    fn load_preset(&mut self, project: &Project) -> Result<(), String> {
        let mut request = json!({"name":self.presets.name});
        if !self.presets.bindings.is_empty() {
            request["tracks"] = Value::Array(self.presets.bindings.iter().map(|b| b["track"].clone()).collect());
        }
        let data = preset(project, "queue.presetLoad", &request).map_err(String::from)?;
        self.restore_preset(&data)
    }

    fn restore_preset(&mut self, data: &Value) -> Result<(), String> {
        let matrix = &data["matrix"];
        if matrix.is_null() {
            self.presets.bindings = data["bindings"].as_array().cloned().unwrap_or_default();
            self.presets.open = true;
            return Err("Choose a match for each missing or ambiguous source.".into());
        }
        let follow = data["followSelection"] == true;
        let mut mixes = Vec::new();
        let mut ranges = Vec::new();
        for r in matrix["ranges"].as_array().ok_or("Missing preset ranges.")? {
            let cells = r["sources"]
                .as_array()
                .ok_or("Missing sources.")?
                .iter()
                .map(|v| Source::restore(v, &mut mixes))
                .collect::<Result<BTreeSet<_>, _>>()?;
            if !cells.is_empty() {
                ranges.push(Range::restore(&self.clock, r, follow, cells)?);
            }
        }
        let source = ranges.first().and_then(|r| r.cells.first()).copied().ok_or("Empty export preset.")?;
        let mut output = Output::from_queue(&json!({"matrix":matrix,"path":self.output.folder}));
        let stem = if data["single"] == true && output.pattern != "{project}" {
            output.pattern.clone()
        } else {
            self.title.clone()
        };
        output.rename(&stem);
        if data["single"] == true {
            output.pattern = "{source} - {range}".into();
        }
        self.matrix = data["single"] != true;
        self.output = output;
        self.ranges = ranges;
        self.active = 0;
        self.single = source;
        self.sources.replace_mixes(mixes);
        self.inspector = false;
        self.presets.follow = follow;
        self.presets.applied = Some(self.presets.name.clone());
        self.presets.open = false;
        self.presets.bindings.clear();
        self.presets.error.clear();
        self.failure = None;
        self.invalidate();
        Ok(())
    }

    pub(super) fn preset_panel(&mut self, ui: &mut Ui, parts: &Parts, inks: &Inks, project: &Project) {
        let mut apply = false;
        let mut save = false;
        let mut remove = false;
        let mut update = false;
        let state = &mut self.presets;
        panels::pane(ui, parts.middle.shrink(8.0), "export-presets", 300.0, |ui| {
            controls::heading(ui, "Saved presets");
            if state.names.is_empty() {
                controls::note(ui, "No export presets yet.");
            } else {
                ui.horizontal_wrapped(|ui| {
                    let selected =
                        if state.names.contains(&state.name) { state.name.as_str() } else { "Choose preset…" };
                    if let Some(chosen) = combo(ui, "Export preset", selected, 208.0, |ui| {
                        state.names.iter().find(|n| item(ui, n, **n == state.name)).cloned()
                    }) {
                        state.select(chosen);
                    }
                    let known = state.names.contains(&state.name);
                    let ready = state.bindings.iter().all(|b| b["track"].is_number());
                    apply = controls::button_if(ui, "Apply", known && ready).clicked();
                    if state.removing {
                        remove = controls::danger_button(ui, "Confirm delete").clicked();
                        if controls::button(ui, "Keep preset").clicked() {
                            state.removing = false;
                        }
                    } else if controls::button_if(ui, "Delete…", known).clicked() {
                        state.removing = true;
                    }
                });
                if let Some(default) = &state.default {
                    controls::note(ui, &format!("Default · {default}"));
                }
            }
            if !state.bindings.is_empty() {
                controls::separator(ui);
                controls::heading(ui, "Match sources");
                for (i, binding) in state.bindings.iter_mut().enumerate() {
                    let kind = binding["kind"].as_str().unwrap_or_default();
                    let name = binding["name"].as_str().unwrap_or_default();
                    let candidates = self.sources.candidates(kind);
                    let selected = binding["track"].as_u64();
                    let shown = candidates
                        .iter()
                        .find(|(id, _)| Some(u64::from(*id)) == selected)
                        .map_or("Choose source…", |(_, label)| label.as_str());
                    let label = format!("{kind} · {name}");
                    if let Some(id) = ui
                        .push_id(i, |ui| {
                            controls::text(ui, &label);
                            combo(ui, &label, shown, 260.0, |ui| {
                                candidates.iter().find_map(|(id, text)| {
                                    item(ui, text, Some(u64::from(*id)) == selected).then_some(*id)
                                })
                            })
                        })
                        .inner
                    {
                        binding["track"] = json!(id);
                    }
                }
                if controls::button(ui, "Cancel matching").clicked() {
                    state.bindings.clear();
                    state.error.clear();
                }
                return;
            }
            controls::separator(ui);
            controls::heading(ui, "Save current export settings");
            controls::note(ui, "Sources, ranges, file names, formats and processing.");
            controls::note(ui, "Folder and replacement permission stay with this export.");
            ui.horizontal_wrapped(|ui| {
                controls::text(ui, "Name");
                if field(ui, "Preset name", &mut state.name, 200.0).changed() {
                    state.removing = false;
                    state.error.clear();
                    state.use_default = state.default.as_ref() == Some(&state.name);
                }
            });
            if controls::check_box(ui, "Use by default", state.use_default).clicked() {
                state.use_default = !state.use_default;
            }
            let one = !self.matrix || self.ranges.iter().filter(|r| !r.cells.is_empty()).count() == 1;
            if one && controls::check_box(ui, "Follow time selection or whole song", state.follow).clicked() {
                state.follow = !state.follow;
            }
            update = state.names.iter().any(|name| name == state.name.trim());
            save = controls::button_if(
                ui,
                if update { "Update preset" } else { "Save preset" },
                !state.name.trim().is_empty(),
            )
            .clicked();
        });
        let result = if apply {
            self.load_preset(project)
        } else if save || remove {
            let action = if save { "queue.presetSave" } else { "queue.presetRemove" };
            let args = if save {
                self.preset_settings().map(|mut p| {
                    p["replace"] = json!(update);
                    p
                })
            } else {
                Ok(json!({"name":self.presets.name}))
            };
            args.and_then(|p| preset(project, action, &p).map_err(String::from)).map(|data| {
                self.presets.list(&data);
                if remove {
                    if self.presets.applied.as_ref() == Some(&self.presets.name) {
                        self.presets.applied = None;
                    }
                    self.presets.select(String::new());
                } else {
                    self.presets.open = false;
                    self.presets.name = self.presets.name.trim().to_owned();
                    self.presets.applied = Some(self.presets.name.clone());
                }
            })
        } else {
            Ok(())
        };
        if let Err(e) = result {
            self.presets.error = e;
        }
        let mut bottom = ui.new_child(widgets::centered_row(parts.status.shrink(6.0)));
        if self.presets.error.is_empty() {
            controls::note(&mut bottom, "Apply a preset to review its files before exporting.");
        } else {
            controls::words(&mut bottom, &self.presets.error, inks.warning);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn applying_a_preset_keeps_the_local_folder_and_uses_the_new_selection() {
        let p = crate::demo::demo_project();
        let mut d = ExportDialog::new("today/Song.wav".into());
        d.clock = Clock::new(&p, 48000, Some([12.0, 16.0]));
        d.sources.capture(&p, &[]);
        d.preview.replace = true;
        let preset = json!({"followSelection":true,"matrix":{"pattern":"{range}/{source}","prefix":"01-","suffix":"-dry",
            "formats":[{"format":"wav","sampleRate":44100,"bitDepth":"24","dither":true},{"format":"mp3","sampleRate":48000,"mp3Rate":"192"}],
            "ranges":[{"name":"Take","sources":[1,{"name":"Duo","tracks":[1,2],"routed":true}]}]}});
        d.restore_preset(&preset).unwrap();
        let req = d.request().unwrap();
        assert_eq!(req["path"], "today");
        assert!(!d.preview.replace);
        assert!(d.matrix);
        assert_eq!(req["matrix"]["ranges"][0]["start"], 12.0);
        assert_eq!(req["matrix"]["ranges"][0]["end"], 16.0);
        assert_eq!(req["matrix"]["ranges"][0]["sources"], preset["matrix"]["ranges"][0]["sources"]);
        for k in ["prefix", "suffix", "formats", "pattern"] {
            assert_eq!(req["matrix"][k], preset["matrix"][k]);
        }
        assert!(d.preset_settings().unwrap()["matrix"]["ranges"][0].get("start").is_none());
        d.refresh(&p, &egui::Context::default());
        d.keep_both(2);
        assert_eq!(d.request().unwrap()["matrix"]["suffix"], "-dry (2)");
    }
    #[test]
    fn a_missing_source_does_not_replace_the_current_form() {
        let p = crate::demo::demo_project();
        let mut d = ExportDialog::new("today/Song.wav".into());
        d.clock = Clock::new(&p, 48000, None);
        d.ranges = vec![Range::first(&d.clock)];
        let before = d.request().unwrap();
        assert!(
            d.restore_preset(&json!({"matrix":null,"bindings":[{"name":"Bass","kind":"Group","track":null}]})).is_err()
        );
        assert!(d.presets.open);
        assert_eq!(before, d.request().unwrap());
    }
}
