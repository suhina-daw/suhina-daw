// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! [`Session::execute`] in three steps (#764 › 2): [`Session::prepare`] checks the parameters
//! and works out which undo step and which drag the command belongs to; the command runs, and
//! [`Session::apply`] gives what it added ids and checks the project; [`Session::commit`] is the
//! only step that records undo and tells the player.

use serde_json::Value;
use suhina_model::Project;

use crate::commands::Args;
use crate::commands::{self, CommandKind, CommandSpec, Policy, commands};
use crate::history::{Gesture, Replacing};
use crate::preset_trial::Edit;
use crate::{CommandError, Session, unknown_command};

/// What [`Session::prepare`] works out before a command runs.
struct Prepared<'a> {
    spec: &'static CommandSpec,
    /// The gesture the call names (#1146): one drag's calls make one undo step.
    gesture: Option<&'a str>,
    /// Whether the call joins the gesture that is open.
    joins: bool,
    /// What a command whose calls replace each other ([`Policy::gesture_replaces`]) works on: its
    /// parameters but the gesture and those it changes live.
    target: Option<Value>,
    /// A call that joins an open gesture whose last change was this command on this target: it
    /// runs on the project as it was before that run of calls began.
    replaces: bool,
    /// The edit put a tried preset on the track first, so the player needs the whole graph.
    keeps: bool,
}

impl Session {
    /// Runs the command `id` with JSON `params` and returns its JSON result. An editing command
    /// records one undo step when it changes the project; if it fails, or leaves a project that
    /// does not validate, the project is restored and an error is returned.
    pub fn execute(&mut self, id: &str, params: &Value) -> Result<Value, CommandError> {
        let result = if id == "track.setArm" {
            self.arm(params)
        } else {
            let result = self.run(id, params);
            self.finish_instrument_analysis_command(result.is_ok());
            self.refresh_instrument_analysis();
            result
        };
        // A removal takes the selection with it before an undo can bring the object back; a
        // command that leaves it in place keeps it. Undo and redo never adopt a restored clip
        // into an empty selected slot.
        if matches!(id, "edit.undo" | "edit.redo") {
            self.selection.prune_after_history(&self.project);
        } else {
            self.selection.prune(&self.project);
        }
        self.prune_trial();
        // A copied sender lets go of a destination as soon as it is gone, before a track added
        // later can take its id.
        self.clipboards.whole_tracks.prune(&self.project);
        result
    }

    fn run(&mut self, id: &str, params: &Value) -> Result<Value, CommandError> {
        self.pending_disk_changes.clear();
        let original = crate::preset_trial::removes_original(self, id, params);
        let params = original.as_ref().unwrap_or(params);
        let mut prepared = self.prepare(id, params)?;
        let mut kept = None;
        if self.preset_trial.is_some() && prepared.spec.kind == CommandKind::EDIT {
            match crate::preset_trial::before_edit(self, id, params)? {
                Edit::Runs => {}
                Edit::Done(value) => return Ok(value),
                Edit::Keeps(put) => {
                    kept = Some(put);
                    self.history.gesture = None;
                    (prepared.joins, prepared.replaces, prepared.keeps) = (false, false, true);
                }
            }
        }
        let spec = prepared.spec;
        match spec.kind {
            CommandKind::HISTORY => {
                let scenes = self.project.launcher.clone();
                let value = (spec.run)(self, params)?;
                let shift = suhina_engine::SceneShift::between(&scenes, &self.project.launcher);
                self.update_player(shift)?;
                // Undo may have changed what an armed track hears.
                self.send_armed();
                Ok(value)
            }
            // A drag's later call that only sets a device's values (#1724's trace: each such
            // call cost 15–21 ms in a large project, the whole project cloned, checked and
            // compared for one value). The first call of the drag went the full way below and
            // made the undo step; this one changes only the device's values, which no check of
            // the project looks at, so it keeps and compares those alone.
            CommandKind::EDIT
                if prepared.joins && prepared.target.is_none() && crate::devices::VALUE_EDITS.contains(&spec.id) =>
            {
                // The drag's first call may have been on another track's device.
                let track = commands::track_or_main_id(&self.project, params)?;
                crate::freeze_lock::refuse(&self.project, track, "devices")?;
                let kept = crate::devices::values_of(self, params)?;
                match (spec.run)(self, params) {
                    Ok(value) => {
                        let changed = crate::devices::values_of(self, params).map_or(true, |now| now != kept);
                        if changed {
                            self.record(&prepared, None, None)?;
                        }
                        Ok(value)
                    }
                    Err(e) => {
                        crate::devices::restore_values(self, params, kept);
                        Err(e)
                    }
                }
            }
            CommandKind::EDIT => {
                let before = self.project.clone();
                // A live value that replaces the last one runs on the project as the step found
                // it (the top of the undo stack, which the open step pushed); `before` stays the
                // project as shown, so the player hears the change.
                if prepared.replaces
                    && let Some(replacing) = self.history.gesture.as_ref().and_then(|g| g.replacing.as_ref())
                {
                    self.project = replacing.base.clone();
                }
                match self.apply(&prepared, params, &before) {
                    Ok(value) => {
                        if let Err(error) = self.flush_pending_disk_changes() {
                            self.pending_disk_changes.clear();
                            self.project = before;
                            if let Some(kept) = kept {
                                kept.take_back(self);
                            }
                            return Err(error);
                        }
                        match kept {
                            Some(kept) if self.project == before && self.pending_disk_changes.is_empty() => {
                                kept.take_back(self);
                                return Ok(value);
                            }
                            Some(kept) => kept.settle(self),
                            None => {}
                        }
                        self.commit(&prepared, before).map(|()| value)
                    }
                    Err(e) => {
                        self.pending_disk_changes.clear();
                        self.project = before;
                        if let Some(kept) = kept {
                            kept.take_back(self);
                        }
                        Err(e)
                    }
                }
            }
            // Reads, transport, and what runs outside a project's undo history.
            _ => (spec.run)(self, params),
        }
    }

    /// `track.setArm`. An audio track armed while it hears no input then gets one, in an undo
    /// step of its own (`track.setAudioInput`), so recording has something to record (#682): the
    /// default track input ([`Session::default_input`]), or else the input device's first
    /// channels (a stereo pair where there are two). The arm runs first, so a request it refuses
    /// changes nothing. Only a track on a regular mixer strip is given one: a return or a group
    /// records nothing. The result says which in `input_given`, or with `no_input` that there was
    /// none to give.
    fn arm(&mut self, params: &Value) -> Result<Value, CommandError> {
        use suhina_model::InputChannels;
        let arming = Args::new(params).value("armed").and_then(Value::as_bool) == Some(true);
        let hears_nothing = |s: &Self| {
            let track = commands::track_id(&s.project, params).ok()?;
            s.project
                .track(track)
                .filter(|t| {
                    crate::records_audio(t, &s.project.channels) && t.audio_input.channels == InputChannels::None
                })
                .map(|_| track)
        };
        let track = if arming { hears_nothing(self) } else { None };
        let mut value = self.run("track.setArm", params)?;
        let Some(track) = track else { return Ok(value) };
        let first = || {
            let channels = self.player().and_then(crate::Player::output_info).map_or(0, |i| i.input_channels);
            match channels {
                0 => None,
                1 => Some(InputChannels::Mono(1)),
                _ => Some(InputChannels::Stereo(1)),
            }
        };
        match self.default_input().or_else(first) {
            Some(input) => {
                let text = commands::input_channels_text(input);
                self.run("track.setAudioInput", &serde_json::json!({ "track": track.0, "input": text }))?;
                value["input_given"] = Value::String(text);
            }
            None => value["no_input"] = Value::Bool(true),
        }
        Ok(value)
    }

    /// Before a command runs: finds it, checks its parameters, and for an edit, works out which
    /// undo step and which drag it belongs to. A clip named by id is found by the command itself,
    /// where it reads its parameters (`commands::named_clip`).
    fn prepare<'a>(&mut self, id: &str, params: &'a Value) -> Result<Prepared<'a>, CommandError> {
        let spec = commands().iter().find(|c| c.id == id).ok_or_else(|| unknown_command(id))?;
        // A command that takes `gesture` makes one undo step of a drag's calls (#1146).
        let gesture = match spec.params.iter().any(|p| p.name == "gesture") {
            true => gesture_of(params)?,
            false => None,
        };
        commands::check_params(id, spec.params, params)?;
        let target = replace_target(spec, params);
        let mut prepared = Prepared { spec, gesture, target, joins: false, replaces: false, keeps: false };
        match spec.kind {
            // Undo and redo end the gesture first, then undo or redo it as one step.
            CommandKind::HISTORY => self.history.gesture = None,
            CommandKind::EDIT => {
                self.sync.param_edits.clear();
                self.sync.mixer_edits.clear();
                self.sync.envelope_edit = None;
                self.sync.mapping_edit = None;
                self.sync.unheard = false;
                let open = self.history.gesture.as_ref();
                prepared.joins = gesture.is_some() && open.map(|g| g.id.as_str()) == gesture;
                if !prepared.joins {
                    // Any other edit, or a call with another gesture, ends the one that is open.
                    self.history.gesture = None;
                }
                prepared.replaces =
                    prepared.joins
                        && prepared.target.is_some()
                        && self.history.gesture.as_ref().and_then(|g| g.replacing.as_ref()).is_some_and(|last| {
                            last.command == spec.id && Some(&last.target) == prepared.target.as_ref()
                        });
            }
            _ => {}
        }
        Ok(prepared)
    }

    /// `history.endGesture {gesture}`: closes the gesture if it is the open one. Whether it was.
    pub(crate) fn end_gesture(&mut self, gesture: &str) -> bool {
        let open = self.history.gesture.as_ref().is_some_and(|g| g.id == gesture);
        if open {
            self.history.gesture = None;
        }
        open
    }

    /// Runs an edit on the project, gives what it added an id and keeps the tracks' colors, and
    /// fails when what is left does not validate. The caller puts `before` back on an error.
    fn apply(&mut self, prepared: &Prepared, params: &Value, before: &Project) -> Result<Value, CommandError> {
        // A plug-in an earlier build took for an ARA one is no longer its chain's clip host, in
        // this edit's undo step, before the edit sees the chain (#1673).
        let mut mended = None;
        if prepared.spec.id.starts_with("device.") && crate::clip_ara::drop_false_hosts(self) {
            mended = Some(self.project.clone());
        }
        // What is added while a preset is tried gets no id of the tried device's.
        let counter = self.project.next_id;
        let apart = if self.preset_trial.is_some() { counter.max(self.trial_ids) } else { counter };
        self.project.next_id = apart;
        let mut value = (prepared.spec.run)(self, params)?;
        // The Launcher's columns follow the tracks' order, so a moved track takes its strip and
        // clip slots with it in surface programs and the window alike.
        self.project.order_launcher_columns();
        if prepared.spec.id.starts_with("device.") {
            crate::devices::follow_instruments(self, before);
            if prepared.spec.id == "device.add" {
                crate::devices::follow_preset(self, params, &value);
            }
            crate::clip_ara::check_unique_hosts(before, &self.project)?;
            crate::clip_ara::keep_hosts_first(&mut self.project);
            crate::clip_ara::keep_legacy_owners(before, &mut self.project);
            // A clip whose clip host was removed (or is no host now) plays as it is.
            let tracks: Vec<_> = self.project.tracks.iter().map(|t| t.id).collect();
            crate::clip_ara::drop_lost_hosts(&mut self.project, &tracks);
        }
        // A lane, clip, scene or device the command added without an id gets one now.
        self.project.assign_ids()?;
        if self.project.next_id == apart {
            self.project.next_id = counter;
        }
        // A macro mapping whose device was removed or left its group goes with it.
        self.project.drop_lost_mappings();
        // Any modulation mapping an edit or pruning removed may still have host echoes in flight.
        crate::devices::remember_removed_modulations(self, before);
        if prepared.spec.id.starts_with("device.") || prepared.spec.id == "pad.loadSample" {
            crate::devices::name_new_devices(&self.project, params, before, &mut value);
        }
        crate::freeze_lock::check(prepared.spec.id, mended.as_ref().unwrap_or(before), &self.project)?;
        self.keep_track_colors(before);
        if matches!(prepared.spec.id, "clip.create" | "clip.addFiles") {
            self.color_new_clips(before);
        }
        match self.project.validate() {
            Ok(()) => Ok(value),
            Err(errors) => {
                Err(CommandError::new(format!("{} would leave an invalid project: {errors:?}", prepared.spec.id)))
            }
        }
    }

    /// Writes the disk changes an edit prepared only after the project edit passed validation,
    /// keeping them staged for the undo step. On failure the caller restores the project; the
    /// atomic writes leave the files as they were.
    fn flush_pending_disk_changes(&mut self) -> Result<(), CommandError> {
        if self.pending_disk_changes.is_empty() {
            return Ok(());
        }
        let changes = std::mem::take(&mut self.pending_disk_changes);
        crate::history::apply_disk_changes(&changes, true).map_err(CommandError::new)?;
        self.pending_disk_changes = changes;
        Ok(())
    }

    /// After an edit that went through: records the undo step it makes (or joins the step its drag
    /// is making), and sends the change to the player as parameter or fader messages, or as a new
    /// graph. The only step that touches undo and the player.
    fn commit(&mut self, prepared: &Prepared, before: Project) -> Result<(), CommandError> {
        let changed = self.project != before;
        if changed || !self.pending_disk_changes.is_empty() {
            let shift =
                changed.then(|| suhina_engine::SceneShift::between(&before.launcher, &self.project.launcher)).flatten();
            self.record(prepared, Some(before), shift)?;
        } else {
            self.pending_disk_changes.clear();
        }
        Ok(())
    }

    /// Records a change that went through, as [`Session::commit`] describes: `before` is the
    /// project before it, which a call that joins the open gesture does not need (its step was
    /// made by the gesture's first call) and the light path of value edits does not keep.
    fn record(
        &mut self,
        prepared: &Prepared,
        before: Option<Project>,
        shift: Option<suhina_engine::SceneShift>,
    ) -> Result<(), CommandError> {
        self.history.changes = self.history.changes.wrapping_add(1);
        let changes = std::mem::take(&mut self.sync.param_edits);
        let disk = std::mem::take(&mut self.pending_disk_changes);
        // The first call of a gesture, or an edit outside one, makes a step; a call that joins
        // the open gesture adds to its step. The gesture opens with its first change.
        // A command whose calls replace each other keeps what the gesture changed before its
        // run of calls: it replaces its own last change only.
        let kept = if prepared.replaces { self.history.gesture.take().and_then(|g| g.replacing) } else { None };
        let replacing = match (kept, &prepared.target) {
            (Some(last), _) => Some(last),
            (None, Some(target)) => before.as_ref().map(|base| Replacing {
                command: prepared.spec.id,
                target: target.clone(),
                base: base.clone(),
            }),
            (None, None) => None,
        };
        if prepared.joins {
            self.history.redo.clear();
            if !disk.is_empty()
                && let Some(step) = self.history.undo.last_mut()
            {
                step.disk.extend(disk);
            }
        } else if let Some(before) = before {
            self.push_undo_with_disk(before, disk);
        }
        self.history.gesture = prepared.gesture.map(|id| Gesture { id: id.to_owned(), replacing });
        // A parameter change goes to the engine as a message; anything else, or a message
        // that cannot be sent, as a new graph.
        let mixer = std::mem::take(&mut self.sync.mixer_edits);
        let envelope = self.sync.envelope_edit.take();
        let mapping = self.sync.mapping_edit.take();
        // An edit that changes nothing the engine plays (a color, a name, a marker) keeps the
        // playing graph: coloring every clip of a large project built a graph for each of
        // them, six seconds in all.
        let unheard = !prepared.spec.policy.heard || std::mem::take(&mut self.sync.unheard);
        // What a frozen track plays changed: no message reaches its file, so it goes live with a
        // new graph.
        let thawed = self.drop_stale_freezes();
        let sent = !thawed
            && !prepared.keeps
            && (unheard
                || match (changes.is_empty(), mixer.is_empty(), self.sync.player.as_mut()) {
                    (false, _, Some(player)) => {
                        changes.into_iter().all(|change| player.set_device_param(change).is_ok())
                    }
                    (true, false, Some(player)) => {
                        mixer.into_iter().all(|change| player.set_device_param(change).is_ok())
                    }
                    (true, true, Some(player)) => {
                        mapping.is_some_and(|edit| player.set_mapping_range(edit).is_ok())
                            || envelope.is_some_and(|(lane, index)| {
                                let clip = self.project.arrangement.lanes.get(lane).and_then(|l| l.clips.get(index));
                                clip.is_some_and(|clip| player.set_clip_envelope(lane, index, clip).is_ok())
                            })
                    }
                    _ => false,
                });
        if !sent {
            match self.follow_player(shift) {
                Ok(()) => self.sync.behind = false,
                // A drag sends a value every frame and may outrun the engine taking new
                // graphs: the engine catches up on a later frame. Any other failure (a graph
                // that cannot be built) is the edit's error, as outside a gesture.
                Err(lag) if lag.transient && prepared.gesture.is_some() => self.sync.behind = true,
                Err(lag) => return Err(lag.error),
            }
            // The edit may have changed what an armed track hears.
            self.send_armed();
        }
        Ok(())
    }
}

/// What a call of a command whose calls replace each other works on: its parameters but the
/// `gesture` and those the command changes live. None for any other command.
fn replace_target(spec: &CommandSpec, params: &Value) -> Option<Value> {
    let Policy { gesture_replaces: live, .. } = spec.policy;
    let mut target = params.as_object()?.clone();
    if live.is_empty() {
        return None;
    }
    target.remove("gesture");
    for name in live {
        target.remove(*name);
    }
    Some(Value::Object(target))
}

/// The `gesture` of a call: 1 to 128 bytes of text, or none.
fn gesture_of(params: &Value) -> Result<Option<&str>, CommandError> {
    match Args::new(params).value("gesture") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if !s.is_empty() && s.len() <= 128 => Ok(Some(s.as_str())),
        Some(_) => Err("gesture must be 1 to 128 bytes of text".into()),
    }
}
