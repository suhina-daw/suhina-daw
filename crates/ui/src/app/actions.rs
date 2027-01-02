// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! What the window does with the actions its views hand it: commands run on the active project, and the window's own actions.

use super::*;
use crate::kit::widgets::{SEND_RANGE, VOLUME_RANGE};

/// What the window points at: its primary track, the device picked in the chain, and the clip the
/// shown view holds. The window's own multi-picks are not part of it.
pub(super) type WindowSelection = (
    Option<TrackId>,
    Option<(TrackId, detail_view::DeviceAt)>,
    Option<(TrackId, ClipId)>,
    Option<(TrackId, usize)>,
    View,
);

impl App {
    /// Runs a window action (`settings::keymap::actions`) on the next frame, as its key would:
    /// for menus outside the window, such as the macOS menu bar.
    pub fn queue_action(&mut self, id: &str) {
        self.queued.push(id.to_owned());
    }

    /// Does one keymap action: the window's own, one on the selection, or a command that needs
    /// no parameters.
    pub fn do_action(&mut self, action: &str, actions: &mut Vec<Action>) {
        let has_project = !self.projects.is_empty();
        match action {
            "settings.open" if self.settings_open => {
                self.close_settings();
            }
            "settings.open" => self.settings_open = true,
            "help.about" => self.about_open = !self.about_open,
            "file.new" if self.start_panel_open() => {}
            "file.new" => self.open_project_dialog(false),
            // With clips selected in the Arrangement, the loop is exactly their span; with none,
            // Ctrl+L turns looping on or off as before.
            // A range painted on automation lanes, over one lane or several, loops its span (#1322).
            "transport.setLoopEnabled"
                if self.shown == View::Arrangement && self.arrangement.automation.range.is_some() =>
            {
                if let Some(range) = &self.arrangement.automation.range {
                    actions.push(self.loop_or_unloop(range.start, range.end));
                }
            }
            // A time selection loops exactly its span; a click on a clip ends it, so then the
            // clips' span is looped (below).
            "transport.setLoopEnabled"
                if self.shown == View::Arrangement && self.arrangement.time_selection().is_some() =>
            {
                if let Some(s) = self.arrangement.time_selection() {
                    actions.push(self.loop_or_unloop(s.start, s.end));
                }
            }
            "transport.setLoopEnabled"
                if self.shown == View::Arrangement && !self.arrangement.selected_clips().is_empty() =>
            {
                let timeline = self.timeline.as_ref().map(|(_, _, t)| t);
                let span = self
                    .arrangement
                    .selected_clips()
                    .iter()
                    .filter_map(|(track, id)| {
                        timeline?
                            .lanes
                            .iter()
                            .find(|l| l.track == *track)?
                            .clips
                            .iter()
                            .find(|c| c.id == *id)
                            .map(|c| (c.start, c.start + c.length))
                    })
                    .fold(None, |span: Option<(f64, f64)>, (start, end)| {
                        Some(span.map_or((start, end), |(s, e)| (s.min(start), e.max(end))))
                    });
                if let Some((start, end)) = span.filter(|(s, e)| e > s) {
                    actions.push(self.loop_or_unloop(start, end));
                }
            }
            "file.open" => self.open_project_dialog(true),
            "view.browser" if self.keymap.keys("view.browser").is_empty() => {
                // A keymap preset (Draw-first) may leave the browser with no key: the window's own
                // action then does nothing, so the file and what happens on a key press agree.
            }
            "view.browser" => self.toggle_browser(),
            "view.sampleMap" => {
                if self.close_settings() {
                    self.toggle_large_map();
                }
            }
            "view.sampleMapWindow" => self.toggle_map_window(),
            "view.zoomIn" => self.step_zoom(1),
            "view.waveformZoomIn" | "view.waveformZoomOut" => {
                let steps = if action == "view.waveformZoomIn" { 1 } else { -1 };
                self.arrangement.waveform_zoom =
                    crate::arrangement::arrangement_view::waveform_zoom_step(self.arrangement.waveform_zoom, steps);
            }
            "view.zoomOut" => self.step_zoom(-1),
            "view.zoomReset" => {
                if self.settings.zoom != crate::settings::ZOOM {
                    self.settings.zoom = crate::settings::ZOOM;
                    self.settings_changed = true;
                }
            }
            "browser.search" if !self.close_settings() => {}
            "browser.search" => {
                if !self.settings.browser_open {
                    self.toggle_browser();
                }
                // Ctrl+F searches everything: All is chosen, and what the field says is selected
                // so typing replaces it. To search one kind, choose it and click the field.
                self.browser.place = None;
                self.browser.category = suhina_session::Category::All;
                self.browser.scroll = 0.0;
                self.browser.focus_search = true;
                self.browser.select_search = true;
            }
            _ if !has_project => {}
            "track.addFaust" => self.ask_faust_device(None),
            "file.save" => self.save_active(false),
            "file.saveAs" => self.save_active(true),
            "file.saveTemplate" => self.save_template(),
            "view.toggle" => {
                self.shown = match self.shown {
                    View::Session => View::Arrangement,
                    View::Arrangement => View::Session,
                };
            }
            "view.session" => {
                self.shown = View::Session;
                self.close_large_map();
            }
            "view.detail" => {
                self.detail_open = !self.detail_open;
                self.editor_closed = false;
            }
            // The Launcher view's mixer is part of it and always there.
            "view.mixer" => self.toggle_mixer(),
            "view.editor" if self.shown_clip().is_some() => self.toggle_editor(),
            "view.editor" => {}
            "view.devices" => self.toggle_devices(),
            "view.clip" => self.show_clip_editor(),
            "view.zoomHorizontalIn" | "view.zoomHorizontalOut" => {
                let factor = if action == "view.zoomHorizontalIn" { 1.25 } else { 0.8 };
                let center = self.session().and_then(|s| s.player()).map_or(0.0, |p| p.monitor().beat());
                self.arrangement.zoom_horizontal(factor, center);
            }
            "view.zoomVerticalIn" | "view.zoomVerticalOut" => {
                let factor = if action == "view.zoomVerticalIn" { 1.25 } else { 0.8 };
                if let Some(track) = self.selected_track() {
                    self.arrangement.zoom_track(track, factor);
                }
            }
            "view.araEditor" => self.open_ara_editor(),
            "view.gainEnvelope" => match self.shown_clip() {
                Some(ClipRef::Arrangement(track, clip))
                    if self.piano_clip(Some(ClipRef::Arrangement(track, clip))).is_none() =>
                {
                    self.arrangement.toggle_envelope = Some(clip);
                }
                // Editing every clip's envelope is a mode: Alt+E turns it on or off without a clip
                // picked (the clip given is not used then).
                _ if self.settings.view.envelope_all => {
                    self.arrangement.toggle_envelope = Some(suhina_engine::model::ClipId(0));
                }
                _ => self.status = Status::Hint("Select an audio clip in the Arrangement first".into()),
            },
            "view.plugin" => self.toggle_plugin_editor(),
            "view.mappingMode" => self.toggle_mapping_mode(),
            "view.quickAdd" if self.quick_add_open() => {}
            "view.quickAdd" => self.open_quick_add(),
            "track.addAudio" | "track.addMidi" => {
                let kind = if action == "track.addAudio" { "audio" } else { "midi" };
                let mut params = json!({ "kind": kind });
                // Below the selected track, in its group, as the track menu's Insert does.
                if let Some(after) = self.add_track_after() {
                    params["after"] = json!(after.0);
                }
                actions.push(Action::new("track.add", params));
            }
            "view.automation" => {
                if let Some((_, _, timeline)) = self.timeline.as_ref() {
                    // Main has a row of its own, which is not among the lanes (#1798).
                    let lanes = timeline.lanes.iter().map(|l| l.track);
                    let tracks: Vec<TrackId> = lanes.chain([TrackId::MAIN]).collect();
                    self.arrangement.automation.toggle_all(&tracks, &timeline.automation);
                }
            }
            // An empty MIDI clip over the time selection on each of its MIDI tracks (Ctrl+Shift+M).
            "clip.insertMidi" => {
                let Some(span) = self.arrangement.time_selection().cloned() else {
                    self.status = Status::Hint("Select a time range in the Arrangement first".into());
                    return;
                };
                let notes: Vec<TrackId> = self.timeline.as_ref().map_or_else(Vec::new, |(_, _, t)| {
                    t.lanes.iter().filter(|l| l.notes && span.tracks.contains(&l.track)).map(|l| l.track).collect()
                });
                if notes.is_empty() {
                    self.status = Status::Hint("The time selection has no MIDI track".into());
                }
                for track in notes {
                    actions.push(Action::new(
                        "clip.create",
                        json!({ "track": track.0, "start": span.start, "length": span.end - span.start }),
                    ));
                }
            }
            "view.arrangement" => {
                self.shown = View::Arrangement;
                self.close_large_map();
            }
            "transport.toggle" => {
                let running = self.session().and_then(|s| s.player()).is_some_and(|p| p.monitor().running());
                actions.push(if running { self.stop_action() } else { self.play_action() });
            }
            // Quantize in an audio clip's editor, while it shows one: its transients onto the grid.
            "pianoRoll.quantize" if let Some(quantize) = self.audio_editor_quantize() => actions.extend(quantize),
            // Quantise in the piano roll, while it shows a clip.
            "pianoRoll.quantize" => {
                let clip = match self.shown {
                    View::Session => self.view.selected_slot.map(|(t, s)| detail_view::ClipRef::Slot(t, s)),
                    View::Arrangement => {
                        self.arrangement.selected_clip().map(|(t, i)| detail_view::ClipRef::Arrangement(t, i))
                    }
                };
                let showing = self.detail_open
                    && self.detail_showing == detail_view::Showing::Clip
                    && self.piano_clip(clip).is_some();
                if showing && let Some(quantize) = self.piano_roll.quantize_selected() {
                    actions.push(quantize);
                }
            }
            // While the audio editor has the keyboard, Delete removes its picked (or hovered) warp
            // marker and the other edit keys do nothing: never act on the clip behind it
            // (`docs/spec/ui-audio-editor.md` › Warp markers).
            "selection.delete" if self.audio_editor_has_keyboard() => actions.extend(self.audio_editor_delete()),
            "selection.copy"
            | "selection.cut"
            | "selection.paste"
            | "selection.duplicate"
            | "selection.mute"
            | "selection.rename"
            | "selection.split"
            | "selection.consolidate"
            | "selection.takeUp"
            | "selection.takeDown"
                if self.audio_editor_keeps(action) => {}
            // While the piano roll has the keyboard, the edit keys act on its notes, or on nothing
            // when it has none to act on: never on the clip or the view behind it.
            "selection.delete" if self.piano_has_keyboard() || self.piano_edits_focused_clip() => {
                actions.extend(self.piano_roll.delete_selected())
            }
            "selection.copy" | "selection.cut" | "selection.paste" | "selection.duplicate"
                if self.piano_has_keyboard() || self.piano_edits_focused_clip() =>
            {
                actions.extend(self.piano_key(action))
            }
            // The mute key mutes the selected notes, or unmutes them when every one is muted.
            "selection.mute" if self.piano_has_keyboard() => actions.extend(self.piano_key(action)),
            // Notes copied last paste into the clip the piano roll shows, even when a click on
            // that clip in the view took the other keys: copy notes, pick another clip, paste.
            "selection.paste" if self.piano_takes_paste() => {
                // The paste gives the piano roll the keys; it acts only with them.
                self.piano_roll.focused = true;
                let paste = self.piano_key(action);
                self.piano_roll.focused = paste.is_some();
                actions.extend(paste)
            }
            "selection.rename"
            | "selection.split"
            | "selection.consolidate"
            | "selection.takeUp"
            | "selection.takeDown"
                if self.piano_has_keyboard() => {}
            "pianoRoll.loop" if self.audio_editor_has_keyboard() => actions.extend(self.audio_editor_loop()),
            _ if crate::settings::keymap::piano_roll_only(action) => actions.extend(self.piano_key(action)),
            // While an EQ has the keys (it has a band selected, or its expanded panel is open, and
            // it was pressed last), the edit keys act on its bands, or on nothing when it has none
            // to act on: never on the EQ itself, the clip or the view behind it, as the piano
            // roll's keys act on its notes. Its panel does, when it is drawn later in this frame.
            "selection.delete"
            | "selection.copy"
            | "selection.cut"
            | "selection.paste"
            | "selection.duplicate"
            | "selection.selectAll"
            | "selection.rename"
            | "selection.split"
            | "selection.consolidate"
            | "selection.group"
            | "selection.takeUp"
            | "selection.takeDown"
                if let Some((track, at)) = self.eq_with_keys() =>
            {
                use crate::detail::eq_curve::{BandKey, ask_band_key};
                let key = match action {
                    "selection.delete" => BandKey::Delete,
                    "selection.copy" => BandKey::Copy,
                    "selection.cut" => BandKey::Cut,
                    "selection.paste" => BandKey::Paste,
                    "selection.duplicate" => BandKey::Duplicate,
                    "selection.selectAll" => BandKey::SelectAll,
                    _ => return,
                };
                if let Some(ctx) = self.frame_ctx.clone() {
                    suhina_plugins::trace!(
                        "{action}: the EQ {} on track {} has the keys: {}",
                        at.value(),
                        track.0,
                        crate::detail::eq_curve::band_state(&ctx, track, &at)
                    );
                    ask_band_key(&ctx, track, &at, key);
                }
            }
            // Lane headers or group headings picked: Delete takes them out of the track's layout,
            // one undo step (#1322).
            "selection.delete" if self.shown == View::Arrangement && self.arrangement.automation.has_picks() => {
                if let Some((_, _, timeline)) = self.timeline.as_ref()
                    && let Some(action) = self.arrangement.automation.delete_picked(&timeline.automation)
                {
                    actions.push(action);
                }
            }
            // A range painted on an automation lane: copy, cut, paste (from its start), duplicate
            // (right after it) and delete act on it (#916).
            "selection.copy" | "selection.cut" | "selection.paste" | "selection.duplicate" | "selection.delete"
                if self.shown == View::Arrangement && self.arrangement.automation.range.is_some() =>
            {
                let edit = action.trim_start_matches("selection.");
                if edit == "paste" && !self.session().is_some_and(Session::copied_automation) {
                    self.status = Status::Hint("Copy a range of automation first".into());
                    return;
                }
                actions.extend(self.arrangement.automation.range_actions(edit));
            }
            // Points selected on an automation lane, with no range: copy and cut take them, and
            // paste puts copied automation on the lane clicked last from the play position (#916).
            "selection.copy" | "selection.cut" | "selection.paste"
                if self.shown == View::Arrangement
                    && self.arrangement.automation.range.is_none()
                    && self.arrangement.automation.takes_point_keys(action.trim_start_matches("selection."))
                    && (action != "selection.paste" || self.session().is_some_and(Session::copied_automation)) =>
            {
                let at = self.timeline.as_ref().map_or(0.0, |(_, _, t)| t.beat);
                actions.extend(self.arrangement.automation.point_actions(action.trim_start_matches("selection."), at));
            }
            // In the Launcher view copy and paste act on the selected clip slot.
            // Picked devices (a click on a strip's device or a panel of the chain): copy, cut
            // and paste act on them, before any clip.
            "selection.copy" | "selection.cut" if self.device_focus && self.selected_device.is_some() => {
                let Some((track, _)) = self.device_picks().first().cloned() else { return };
                let devices = self.picked_devices();
                actions.push(Action::new("device.copy", json!({ "track": track.0, "devices": devices })));
                if action == "selection.cut" {
                    let removed: Vec<detail_view::DeviceAt> =
                        self.device_picks().into_iter().map(|(_, at)| at).collect();
                    self.pick_beside_after_removal(track, &removed, &devices);
                    actions.push(Action::new("device.removeMany", json!({ "track": track.0, "devices": devices })));
                }
            }
            "selection.paste"
                if self.device_focus
                    && self.selected_device.is_some()
                    && self.session().is_some_and(|s| s.copied_devices() > 0) =>
            {
                let picks = self.device_picks();
                let Some((track, _)) = picks.first().cloned() else { return };
                // After the last picked device on the track itself (one inside a group: after
                // its group).
                let after = picks.iter().filter_map(|(_, at)| at.0.first().copied()).max().unwrap_or(0) + 1;
                actions.push(Action::new("device.paste", json!({ "track": track.0, "position": after })));
            }
            // Devices copied last, none picked: Ctrl+V puts them at the end of the selected
            // track's chain, never a copy of a track or a clip (#871). A clip or slot clicked
            // last picks its track.
            "selection.paste"
                if self.copied_last == CopiedLast::Devices
                    && self.session().is_some_and(|s| s.copied_devices() > 0)
                    && self.paste_track().is_some() =>
            {
                let Some(track) = self.paste_track() else { return };
                actions.push(Action::new("device.paste", json!({ "track": track.0 })));
            }
            // Ctrl+D copies the picked devices right after the last of them (#685).
            "selection.duplicate" if self.device_focus && self.selected_device.is_some() => {
                let Some((track, _)) = self.device_picks().first().cloned() else { return };
                let devices = self.picked_devices();
                actions.push(Action::new("device.duplicateMany", json!({ "track": track.0, "devices": devices })));
            }
            // Track headers clicked last: the edit keys act on the selected tracks (#919); paste
            // only when tracks were copied, else a copied clip pastes on the track as before.
            "selection.copy" | "selection.cut" | "selection.paste" | "selection.duplicate"
                if !self.focused_tracks().is_empty()
                    && (action != "selection.paste" || self.session().is_some_and(|s| s.copied_tracks() > 0)) =>
            {
                let tracks = self.focused_tracks();
                let ids: Vec<u32> = tracks.iter().map(|t| t.0).collect();
                match action {
                    "selection.copy" => actions.push(Action::new("track.copy", json!({ "tracks": ids }))),
                    "selection.cut" => actions.push(Action::new("track.cut", json!({ "tracks": ids }))),
                    "selection.duplicate" => actions.push(Action::new("track.duplicate", json!({ "tracks": ids }))),
                    _ => {
                        let after = tracks.last().map(|t| t.0);
                        actions.push(Action::new("track.paste", json!({ "after": after })));
                    }
                }
            }
            // A header clicked last but its tracks gone (cut): Ctrl+V still pastes the copied
            // tracks, after the last regular track (#919).
            "selection.paste" if self.track_keys_on() && self.session().is_some_and(|s| s.copied_tracks() > 0) => {
                let suffix = self.settings.view.copy_suffix();
                actions.push(Action::new("track.paste", json!({ "after": null, "suffix": suffix })));
            }
            // The Launcher view: the selected slots, one or several (#1317). Ctrl+C copies their
            // clips as a block, Ctrl+V pastes the copy with its top-left on the selected slot,
            // Ctrl+X copies and deletes them, and Ctrl+D copies the block right below itself.
            "selection.copy" | "selection.paste" | "selection.cut" | "selection.duplicate"
                if self.shown == View::Session =>
            {
                let picked = self.view.picked_slots();
                let Some((track, scene)) = self.view.selected_slot else {
                    self.status = Status::Hint("Click a clip slot first".into());
                    return;
                };
                let slots: Vec<Value> = picked.iter().map(|(t, s)| json!({ "track": t.0, "scene": s })).collect();
                // The tracks a block is counted across, as the view shows them (#1317); none
                // before the view was drawn, when the commands count every track with slots.
                let with_columns = |mut params: Value| {
                    self.view.add_slot_columns(&mut params);
                    params
                };
                match action {
                    "selection.paste" => {
                        let params = with_columns(json!({ "track": track.0, "scene": scene }));
                        actions.push(Action::new("clip.paste", params));
                    }
                    "selection.copy" => {
                        actions.push(Action::new("clip.copy", with_columns(json!({ "slots": slots }))));
                    }
                    "selection.cut" => {
                        actions.push(Action::new("clip.copy", with_columns(json!({ "slots": slots }))));
                        actions.push(Action::new("clip.delete", json!({ "slots": slots })));
                    }
                    _ => {
                        // Below the block: by as many scenes as it is tall.
                        let top = picked.iter().map(|(_, s)| *s).min().unwrap_or(scene);
                        let bottom = picked.iter().map(|(_, s)| *s).max().unwrap_or(scene);
                        let params = with_columns(json!({
                            "track": track.0, "scene": scene, "slots": slots,
                            "toScene": scene + (bottom - top + 1), "copy": true,
                        }));
                        actions.push(Action::new("clip.moveSlot", params));
                    }
                }
            }
            // Take lanes picked by their headers: Delete deletes them, in one undo step.
            "selection.delete" if self.shown == View::Arrangement && !self.arrangement.take_lanes_picked.is_empty() => {
                let picked = std::mem::take(&mut self.arrangement.take_lanes_picked);
                let Some((track, _)) = picked.first() else { return };
                let takes: Vec<usize> = picked.iter().map(|(_, n)| *n).collect();
                actions.push(Action::new("take.delete", json!({ "track": track.0, "takes": takes })));
            }
            // An area painted across take lanes with Ctrl and a drag: Delete and Cut take what is
            // in it, in one undo step (#1078).
            "selection.delete" | "selection.cut"
                if self.shown == View::Arrangement && self.arrangement.take_area.is_some() =>
            {
                let Some(area) = self.arrangement.take_area.take() else { return };
                self.arrangement.take_selected.clear();
                let id = if action == "selection.cut" { "take.cutRange" } else { "take.deleteRange" };
                let params =
                    json!({ "track": area.track.0, "takes": area.takes, "start": area.start, "end": area.end });
                actions.push(Action::new(id, params));
            }
            // Take pieces picked with Ctrl and a click: Delete deletes them, one undo step per take
            // (#989).
            "selection.delete" if self.shown == View::Arrangement && !self.arrangement.take_selected.is_empty() => {
                let mut picked = std::mem::take(&mut self.arrangement.take_selected);
                picked.sort_unstable_by_key(|(t, n, p)| (t.0, std::cmp::Reverse(*n), *p));
                let mut takes: Vec<(TrackId, usize)> = picked.iter().map(|(t, n, _)| (*t, *n)).collect();
                takes.dedup();
                for (track, take) in takes {
                    let pieces: Vec<usize> =
                        picked.iter().filter(|(t, n, _)| *t == track && *n == take).map(|(_, _, p)| *p).collect();
                    actions.push(Action::new(
                        "take.deletePieces",
                        json!({ "track": track.0, "take": take, "pieces": pieces }),
                    ));
                }
            }
            // A time selection in the Arrangement: the keys act on what plays inside it, as in
            // clips picked by a click act whole (the arm below). A header clicked after it keeps
            // the span on the picked tracks, but Delete then removes the tracks, as Ctrl+C, X and
            // D act on them in the arm above (`docs/spec/arrangement-editing.md`).
            "selection.copy"
            | "selection.cut"
            | "selection.duplicate"
            | "selection.delete"
            | "selection.split"
            | "selection.consolidate"
                if self.shown == View::Arrangement
                    && !self.device_focus
                    && !(action == "selection.delete" && self.arrangement.track_focus)
                    && self.arrangement.automation.selected_points().is_none()
                    && self.arrangement.time_selection().is_some() =>
            {
                let Some(span) = self.arrangement.time_selection().cloned() else { return };
                let tracks: Vec<u32> = span.tracks.iter().map(|t| t.0).collect();
                let timeline = self.timeline.as_ref().map(|(_, _, t)| t);
                // In one row of a stack: that row's clips only, the other rows left be (#701).
                let in_row = timeline.and_then(|t| span.row_clips(t));
                let mut params = json!({ "tracks": tracks, "start": span.start, "end": span.end });
                if let Some(clips) = &in_row {
                    params["clips"] = json!(clips);
                }
                match action {
                    "selection.delete" => actions.push(Action::new("range.delete", params)),
                    "selection.cut" => actions.push(Action::new("range.cut", params)),
                    "selection.copy" => actions.push(Action::new("range.copy", params)),
                    "selection.split" => actions.push(Action::new("range.split", params)),
                    "selection.duplicate" => {
                        // The copy replaces what it lands on: in one row of a stack, that row's
                        // clips there, which `clips` names too; and it stacks when the stacking
                        // setting covers every clip it copies, as a copied clip does.
                        let length = span.end - span.start;
                        if let Some(clips) =
                            timeline.and_then(|t| span.row_clips_over(t, span.start, span.end + length))
                        {
                            params["clips"] = json!(clips);
                        }
                        if self.stacks_every_clip_in(&span, in_row.as_deref()) {
                            params["stack"] = json!(true);
                        }
                        actions.push(Action::new("range.duplicate", params));
                        // The selection moves onto the copy, so Ctrl+D again goes on.
                        let length = span.end - span.start;
                        self.arrangement.set_time_selection(Some(
                            crate::arrangement::arrangement_view::TimeSelection {
                                start: span.end,
                                end: span.end + length,
                                ..span
                            },
                        ));
                    }
                    _ => {
                        // Each track of the span with something in it: the new clip runs over the
                        // whole span, its empty part silent.
                        let playing = |track: u32| {
                            timeline.and_then(|t| t.lanes.iter().find(|l| l.track.0 == track)).is_some_and(|l| {
                                l.clips.iter().any(|c| c.start < span.end && c.start + c.length > span.start)
                            })
                        };
                        for track in tracks.into_iter().filter(|t| playing(*t)) {
                            let mut params = json!({ "track": track, "start": span.start, "end": span.end });
                            if let Some(clips) = &in_row {
                                params["clips"] = json!(clips);
                            }
                            actions.push(Action::new("clip.consolidate", params));
                        }
                    }
                }
            }
            // The Launcher's selected scenes, with the clips in their rows. One scene stays: with all
            // of them selected the command says so.
            "selection.delete"
                if self.shown == View::Session && !self.device_focus && !self.view.picked_scenes().is_empty() =>
            {
                actions.push(crate::interaction::menus::delete_scenes(self.view.picked_scenes()));
            }
            "selection.copy" | "selection.cut" | "selection.duplicate" | "selection.delete" => {
                // Points selected on an automation lane are deleted before any clip.
                if action == "selection.delete"
                    && let Some(delete) = self.arrangement.automation.delete_selected()
                {
                    actions.push(delete);
                    return;
                }
                // A device the user picked is deleted before any clip. A device the session
                // followed after a header click is not: Delete there takes the track.
                if action == "selection.delete"
                    && self.device_focus
                    && let Some((track, at)) = self.selected_device.clone()
                    // Main's chain too, which has no track of its own (#690).
                    && self.session().is_some_and(|s| {
                        s.project()
                            .channel_of_track(track)
                            .is_some_and(|ch| suhina_engine::model::device_at(&ch.devices, &at.0).is_some())
                    })
                {
                    if let Some(ctx) = self.frame_ctx.as_ref() {
                        suhina_plugins::trace!(
                            "delete: the picked device {} on track {} ({} picked): {}",
                            at.value(),
                            track.0,
                            self.device_picks().len(),
                            crate::detail::eq_curve::band_state(ctx, track, &at)
                        );
                    }
                    let picks = self.device_picks();
                    let devices = self.picked_devices();
                    if picks.len() > 1 {
                        // The picks stay on them until they are removed, and then go beside them.
                        let removed: Vec<detail_view::DeviceAt> = picks.into_iter().map(|(_, at)| at).collect();
                        self.pick_beside_after_removal(track, &removed, &devices);
                        actions.push(Action::new("device.removeMany", json!({ "track": track.0, "devices": devices })));
                    } else {
                        self.device_picks.clear();
                        // The pick stays on it until it is removed: the removal's result moves it
                        // beside (`App::run`'s removal follow), and an undo brings it back to it.
                        actions.push(Action::new("device.remove", json!({ "track": track.0, "device": at.value() })));
                    }
                    return;
                }
                // A track header clicked last: Delete removes the selected tracks (#690).
                if action == "selection.delete" {
                    let tracks: Vec<TrackId> = match self.shown {
                        View::Arrangement if self.arrangement.track_focus => self.arrangement.selected_tracks.clone(),
                        View::Session if self.view.track_focus && self.view.selected_slot.is_none() => {
                            self.view.header_tracks()
                        }
                        _ => Vec::new(),
                    };
                    if !tracks.is_empty() {
                        self.arrangement.selected_tracks.clear();
                        self.arrangement.track_focus = false;
                        self.view.track_focus = false;
                        self.view.selected = None;
                        self.view.selected_tracks.clear();
                        // One command, so one undo brings every track back (#1188).
                        let tracks: Vec<u32> = tracks.iter().map(|t| t.0).collect();
                        actions.push(Action::new("track.delete", json!({ "tracks": tracks })));
                        return;
                    }
                }
                // The Launcher view: Delete takes the selected slot's clip off its slot, and the
                // detail area falls back to the track's devices.
                if self.shown == View::Session {
                    // Several slots: their clips, in one undo step (#1317).
                    let picked = self.view.picked_slots();
                    if action == "selection.delete" && picked.len() > 1 {
                        let slots: Vec<Value> =
                            picked.iter().map(|(t, s)| json!({ "track": t.0, "scene": s })).collect();
                        self.view.clear_slots();
                        actions.push(Action::new("clip.delete", json!({ "slots": slots })));
                        return;
                    }
                    if action == "selection.delete"
                        && let Some((track, scene)) = self.view.selected_slot
                        && self.session().is_some_and(|s| {
                            let p = s.project();
                            p.launcher
                                .columns
                                .iter()
                                .any(|c| c.track == track && c.slots.get(scene).is_some_and(|slot| slot.clip.is_some()))
                        })
                    {
                        self.view.selected_slot = None;
                        actions.push(Action::new("clip.delete", json!({ "track": track.0, "scene": scene })));
                    }
                    return;
                }
                let clips = self.selected_clip_list();
                if clips.is_empty() {
                    return;
                }
                let id = match action {
                    "selection.copy" => "clip.copy",
                    "selection.cut" => "clip.cut",
                    "selection.duplicate" => "clip.duplicate",
                    _ => "clip.delete",
                };
                if matches!(id, "clip.cut" | "clip.delete") {
                    self.arrangement.clear_selected_clip();
                }
                let mut params = json!({ "clips": clips });
                // A copy follows the stacking setting for its kind, as a moved clip does: with
                // clips of both kinds selected, only a setting that covers them all stacks.
                if id == "clip.duplicate" && self.stacks_every_selected_clip() {
                    params["stack"] = json!(true);
                }
                actions.push(Action::new(id, params));
            }
            "selection.color" => {
                self.open_color_window(None);
            }
            "selection.rename" => {
                // A device panel pressed last: the device's name, in its header, as Rename in its
                // menu does (`device.rename`). A device that stays selected while a clip or a
                // track was pressed since is not: the key renames what was pressed.
                if self.device_focus
                    && let Some((track, at)) = self.selected_device.clone()
                    && let Some(name) = self.session().and_then(|s| {
                        let devices = &s.project().channel_of_track(track)?.devices;
                        suhina_engine::model::device_at(devices, &at.0).map(|d| d.name.clone())
                    })
                {
                    self.rename = Some((json!({ "rename_device": track.0, "device": at.value() }), name, false));
                    return;
                }
                // A track header clicked last: the track's name, in its header (#696).
                let focused_track = match self.shown {
                    View::Arrangement if self.arrangement.track_focus => {
                        self.arrangement.selected_tracks.first().copied()
                    }
                    View::Session if self.view.track_focus => self.view.selected,
                    _ => None,
                };
                if let Some(track) = focused_track {
                    let name = self
                        .session()
                        .and_then(|s| s.project().track(track))
                        .map(|t| t.name.clone())
                        .unwrap_or_default();
                    self.rename = Some((json!({ "rename_track": track.0 }), name, false));
                    return;
                }
                // Several clips selected, with the setting on: every one of them (#693).
                let selected = self.arrangement.selected_clips().to_vec();
                if self.shown == View::Arrangement && selected.len() > 1 && self.settings.view.rename_selected {
                    let (_, id) = self.arrangement.selected_clip().unwrap_or(selected[0]);
                    let name = self
                        .timeline
                        .as_ref()
                        .and_then(|(_, _, t)| t.lanes.iter().flat_map(|l| &l.clips).find(|c| c.id == id))
                        .map(|c| c.name.clone())
                        .unwrap_or_default();
                    let clips: Vec<serde_json::Value> = selected.iter().map(|(_, c)| json!({ "clip": c.0 })).collect();
                    self.rename = Some((json!({ "clip": id.0, "clips": clips }), name, false));
                    return;
                }
                // The selected clip: the Arrangement's, or the Launcher view's slot.
                let target = match self.shown {
                    View::Arrangement => self.arrangement.selected_clip().map(|(track, id)| {
                        let name = self
                            .timeline
                            .as_ref()
                            .and_then(|(_, _, t)| t.lanes.iter().find(|l| l.track == track))
                            .and_then(|l| l.clips.iter().find(|c| c.id == id))
                            .map(|c| c.name.clone())
                            .unwrap_or_default();
                        (json!({ "clip": id.0 }), name)
                    }),
                    View::Session => self.view.selected_slot.and_then(|(track, scene)| {
                        let grid = self.session().map(|s| TrackGrid::build(s.project(), None))?;
                        let slot = grid.columns.iter().find(|c| c.track == track)?.slots.get(scene)?;
                        (slot.state != crate::interaction::grid::SlotState::Empty)
                            .then(|| (json!({ "track": track.0, "scene": scene }), slot.name.clone()))
                    }),
                };
                match target {
                    Some((target, name)) => self.rename = Some((target, name, false)),
                    None => self.status = Status::Hint("Select a clip first".into()),
                }
            }
            "selection.split" | "selection.consolidate" => {
                let Some((track, id)) = self.arrangement.selected_clip() else {
                    self.status = Status::Hint("Select a clip in the Arrangement first".into());
                    return;
                };
                let timeline = self.timeline.as_ref().map(|(_, _, t)| t);
                let clip = timeline
                    .and_then(|t| t.lanes.iter().find(|l| l.track == track))
                    .and_then(|l| l.clips.iter().find(|c| c.id == id))
                    .map(|c| (c.start, c.length));
                let Some((start, length)) = clip else { return };
                // Where the clip was clicked, while that click's marker stands, playing or not;
                // never at the playhead, which moves on while playing (#1186).
                let clicked = self
                    .arrangement
                    .insert
                    .filter(|(t, at)| {
                        *t == track
                            && *at > start
                            && *at < start + length
                            && timeline.is_some_and(|tl| (tl.start_beat - at).abs() < 1e-6)
                    })
                    .map(|(_, at)| at);
                if action == "selection.consolidate" {
                    // The selected clips on its track, from the first start to the last end,
                    // become one new clip.
                    let lane = timeline.and_then(|t| t.lanes.iter().find(|l| l.track == track));
                    let (from, to) = self
                        .arrangement
                        .selected_clips()
                        .iter()
                        .filter(|(t, _)| *t == track)
                        .filter_map(|(_, id)| lane.and_then(|l| l.clips.iter().find(|c| c.id == *id)))
                        .fold((start, start + length), |(s, e), c| (s.min(c.start), e.max(c.start + c.length)));
                    self.arrangement.clear_selected_clip();
                    let params = json!({ "track": track.0, "start": from, "end": to });
                    actions.push(Action::new("clip.consolidate", params));
                } else if let Some(beat) = clicked {
                    actions.push(Action::new("clip.split", json!({ "clip": id.0, "at": beat })));
                } else {
                    self.status = Status::Hint("Click inside the selected clip where it should be split".into());
                }
            }
            "selection.mute" => {
                // A device panel pressed last: the key turns that device off or on again, as its
                // header's square does. A device that stays selected while a clip or a track was
                // pressed since is not: the key acts on what was pressed, as Delete does.
                if self.device_focus
                    && let Some((track, at)) = self.selected_device.clone()
                    && let Some(enabled) = self.session().and_then(|s| {
                        // Main's chain too (#690).
                        let devices = &s.project().channel_of_track(track)?.devices;
                        suhina_engine::model::device_at(devices, &at.0).map(|d| d.enabled)
                    })
                {
                    // Every picked device follows the one clicked last (#948).
                    let picks = self.device_picks();
                    if picks.len() > 1 && picks.iter().all(|(t, _)| *t == track) {
                        let devices = self.picked_devices();
                        actions.push(Action::new(
                            "device.setEnabledMany",
                            json!({ "track": track.0, "devices": devices, "enabled": !enabled }),
                        ));
                    } else {
                        actions.push(Action::new(
                            "device.setEnabled",
                            json!({ "track": track.0, "device": at.value(), "enabled": !enabled }),
                        ));
                    }
                    return;
                }
                // Track headers clicked last: the key mutes the selected tracks, or unmutes them
                // when the first is muted (#948).
                let tracks = self.focused_tracks();
                if !tracks.is_empty() {
                    let muted = self.session().is_some_and(|s| {
                        let p = s.project();
                        tracks.first().and_then(|t| p.channel_of_track(*t)).is_some_and(|c| c.mute)
                    });
                    let ids: Vec<u32> = tracks.iter().map(|t| t.0).collect();
                    actions.push(Action::new("track.setMute", json!({ "tracks": ids, "mute": !muted })));
                    return;
                }
                // A range painted in the Arrangement: the clips under it on its tracks (in its
                // row of a stack, when it is in one), turned off or on as one.
                if self.shown == View::Arrangement
                    && let Some(span) = self.arrangement.time_selection().cloned()
                    && let Some((_, _, timeline)) = self.timeline.as_ref()
                {
                    let under: Vec<(serde_json::Value, bool)> = timeline
                        .lanes
                        .iter()
                        .filter(|l| span.tracks.contains(&l.track))
                        .flat_map(|l| {
                            l.clips.iter().filter(move |c| {
                                c.start < span.end
                                    && c.start + c.length > span.start
                                    && span.row.is_none_or(|(row, rows)| c.row == row && c.rows == rows)
                            })
                        })
                        .map(|c| (json!({ "clip": c.id.0 }), c.enabled))
                        .collect();
                    if !under.is_empty() {
                        let enabled = under.iter().any(|(_, on)| *on);
                        let clips: Vec<serde_json::Value> = under.into_iter().map(|(c, _)| c).collect();
                        actions.push(Action::new("clip.setEnabled", json!({ "clips": clips, "enabled": !enabled })));
                    }
                    return;
                }
                let clips = self.selected_clip_list();
                if clips.is_empty() {
                    return;
                }
                // What the clips are now decides which way the key turns them: any of them
                // playing turns the whole selection off, else all of them back on.
                let enabled = self.any_selected_clip_plays();
                actions.push(Action::new("clip.setEnabled", json!({ "clips": clips, "enabled": !enabled })));
            }
            // A device clicked last: Ctrl+A picks every device of its chain, or of the group's
            // branch it is in.
            "selection.selectAll" if self.device_focus && self.selected_device.is_some() => {
                let Some((track, at)) = self.selected_device.clone() else { return };
                let parent = at.split().0.to_vec();
                let siblings: Vec<usize> = self
                    .session()
                    .and_then(|s| {
                        let devices = &s.project().channel_of_track(track)?.devices;
                        let list = match parent.split_last() {
                            None => devices.as_slice(),
                            Some((branch, group)) => {
                                &suhina_engine::model::device_at(devices, group)?
                                    .as_group()?
                                    .branches
                                    .get(*branch)?
                                    .devices
                            }
                        };
                        Some(list.iter().enumerate().filter(|(_, d)| !d.clip_host).map(|(i, _)| i).collect())
                    })
                    .unwrap_or_default();
                if siblings.is_empty() {
                    return;
                }
                self.device_picks = siblings
                    .into_iter()
                    .map(|i| {
                        let mut path = parent.clone();
                        path.push(i);
                        (track, detail_view::DeviceAt(path))
                    })
                    .collect();
                if !self.device_picks.contains(&(track, at)) {
                    self.selected_device = self.device_picks.last().cloned();
                }
            }
            // A track header clicked last (the headers have the keys): Ctrl+A picks every track,
            // as Shift-clicking from the first header to the last would, the returns left out.
            "selection.selectAll" if self.headers_have_keys() => {
                let tracks: Vec<TrackId> = self
                    .session()
                    .map(|session| {
                        let project = session.project();
                        let is_return = |t: TrackId| {
                            project
                                .channel_of_track(t)
                                .is_some_and(|c| c.role == suhina_engine::model::ChannelRole::Effect)
                        };
                        project.tracks.iter().map(|t| t.id).filter(|t| !is_return(*t)).collect()
                    })
                    .unwrap_or_default();
                // The view stays where it is: the selection grows around the header clicked.
                let (arrangement_reveal, view_reveal) = (self.arrangement.reveal, self.view.reveal);
                self.select_tracks(tracks);
                (self.arrangement.reveal, self.view.reveal) = (arrangement_reveal, view_reveal);
            }
            "selection.selectAll" => {
                let lanes: Vec<arrangement_view::LaneClips> = self
                    .session()
                    .map(|session| {
                        session
                            .project()
                            .arrangement
                            .lanes
                            .iter()
                            .filter_map(|lane| {
                                let clips = lane.clips.iter().map(|c| (c.id, c.start, c.start + c.length)).collect();
                                lane.track.map(|track| (track, clips))
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                self.arrangement.select_all_clips(&lanes);
            }
            "selection.paste"
                if self.shown == View::Arrangement && self.session().is_some_and(Session::copied_from_tracks) =>
            {
                // Copied from several tracks: each part back on its own track, from the play
                // start marker, never the playhead, which moves on while playing (#1186).
                let beat = self.timeline.as_ref().map_or(0.0, |(_, _, t)| t.start_beat);
                actions.push(Action::new("clip.paste", json!({ "start": beat })));
            }
            "selection.paste" => {
                // After the selected clip, or where the lane was clicked, or at the play start
                // marker on the selected track (never the playhead, which moves on while playing).
                let timeline = self.timeline.as_ref().map(|(_, _, t)| t);
                let target = match self.arrangement.selected_clip() {
                    Some((track, id)) => timeline
                        .and_then(|t| t.lanes.iter().find(|l| l.track == track))
                        .and_then(|l| l.clips.iter().find(|c| c.id == id))
                        .map(|c| (track, if self.settings.view.replace_clip { c.start } else { c.start + c.length })),
                    None => self.arrangement.insert.or_else(|| {
                        self.arrangement.selected_tracks.first().map(|t| (*t, timeline.map_or(0.0, |t| t.start_beat)))
                    }),
                };
                match target {
                    Some((track, start)) => {
                        let mut params = json!({ "track": track.0, "start": start });
                        if self.settings.view.replace_clip
                            && let Some((_, clip)) = self.arrangement.selected_clip()
                        {
                            params["replace"] = json!(clip.0);
                        }
                        // The pasted clip follows the stacking setting for its kind, as a moved clip does.
                        let audio = self.session().and_then(Session::copied_clip_is_audio);
                        if audio.is_some_and(|audio| self.stacks(audio)) {
                            params["stack"] = json!(true);
                        }
                        actions.push(Action::new("clip.paste", params))
                    }
                    None => self.status = Status::Hint("Select a clip or a track to paste on".into()),
                }
            }
            // Picked devices (a strip's list or the chain) go into a device group: those next to
            // each other on one track, in the place of the first.
            "selection.group" if self.device_focus && self.selected_device.is_some() => {
                let picks = self.device_picks();
                let Some((track, primary)) = picks.first().cloned() else { return };
                let parent = primary.split().0.to_vec();
                if picks.iter().any(|(_, at)| at.split().0 != parent.as_slice()) {
                    self.status = Status::Hint("Group devices of one chain or branch".into());
                    return;
                }
                let mut indices: Vec<usize> = picks.iter().map(|(_, at)| at.split().1).collect();
                indices.sort_unstable();
                indices.dedup();
                let (Some(&first), Some(&last)) = (indices.first(), indices.last()) else { return };
                if last - first + 1 != indices.len() {
                    self.status = Status::Hint("Group devices that sit next to each other".into());
                    return;
                }
                let mut path = parent;
                path.push(first);
                let at = detail_view::DeviceAt(path);
                actions.push(Action::new(
                    "device.group",
                    json!({ "track": track.0, "device": at.value(), "count": indices.len() }),
                ));
                self.selected_device = Some((track, at.clone()));
                self.device_picks = vec![(track, at)];
            }
            "selection.ungroup" => {
                if self.device_focus
                    && let Some((track, at)) = self.selected_device.clone()
                {
                    actions.push(Action::new("device.ungroup", json!({ "track": track.0, "device": at.value() })));
                } else {
                    self.status = Status::Hint("Click a device group first".into());
                }
            }
            "selection.group" => {
                if self.arrangement.selected_tracks.is_empty() {
                    return;
                }
                let tracks: Vec<u32> = self.arrangement.selected_tracks.iter().map(|t| t.0).collect();
                actions.push(Action::new("track.group", json!({ "tracks": tracks })));
                self.arrangement.selected_tracks.clear();
                self.view.selected_tracks.clear();
            }
            "view.computerKeyboard" => self.toggle_typing_keys(),
            // As the control bar's record button: start recording every armed track into the
            // arrangement, or end every take.
            "transport.toggleRecord" => {
                let recording = self.session().is_some_and(Session::records_arrangement);
                actions.push(Action::new("transport.record", json!({ "on": !recording })));
            }
            "selection.arm" => self.arm_selected(actions),
            // The Arrangement's tool keys, while its toolbar shows (#991).
            id if let Some(grid) = crate::arrangement::arrangement_view::grid_key(id, self.arrangement.grid) => {
                self.arrangement.grid = grid;
                self.status = Status::Hint(format!("Arrangement grid: {}", grid.label()));
            }
            id if id.starts_with("arrangement.tool") => {
                let index =
                    id.trim_start_matches("arrangement.tool").parse::<usize>().ok().and_then(|n| n.checked_sub(1));
                if self.arrangement.toolbar
                    && self.shown == View::Arrangement
                    && let Some((tool, _)) = index.and_then(|i| arrangement_view::ArrangementTool::ALL.get(i))
                {
                    self.arrangement.tool = *tool;
                }
            }
            // The selected parts of a comp take the same span of the take above or below (#989).
            "selection.takeUp" | "selection.takeDown" => {
                let direction = if action == "selection.takeUp" { "up" } else { "down" };
                let Some(session) = self.session() else { return };
                let p = session.project();
                for (track, id) in self.arrangement.selected_clips() {
                    let comped = p
                        .arrangement
                        .lanes
                        .iter()
                        .filter(|l| l.track == Some(*track))
                        .flat_map(|l| &l.clips)
                        .find(|c| c.id == *id)
                        .is_some_and(|c| p.comp_source(*track, c).is_some());
                    if comped {
                        actions.push(Action::new("take.swap", json!({ "clip": id.0, "direction": direction })));
                    }
                }
            }
            "marker.addAtPlayhead" => {
                // Where the playhead is while playing; stopped, where playback would start.
                let monitor = self.session().and_then(|s| s.player()).map(|p| p.monitor());
                let beat = monitor.map_or(0.0, |m| if m.running() { m.beat() } else { m.start_beat() });
                let beat = if beat.is_finite() { (beat.max(0.0) * 1000.0).round() / 1000.0 } else { 0.0 };
                actions.push(Action::new("marker.add", json!({ "beat": beat })));
            }
            "selection.launch" => {
                if let (View::Session, Some((track, scene))) = (self.shown, self.view.selected_slot) {
                    actions.push(Action::new("clip.launch", json!({ "track": track.0, "scene": scene })));
                }
            }
            // Points selected on an automation lane: the arrows move them, a grid step in time or a
            // small step of value (#916).
            "selection.up" | "selection.down" | "selection.left" | "selection.right"
                if self.shown == View::Arrangement && self.arrangement.automation.selected_points().is_some() =>
            {
                let Some((_, _, timeline)) = self.timeline.as_ref() else { return };
                let step = self.arrangement.grid_step(timeline.bar_beats);
                let step = if step > 0.0 { step } else { 1.0 };
                let direction = action.trim_start_matches("selection.");
                if let Some(nudge) = self.arrangement.automation.nudge(&timeline.automation, direction, step) {
                    actions.push(nudge);
                }
            }
            // A track picked, and nothing on it: its volume and pan, those of every selected track by as
            // much (#707, #1131). A device pressed last keeps the arrows for its controls (#1153).
            "selection.up" | "selection.down" | "selection.left" | "selection.right" | "selection.upFine"
            | "selection.downFine"
                if !self.mixer_key_tracks().is_empty() =>
            {
                actions.extend(self.mixer_key(action));
            }
            "selection.upFine" | "selection.downFine" => {}
            "selection.previousTrack" | "selection.nextTrack" => self.step_track(action == "selection.nextTrack"),
            "selection.up" | "selection.down" | "selection.left" | "selection.right" => {
                let (View::Session, Some(from)) = (self.shown, self.view.selected_slot) else { return };
                let step = match action {
                    "selection.up" => Step::Up,
                    "selection.down" => Step::Down,
                    "selection.left" => Step::Left,
                    _ => Step::Right,
                };
                let grid = self.session().map(|s| TrackGrid::build(s.project(), None));
                if let Some((track, scene)) = grid.and_then(|g| session_view::step_slot(&g, from, step)) {
                    self.view.select_slot(track, scene);
                }
            }
            "project.next" | "project.previous" if self.projects.len() < 2 => {}
            // Ctrl+Tab opens the switcher, or moves on in it while Ctrl stays down; letting go
            // of Ctrl switches (`tab_switcher_ui`).
            "project.next" | "project.previous" => {
                let ids = self.projects.ids();
                let count = ids.len();
                let from = self
                    .tab_switcher
                    .or_else(|| self.projects.active().and_then(|a| ids.iter().position(|i| *i == a)))
                    .unwrap_or(0);
                let step = if action == "project.next" { 1 } else { count - 1 };
                self.tab_switcher = Some((from + step) % count);
            }
            command => actions.push(Action::new_owned(command, json!({}))),
        }
    }

    /// The tracks the arrow keys turn up, down, left and right: those whose header or strip was
    /// clicked last, with no clip, slot, scene, time selection or device picked after it. Main and
    /// folders are not among them.
    fn mixer_key_tracks(&self) -> Vec<TrackId> {
        if self.device_focus {
            return Vec::new();
        }
        let tracks = if self.track_keys_on() {
            self.focused_tracks()
        } else {
            match self.shown {
                View::Arrangement
                    if self.arrangement.selected_clips().is_empty()
                        && self.arrangement.time_selection().is_none()
                        && self.arrangement.take_lanes_picked.is_empty() =>
                {
                    self.arrangement.selected_tracks.clone()
                }
                View::Session if self.view.selected_slot.is_none() && self.view.picked_scenes().is_empty() => {
                    self.view.header_tracks()
                }
                _ => Vec::new(),
            }
        };
        let Some(project) = self.session().map(Session::project) else { return Vec::new() };
        tracks.into_iter().filter(|t| *t != TrackId::MAIN && project.channel_of_track(*t).is_some()).collect()
    }

    /// An arrow key on [`Self::mixer_key_tracks`]: 1 dB, a tenth with Shift, or one step of the pan.
    /// Presses that follow each other within a second, a held key's repeats among them, are one undo
    /// step.
    fn mixer_key(&mut self, action: &str) -> Option<Action> {
        const RUN_SECONDS: f64 = 1.0;
        let tracks = self.mixer_key_tracks();
        let (control, step) = match action {
            "selection.up" => ("volume", 1.0),
            "selection.down" => ("volume", -1.0),
            "selection.upFine" => ("volume", 0.1),
            "selection.downFine" => ("volume", -0.1),
            "selection.left" => ("pan", -0.02),
            _ => ("pan", 0.02),
        };
        let project = self.session()?.project();
        let (floor, top) = VOLUME_RANGE;
        let values: Vec<f64> = tracks
            .iter()
            .map(|t| {
                let was = mixer_value(project, *t, control, None, floor).unwrap_or(0.0);
                match control {
                    "pan" => ((was + step).clamp(-1.0, 1.0) * 100.0).round() / 100.0,
                    _ if was + step <= floor => SILENCE_DB,
                    _ => ((was + step).min(top) * 10.0).round() / 10.0,
                }
            })
            .collect();
        let now = self.frame_ctx.as_ref().map_or(0.0, |ctx| ctx.input(|i| i.time));
        let (last, run) = self.mixer_key_run;
        let run = if now - last < RUN_SECONDS { run } else { run.wrapping_add(1) };
        self.mixer_key_run = (now, run);
        let ids: Vec<u32> = tracks.iter().map(|t| t.0).collect();
        let gesture = crate::interaction::commands::gesture(format_args!("{KEY_GESTURE}{control}:{run}"));
        let params = json!({ "tracks": ids, "control": control, "values": values, "gesture": gesture });
        Some(Action::new("track.setMixerValues", params))
    }

    /// Selects the track after the selected ones, or before them, as the view shows them: not one in
    /// a folded group nor in rows that are hidden. At the end of the list it stays.
    fn step_track(&mut self, next: bool) {
        let Some(project) = self.session().map(Session::project) else { return };
        let grid = TrackGrid::build(project, None);
        let arrangement = self.shown == View::Arrangement;
        let folded = if arrangement { self.arrangement.folds.groups() } else { self.view.folded.clone() };
        let hidden = crate::interaction::nesting::hidden(&session_view::track_places(&grid), &folded);
        let rows = &self.settings.view;
        let shown: Vec<TrackId> = grid
            .columns
            .iter()
            .filter(|c| !hidden.contains(&c.track))
            .filter(|c| {
                let away = (rows.returns_hidden && c.kind == crate::interaction::grid::ColumnKind::Return)
                    || (rows.buses_hidden && c.kind == crate::interaction::grid::ColumnKind::Bus);
                !(arrangement && away)
            })
            .map(|c| c.track)
            .collect();
        let selected = if arrangement { self.arrangement.selected_tracks.clone() } else { self.view.header_tracks() };
        let places: Vec<usize> =
            shown.iter().enumerate().filter(|(_, t)| selected.contains(t)).map(|(at, _)| at).collect();
        let to = match (places.first(), places.last(), next) {
            (_, Some(last), true) => last + 1,
            (Some(first), _, false) => first.wrapping_sub(1),
            (_, _, true) => 0,
            (_, _, false) => shown.len().wrapping_sub(1),
        };
        let Some(&track) = shown.get(to) else { return };
        // As a click on its header: the detail area leaves another track's clip.
        self.arrangement.clear_selected_clip();
        self.view.selected_scenes.clear();
        self.device_focus = false;
        self.select_tracks(vec![track]);
    }

    /// The X on one of several picked devices removes every picked device, as Delete does
    /// (#686): its `device.remove` becomes `device.removeMany` of the picks, and the picks go.
    pub(super) fn remove_every_pick(&mut self, action: Action) -> Action {
        if action.id != "device.remove" || self.device_picks.len() < 2 {
            return action;
        }
        let track = action.params["track"].as_u64().and_then(|t| u32::try_from(t).ok()).map(TrackId);
        let at = detail_view::DeviceAt::parse(&action.params["device"]);
        let (Some(track), Some(at)) = (track, at) else { return action };
        if !self.device_picks.contains(&(track, at)) || self.device_picks.iter().any(|(t, _)| *t != track) {
            return action;
        }
        let devices: Vec<Value> = self.device_picks.iter().map(|(_, at)| at.value()).collect();
        self.selected_device = None;
        self.device_picks.clear();
        Action::new("device.removeMany", json!({ "track": track.0, "devices": devices }))
    }

    /// Whether a clip of this kind (audio, or notes) leaves the clips it lands on as they are:
    /// Options › Settings › sample stacking for audio, MIDI stacking for notes.
    pub(super) fn stacks(&self, audio: bool) -> bool {
        if audio { self.settings.sample_stacking } else { self.settings.midi_stacking }
    }

    /// The clips the Arrangement view has selected, as `clip.*` commands name them.
    pub(super) fn selected_clip_list(&self) -> Vec<serde_json::Value> {
        self.arrangement.selected_clips().iter().map(|(_, clip)| json!({ "clip": clip.0 })).collect()
    }

    /// Whether any selected clip plays now. The window reads the clips it drew; a clip it cannot
    /// find counts as playing, so the first key press turns the selection off.
    pub(super) fn any_selected_clip_plays(&self) -> bool {
        let Some((_, _, timeline)) = self.timeline.as_ref() else { return true };
        self.arrangement.selected_clips().iter().any(|(track, id)| {
            timeline
                .lanes
                .iter()
                .find(|l| l.track == *track)
                .and_then(|l| l.clips.iter().find(|c| c.id == *id))
                .is_none_or(|c| c.enabled)
        })
    }

    /// Whether the stacking setting covers every selected clip: with clips of both kinds picked,
    /// only when both settings are on does a copy leave what it lands on alone.
    pub(super) fn stacks_every_selected_clip(&self) -> bool {
        let Some((_, _, timeline)) = self.timeline.as_ref() else { return false };
        let selected = self.arrangement.selected_clips();
        if selected.is_empty() {
            return false;
        }
        selected.iter().all(|(track, id)| {
            timeline
                .lanes
                .iter()
                .find(|l| l.track == *track)
                .and_then(|l| l.clips.iter().find(|c| c.id == *id))
                .is_none_or(|c| self.stacks(c.audio))
        })
    }

    /// Whether the stacking setting covers every clip a copy of the time selection `span` takes
    /// (those of the row, when `row` names them): with clips of both kinds, only when both
    /// settings are on does the copy leave what it lands on alone. None to copy: no.
    fn stacks_every_clip_in(
        &self,
        span: &crate::arrangement::arrangement_view::TimeSelection,
        row: Option<&[u32]>,
    ) -> bool {
        let Some((_, _, timeline)) = self.timeline.as_ref() else { return false };
        let mut copied = timeline
            .lanes
            .iter()
            .filter(|l| span.tracks.contains(&l.track))
            .flat_map(|l| &l.clips)
            .filter(|c| c.start < span.end && c.start + c.length > span.start)
            .filter(|c| row.is_none_or(|ids| ids.contains(&c.id.0)))
            .peekable();
        copied.peek().is_some() && copied.all(|c| self.stacks(c.audio))
    }

    /// Makes the whole window `steps` zoom steps larger or smaller and keeps that in the settings.
    pub(super) fn step_zoom(&mut self, steps: i32) {
        if self.settings.step_zoom(steps) {
            self.settings_changed = true;
        }
    }

    /// Draws the window at the zoom the settings keep. The keymap owns the zoom keys, so the
    /// toolkit's own Ctrl and +, which the settings would not remember, is turned off.
    pub(super) fn apply_zoom(&self, ctx: &egui::Context) {
        if ctx.options(|o| o.zoom_with_keyboard) {
            ctx.options_mut(|o| o.zoom_with_keyboard = false);
        }
        let wanted = self.settings.zoom_factor();
        if (ctx.zoom_factor() - wanted).abs() > f32::EPSILON {
            ctx.set_zoom_factor(wanted);
        }
    }

    /// Ctrl+L over a span: loops it, or, when the loop is on over that very span already, turns
    /// looping off, so the same key takes the loop away again.
    pub(super) fn loop_or_unloop(&self, start: f64, end: f64) -> Action {
        let looping = self.session().is_some_and(|s| {
            let transport = &s.project().transport;
            transport.loop_enabled
                && transport.loop_range.is_some_and(|r| (r.start - start).abs() < 1e-6 && (r.end - end).abs() < 1e-6)
        });
        if looping {
            Action::new("transport.setLoopEnabled", json!({ "enabled": false }))
        } else {
            Action::new("transport.setLoop", json!({ "start": start, "end": end, "enabled": true }))
        }
    }

    /// Whether the edit keys act on tracks: a track header was the last thing clicked (in the
    /// Launcher view, with no slot selected).
    pub(super) fn track_keys_on(&self) -> bool {
        match self.shown {
            View::Arrangement => self.arrangement.track_focus,
            View::Session => self.view.track_focus && self.view.selected_slot.is_none(),
        }
    }

    /// The tracks the edit keys act on: the selected ones while [`Self::track_keys_on`], in
    /// project order.
    pub(super) fn focused_tracks(&self) -> Vec<TrackId> {
        let selected: Vec<TrackId> = match self.shown {
            View::Arrangement if self.arrangement.track_focus => self.arrangement.selected_tracks.clone(),
            View::Session if self.view.track_focus && self.view.selected_slot.is_none() => self.view.header_tracks(),
            _ => Vec::new(),
        };
        let Some(session) = self.session() else { return Vec::new() };
        session.project().tracks.iter().map(|t| t.id).filter(|id| selected.contains(id)).collect()
    }

    /// Where a track added from the keyboard goes: after the lowest selected track that is not a
    /// return track; `None` (after the last regular track) without one.
    pub(super) fn add_track_after(&self) -> Option<TrackId> {
        let project = self.session()?.project();
        let selected: Vec<TrackId> = match self.shown {
            View::Session => self.view.header_tracks(),
            View::Arrangement => self.arrangement.selected_tracks.clone(),
        };
        project
            .tracks
            .iter()
            .rev()
            .filter(|t| selected.contains(&t.id))
            .find(|t| {
                let role = project.channels.iter().find(|c| Some(c.id) == t.channel).map(|c| c.role);
                role != Some(suhina_engine::model::ChannelRole::Effect)
            })
            .map(|t| t.id)
    }

    /// Auto-arm (Settings › MIDI, #834): when the selected track changes, arms it and disarms
    /// the track auto-arm armed before, so a MIDI controller or the audio input plays into what
    /// the user looks at. A track armed by hand is never disarmed here, and one already armed is
    /// left as it is. A track that plays neither notes nor audio, a return, the main track or a
    /// group leaves the arm where it is, and so does any change while a take is recording.
    /// Through `track.setArm`, as the arm button, so an audio track with no input gets the
    /// device's first one as the button gives it.
    pub(super) fn follow_selection_with_arm(&mut self) {
        let project = self.projects.active();
        // A track it armed that is no longer armed (disarmed by hand, or deleted) is not its own
        // any more: armed by hand later, it stays. Looked at with the setting off too, so a
        // track disarmed and armed again by hand meanwhile is the user's when it comes back on.
        if let Some(project) = project
            && let Some(&track) = self.auto_arm.armed.get(&project)
            && !self.session().is_some_and(|s| s.is_armed(track))
        {
            self.auto_arm.armed.remove(&project);
        }
        if !self.settings.auto_arm {
            // Turned on again, it arms the track selected then.
            self.auto_arm.seen = None;
            return;
        }
        let selected = self.selected_track();
        let seen = project.map(|p| (p, selected));
        if self.auto_arm.seen == seen {
            return;
        }
        let Some((project, Some(track))) = seen else {
            self.auto_arm.seen = seen;
            return;
        };
        let Some(session) = self.session() else { return };
        if session.is_recording() {
            // Not seen yet: once the take ends, the track selected then is armed.
            return;
        }
        let takes_input = takes_input(session.project(), track);
        let already = session.is_armed(track);
        self.auto_arm.seen = seen;
        if !takes_input {
            return;
        }
        let before = self.auto_arm.armed.get(&project).copied();
        if let Some(before) = before.filter(|b| *b != track) {
            self.auto_arm.armed.remove(&project);
            if self.session().is_some_and(|s| s.is_armed(before)) {
                self.run(&Action::new("track.setArm", json!({ "track": before.0, "armed": false })));
            }
        }
        if !already {
            self.run(&Action::new("track.setArm", json!({ "track": track.0, "armed": true })));
            if self.session().is_some_and(|s| s.is_armed(track)) {
                self.auto_arm.armed.insert(project, track);
            }
        }
    }

    /// A control moved by hand brings its parameter into view in its track's open lanes, the top
    /// lane showing it ready to be drawn on (#1205): a track's volume, pan or mute (Main's too),
    /// a parameter of a device on the track's own chain, a built-in's, an `.sd` device's or a
    /// plug-in's.
    pub(super) fn focus_touched_lane(&mut self, action: &Action) {
        use crate::arrangement::automation_lanes::LaneKey;
        let id = |v: &serde_json::Value| v.as_u64().and_then(|n| u32::try_from(n).ok()).map(TrackId);
        let touched: Vec<(TrackId, LaneKey)> = match action.id {
            "track.setVolume" | "track.setPan" | "track.setMute" => {
                let param = match action.id {
                    "track.setVolume" => suhina_engine::model::automation::VOLUME,
                    "track.setPan" => suhina_engine::model::automation::PAN,
                    _ => suhina_engine::model::automation::MUTE,
                };
                // One track moved by hand; a value set on many at once brings none forward.
                match action.params["tracks"].as_array().map(Vec::as_slice) {
                    Some([one]) => id(one).map(|track| (track, LaneKey::mixer(param))).into_iter().collect(),
                    _ => Vec::new(),
                }
            }
            "device.setParam" => {
                let track = id(&action.params["track"]);
                let device = detail_view::DeviceAt::parse(&action.params["device"]);
                let param = match &action.params["param"] {
                    serde_json::Value::String(text) => Some(text.clone()),
                    serde_json::Value::Number(number) => Some(number.to_string()),
                    _ => None,
                };
                // Lanes are of the devices on the track's own chain, not inside a device group.
                match (track, device, param) {
                    (Some(track), Some(device), Some(param)) if device.0.len() == 1 => device
                        .0
                        .first()
                        .map(|&index| (track, LaneKey { device: Some(index), param }))
                        .into_iter()
                        .collect(),
                    _ => Vec::new(),
                }
            }
            _ => return,
        };
        let Some((_, _, timeline)) = self.timeline.as_ref() else { return };
        for (track, key) in touched {
            self.arrangement.automation.focus(track, key, &timeline.automation);
        }
    }

    /// Ends the window's open gesture once no mouse button is down, so a drag is one undo step
    /// that closes on mouse up (#1146), and the next drag of a selection counts from where it
    /// stands then. A range tool's gesture ([`crate::arrangement::automation_lanes::RANGE_GESTURE`])
    /// stays open: its next click joins it, and any other edit ends it. So does a run of arrow keys
    /// on a track ([`KEY_GESTURE`]).
    pub(super) fn end_gesture_on_release(&mut self, ctx: &egui::Context) {
        // A native color window has its own pointer state and ends its gesture itself.
        if self.open_gesture.as_deref() == Some(crate::interaction::color_picker::panel::GESTURE) {
            return;
        }
        if ctx.input(|i| i.pointer.any_down()) {
            return;
        }
        let range = crate::arrangement::automation_lanes::RANGE_GESTURE;
        let Some(gesture) = self.open_gesture.take_if(|g| !g.starts_with(range) && !g.starts_with(KEY_GESTURE)) else {
            return;
        };
        self.selection_drag = None;
        if let Ok(session) = self.projects.session_mut(None) {
            // Ending a gesture that is no longer open (an edit ended it) does nothing.
            let _ = session.execute("history.endGesture", &json!({ "gesture": gesture }));
        }
    }

    /// A fader, pan or send moved on one of several selected tracks (a drag, the wheel, the arrow
    /// keys), as `track.setMixerValues` on all of them: each keeps its distance from the one
    /// moved, counted from where the selection stood when the drag began, so going to the end of
    /// the range and back leaves it as it was. A send at silence counts as the bottom of the
    /// range, so sends not used yet come up together. A send without a `gesture` was typed or
    /// reset: every track takes that value. `None` when it is not part of a selection.
    pub(super) fn drag_to_selection(&mut self, action: &Action) -> Option<Action> {
        let id = |v: &serde_json::Value| v.as_u64().and_then(|n| u32::try_from(n).ok()).map(TrackId);
        let (control, moved, target, value) = match action.id {
            "track.setVolume" | "track.setPan" if action.params.get("gesture").is_some() => {
                let [one] = action.params["tracks"].as_array()?.as_slice() else { return None };
                match action.id {
                    "track.setVolume" => ("volume", id(one)?, None, &action.params["db"]),
                    _ => ("pan", id(one)?, None, &action.params["pan"]),
                }
            }
            "track.setSend" => {
                ("send", id(&action.params["track"])?, id(&action.params["return"]), &action.params["level"])
            }
            _ => return None,
        };
        let selected = self.arrangement.selected_tracks.clone();
        if selected.len() < 2 || !selected.contains(&moved) {
            self.selection_drag = None;
            return None;
        }
        let (floor, top) = if control == "send" { SEND_RANGE } else { VOLUME_RANGE };
        // The drag's first frame finds no selection drag: the window drops it when a drag ends.
        let outright = action.params.get("gesture").is_none();
        let same = |d: &&SelectionDrag| d.control == control && d.moved == moved && d.target == target;
        let start = match self.selection_drag.as_ref().filter(same).filter(|_| !outright) {
            Some(drag) => drag.start.clone(),
            None => {
                let project = self.session()?.project();
                let is_return = |t: TrackId| {
                    project.channel_of_track(t).is_some_and(|c| c.role == suhina_engine::model::ChannelRole::Effect)
                };
                selected
                    .iter()
                    .filter(|t| **t != TrackId::MAIN && Some(**t) != target)
                    .filter(|t| control != "send" || **t == moved || !is_return(**t))
                    .filter_map(|t| Some((*t, mixer_value(project, *t, control, target, floor)?)))
                    .collect()
            }
        };
        let from = start.iter().find(|(t, _)| *t == moved)?.1;
        let to = value.as_f64().unwrap_or(floor);
        let values: Vec<f64> = start
            .iter()
            .map(|(_, was)| match control {
                "pan" => ((was + to - from).clamp(-1.0, 1.0) * 100.0).round() / 100.0,
                _ if to <= floor || (!outright && was + to - from <= floor) => SILENCE_DB,
                _ if outright => (to.min(top) * 10.0).round() / 10.0,
                _ => ((was + to - from).min(top) * 10.0).round() / 10.0,
            })
            .collect();
        let tracks: Vec<u32> = start.iter().map(|(t, _)| t.0).collect();
        let mut params = json!({ "tracks": tracks, "control": control, "values": values });
        if let Some(gesture) = action.params.get("gesture") {
            params["gesture"] = gesture.clone();
        }
        if let Some(target) = target {
            params["return"] = json!(target.0);
        }
        self.selection_drag = Some(SelectionDrag { control, moved, target, start });
        Some(Action::new("track.setMixerValues", params))
    }

    /// `action` widened to the selection it is part of (#948): `device.setEnabled` on one of
    /// several devices picked on its track becomes `device.setEnabledMany` on all of them, and
    /// `track.setMute`, `track.setVolume` or `track.setPan` on one of several selected tracks
    /// sets them all; `None` otherwise.
    pub(super) fn to_selection(&self, action: &Action) -> Option<Action> {
        let id = |v: &serde_json::Value| v.as_u64().and_then(|n| u32::try_from(n).ok());
        match action.id {
            "device.setEnabled" => {
                let track = TrackId(id(&action.params["track"])?);
                let device = detail_view::DeviceAt::parse(&action.params["device"])?;
                let picks = self.device_picks();
                if picks.len() < 2 || !picks.contains(&(track, device)) || picks.iter().any(|(t, _)| *t != track) {
                    return None;
                }
                let devices = self.picked_devices();
                let enabled = action.params["enabled"].clone();
                Some(Action::new(
                    "device.setEnabledMany",
                    json!({ "track": track.0, "devices": devices, "enabled": enabled }),
                ))
            }
            // A value set on one of several selected tracks, by a click or a typed number, is set
            // on all of them (#707, #948); a drag or the arrow keys go through `drag_to_selection`.
            "track.setMute" | "track.setVolume" | "track.setPan" => {
                let [one] = action.params["tracks"].as_array()?.as_slice() else { return None };
                let track = TrackId(id(one)?);
                let selected = &self.arrangement.selected_tracks;
                if selected.len() < 2 || !selected.contains(&track) {
                    return None;
                }
                let tracks: Vec<u32> = selected.iter().filter(|t| **t != TrackId::MAIN).map(|t| t.0).collect();
                let mut params = action.params.clone();
                params["tracks"] = json!(tracks);
                Some(Action::new(action.id, params))
            }
            _ => None,
        }
    }

    /// Whether the view shown has a track header selected and the keys on the headers (a header
    /// was clicked last, not a clip, a slot or a lane).
    pub(super) fn headers_have_keys(&self) -> bool {
        match self.shown {
            View::Arrangement => self.arrangement.track_focus && !self.arrangement.selected_tracks.is_empty(),
            View::Session => self.view.track_focus && self.view.selected.is_some(),
        }
    }

    /// Selects `tracks` in both views as a header click would, the first one shown in the
    /// detail area and scrolled into view (#918); nothing for none.
    pub(super) fn select_tracks(&mut self, tracks: Vec<TrackId>) {
        let Some(&first) = tracks.first() else { return };
        self.arrangement.selected_tracks.clone_from(&tracks);
        self.arrangement.track_focus = true;
        self.arrangement.reveal = Some(first);
        self.view.selected = Some(first);
        self.view.selected_tracks = tracks;
        self.view.selected_slot = None;
        self.view.track_focus = true;
        self.view.reveal = Some(first);
    }

    /// The arm key (`selection.arm`): arms the selected tracks that record notes or audio, or
    /// disarms them when every one is armed. Arming disarms the other tracks, as a click on an
    /// arm button does, so the selection is what records; select a MIDI and an audio track to
    /// record both. With no track selected, the track of the selected clip.
    fn arm_selected(&mut self, actions: &mut Vec<Action>) {
        let mut selected: Vec<TrackId> = match self.shown {
            View::Session => self.view.header_tracks(),
            View::Arrangement => self.arrangement.selected_tracks.clone(),
        };
        if selected.is_empty() {
            let clip = match self.shown {
                View::Session => self.view.selected_slot.map(|(track, _)| track),
                View::Arrangement => self.arrangement.selected_clip().map(|(track, _)| track),
            };
            selected.extend(clip);
        }
        let Some(session) = self.session() else { return };
        let project = session.project();
        let tracks: Vec<TrackId> = project
            .tracks
            .iter()
            .map(|t| t.id)
            .filter(|id| selected.contains(id) && takes_input(project, *id))
            .collect();
        let arm = !tracks.iter().all(|track| session.is_armed(*track));
        if tracks.is_empty() {
            self.status = Status::Hint("Select a MIDI or audio track to arm".into());
            return;
        }
        for (i, track) in tracks.iter().enumerate() {
            actions.push(Action::new(
                "track.setArm",
                json!({ "track": track.0, "armed": arm, "exclusive": arm && i == 0 }),
            ));
        }
    }

    /// The track worked on, which copied devices are pasted on and the quick-add palette adds
    /// to: the track of the clip or slot clicked last, else the selected track.
    pub(super) fn paste_track(&self) -> Option<TrackId> {
        match self.shown {
            View::Session if !self.view.track_focus => {
                self.view.selected_slot.map(|(track, _)| track).or(self.view.selected)
            }
            View::Arrangement if !self.arrangement.track_focus => {
                self.arrangement.selected_clip().map(|(track, _)| track).or_else(|| self.selected_track())
            }
            _ => self.selected_track(),
        }
    }

    /// The track selected in the view shown.
    pub(super) fn selected_track(&self) -> Option<TrackId> {
        match self.shown {
            View::Session => self.view.selected,
            View::Arrangement => self.arrangement.selected_tracks.first().copied(),
        }
    }

    /// Moves the window to the session's selection (`docs/spec/selection.md` › The window
    /// follows): a command from the CLI, MCP or a surface program moves the track highlight and
    /// the device picked in the chain. The window's own multi-picks stay its own; only the one
    /// the selection names changes.
    pub(super) fn follow_session_selection(&mut self) {
        let Some(session) = self.session() else { return };
        let Some(track) = session.selected_track() else {
            // An empty selection clears a window highlight whose track has gone, as a removal
            // does. A window pick of a track that exists stays until the frame publishes it.
            if let Some(shown) = self.selected_track()
                && session.project().track(shown).is_none()
            {
                self.arrangement.selected_tracks.clear();
                self.view.selected = None;
                self.view.selected_tracks.clear();
                self.view.selected_slot = None;
                self.selected_device = None;
                self.device_picks.clear();
            }
            return;
        };
        let device = session.selected_device_path();
        let selected_clip = session.selected_clip();
        let selected_slot = session.selected_slot();
        let clip_place = selected_clip.and_then(|(_, clip)| session.project().clip_place(clip));
        let slot_of_clip = match clip_place {
            Some(suhina_engine::model::ClipPlace::Slot { column, slot }) => {
                session.project().launcher.columns.get(column).map(|column| (column.track, slot))
            }
            _ => None,
        };
        let lane_of_clip = match clip_place {
            Some(suhina_engine::model::ClipPlace::Lane { lane, .. }) => {
                session.project().arrangement.lanes.get(lane).and_then(|lane| lane.track)
            }
            _ => None,
        };
        if self.selected_track() != Some(track) {
            self.arrangement.select_one(track);
            self.view.selected = Some(track);
            self.view.selected_tracks = vec![track];
            if self.view.selected_slot.is_some_and(|(slot_track, _)| slot_track != track) {
                self.view.selected_slot = None;
            }
        }
        let picked = device.map(|path| (track, detail_view::DeviceAt(path)));
        if self.selected_device != picked {
            self.selected_device = picked.clone();
            self.device_picks = picked.into_iter().collect();
        }
        // The selected clip follows where the clip now sits: its Launcher slot or its
        // Arrangement lane. A window pick stays until the frame publishes it, as a track's does:
        // only a clip the session selects moves the window.
        if let Some((slot_track, slot)) = selected_slot
            && self.view.selected_slot != Some((slot_track, slot))
        {
            self.view.select_slot(slot_track, slot);
        }
        if let Some((_, clip)) = selected_clip {
            if let Some((slot_track, slot)) = slot_of_clip
                && self.view.selected_slot != Some((slot_track, slot))
            {
                self.view.select_slot(slot_track, slot);
            }
            if let Some(lane_track) = lane_of_clip
                && self.arrangement.selected_clip() != Some((lane_track, clip))
            {
                self.arrangement.select_clip(lane_track, clip);
            }
        }
    }

    /// The clip in the Launcher's slot `scene` of `track`, as the active project has it.
    fn slot_clip(&self, track: TrackId, scene: usize) -> Option<(TrackId, ClipId)> {
        let column = self.session()?.project().launcher.columns.iter().find(|column| column.track == track)?;
        let clip = column.slots.get(scene)?.clip.as_ref()?;
        Some((track, clip.id))
    }

    /// The Launcher slot the window points at, empty or filled, while the Launcher is shown.
    fn window_slot(&self) -> Option<(TrackId, usize)> {
        (self.shown == View::Session).then_some(self.view.selected_slot).flatten()
    }

    /// The clip the window points at: the Launcher's selected slot's clip, or the Arrangement's
    /// selected clip, by the view shown.
    fn window_clip(&self) -> Option<(TrackId, ClipId)> {
        match self.shown {
            View::Session => {
                let (track, scene) = self.view.selected_slot?;
                self.slot_clip(track, scene)
            }
            View::Arrangement => self.arrangement.selected_clip(),
        }
    }

    /// Sets the session's selection from the window's, after a click or a key moved it
    /// (`docs/spec/selection.md` › The window follows): the window runs the same commands a
    /// script or an agent would, so both point at the same track and device.
    /// `window_before` is what the window pointed at when the frame began, after following the
    /// session: only a change from that is the window's to publish.
    pub(super) fn publish_session_selection(&mut self, window_before: WindowSelection) {
        // A command the frame ran — a surface program's, the CLI's, MCP's — can move the
        // session's selection before the window has followed it. The window still shows the old
        // one, and publishing that would undo the command (a controller's Device arrow would
        // step and spring back).
        let window = self.window_selection();
        if window == window_before {
            return;
        }
        let (Some(track), _, window_clip, window_slot, shown) = window else { return };
        let (_, _, clip_before, slot_before, shown_before) = window_before;
        let Some(session) = self.session() else { return };
        let selected_track = session.selected_track();
        let selected_slot = session.selected_slot();
        if selected_track != Some(track) {
            self.run(&Action::new("track.select", json!({ "track": track.0 })));
        }
        // A device clicked on another track goes in the same frame as that track's selection;
        // otherwise the next frame would follow the track's first device and replace it.
        if let Some((picked_track, at)) = self.selected_device.clone().filter(|(t, _)| *t == track) {
            let now = self.session().and_then(Session::selected_device_path);
            if now.as_deref() != Some(at.0.as_slice()) {
                self.run(&Action::new("device.select", json!({ "track": picked_track.0, "device": at.value() })));
            }
        }
        // A clip clicked in the Launcher or the Arrangement is published by its track and id;
        // an empty Launcher slot by slot.select, which clears any clip and keeps the slot. A clip
        // cleared in the shown view is published as off. Switching views keeps the selection in
        // the other one; only a pick in the shown view changes it. Compare the clip and slot with
        // the frame's start, not the session: a device-only change must not publish the window's
        // older clip pick again after a command cleared it.
        let empty_slot = window_slot.filter(|_| window_clip.is_none());
        let slot_picked = window_slot != slot_before;
        // In the Launcher a clip is picked by picking its slot; the slot's contents can change
        // under a command without the window picking anything. The Arrangement keeps the clip
        // itself, so there a changed clip is the pick.
        let clip_picked = match shown {
            View::Session => slot_picked,
            View::Arrangement => window_clip != clip_before,
        };
        if empty_slot.is_none() && clip_picked && (window_clip.is_some() || shown == shown_before) {
            let params = match window_clip {
                Some((clip_track, clip)) => json!({ "track": clip_track.0, "clip": clip.0 }),
                None => json!({ "off": true }),
            };
            self.run(&Action::new("clip.select", params));
        }
        if shown == shown_before {
            if let Some((slot_track, scene)) = empty_slot {
                if slot_picked {
                    self.run(&Action::new("slot.select", json!({ "track": slot_track.0, "scene": scene })));
                }
            } else if slot_picked && selected_slot.is_some() && window_clip.is_none() {
                self.run(&Action::new("slot.select", json!({ "off": true })));
            }
        }
    }

    /// What the window points at for the selection: its primary track, the device picked in the
    /// chain, and the clip the shown view holds. The window's own multi-picks are not part of it.
    pub(super) fn window_selection(&self) -> WindowSelection {
        (self.selected_track(), self.selected_device.clone(), self.window_clip(), self.window_slot(), self.shown)
    }
}

/// What the gestures of the arrow keys on a track's volume or pan start with.
const KEY_GESTURE: &str = "mixer-key:";

/// A selection moving together with one of its faders, pans or sends.
pub(super) struct SelectionDrag {
    control: &'static str,
    /// The track whose control is moved.
    moved: TrackId,
    /// The return, for a send.
    target: Option<TrackId>,
    /// Every track it moves and where it stood when the drag began.
    start: Vec<(TrackId, f64)>,
}

/// A level below what `track.setMixerValues` counts as sound.
const SILENCE_DB: f64 = -200.0;

/// Where `track`'s `control` stands now: dB from `floor` up, or a pan.
fn mixer_value(
    project: &suhina_engine::model::Project,
    track: TrackId,
    control: &str,
    target: Option<TrackId>,
    floor: f64,
) -> Option<f64> {
    let channel = project.channel_of_track(track)?;
    let db = |gain: f64| if gain > 0.0 { (20.0 * gain.log10()).max(floor) } else { floor };
    match (control, target) {
        ("volume", _) => Some(db(channel.volume)),
        ("pan", _) => Some(channel.pan),
        (_, Some(target)) => {
            let target = project.channel_of_track(target)?.id;
            // A track without the send is not given one by a drag of another's.
            channel.sends.iter().find(|s| s.target == target).map(|s| db(s.level))
        }
        _ => None,
    }
}

/// A scene as the window shows it: from 1, where the commands count from 0.
fn shown_scene(scene: &serde_json::Value) -> String {
    scene.as_u64().map_or_else(|| scene.to_string(), |n| n.saturating_add(1).to_string())
}

/// A mapping command's source as the window shows it on a mapped control: "Q", "Note 36",
/// "Ch 10 Note 36"; a source that does not parse is shown as it was given.
fn mapping_source(source: &str) -> String {
    suhina_engine::model::MappingSource::from_name(source)
        .map_or_else(|| source.trim_start_matches("key:").to_string(), |s| s.label())
}

/// A mapping command's target in words: "track 2 scene 1", "scene 3", "the stop button of track 2".
pub(super) fn mapping_target(p: &serde_json::Value) -> String {
    let t = &p["target"];
    match t["command"].as_str() {
        Some("clip.launch") => format!("track {} scene {}", t["track"], shown_scene(&t["scene"])),
        Some("scene.launch") => format!("scene {}", shown_scene(&t["scene"])),
        Some("track.stop") => format!("the stop button of track {}", t["track"]),
        _ => String::new(),
    }
}

/// What the status bar says after a command ran, or nothing for silent ones. `track_name` names
/// a track the command's parameters give (by id), as its header shows it.
pub(super) fn describe(action: &Action, track_name: &dyn Fn(&serde_json::Value) -> String) -> Option<String> {
    let p = &action.params;
    Some(match action.id {
        "clip.launch" => format!("Launched scene {} on {}", shown_scene(&p["scene"]), track_name(&p["track"])),
        "scene.launch" => format!("Launched scene {}", shown_scene(&p["scene"])),
        "track.freeze" | "track.unfreeze" => {
            let did = if action.id == "track.freeze" { "Froze" } else { "Unfroze" };
            match p["tracks"].as_array().map(Vec::as_slice) {
                Some([track]) => format!("{did} {}", track_name(track)),
                Some(tracks) => format!("{did} {} tracks", tracks.len()),
                None => format!("{did} {}", track_name(&p["track"])),
            }
        }
        "track.stop" => format!("Stopping track {}", p["track"]),
        "launcher.stopAll" => "Stopping all clips".into(),
        "mapping.add" => {
            format!("Mapped {} to {}", mapping_source(p["source"].as_str().unwrap_or_default()), mapping_target(p))
        }
        "mapping.remove" => match (p.get("target"), p["source"].as_str(), p["index"].as_u64()) {
            (Some(_), ..) => format!("Removed the keys of {}", mapping_target(p)),
            (None, Some(source), _) => format!("Removed the mapping of {}", mapping_source(source)),
            (None, None, Some(index)) => format!("Removed mapping {index}"),
            _ => "Removed a mapping".into(),
        },
        "launcher.setQuantization" => format!("Launch quantisation {}", p["value"].as_str().unwrap_or_default()),
        "clip.setLaunchMode" => format!("Launch mode {}", p["mode"].as_str().unwrap_or_default()),
        "clip.setQuantization" => format!("Clip launch quantisation {}", p["value"].as_str().unwrap_or_default()),
        "clip.setLegato" => {
            if p["on"] == true {
                "Legato on".into()
            } else {
                "Legato off".into()
            }
        }
        "transport.setTempo" => format!("Tempo {}", p["bpm"]),
        "clip.copy" => match p["slots"].as_array().map(Vec::len) {
            Some(n) if n > 1 => format!("Copied {n} slots"),
            _ => "Copied the clip".into(),
        },
        "clip.delete" if p["slots"].as_array().is_some_and(|s| s.len() > 1) => {
            format!("Deleted the clips of {} slots", p["slots"].as_array().map_or(0, Vec::len))
        }
        "clip.paste" if p.get("scene").is_some() => {
            format!("Pasted into scene {} on {}", shown_scene(&p["scene"]), track_name(&p["track"]))
        }
        "clip.paste" => "Pasted the clip".into(),
        "edit.undo" => "Undone".into(),
        "edit.redo" => "Redone".into(),
        _ => return None,
    })
}

/// Whether `track` records what it hears: it plays notes or audio and is a regular track, not a
/// return, the main track or a group.
fn takes_input(project: &suhina_engine::model::Project, track: TrackId) -> bool {
    project.track(track).is_some_and(|t| {
        let role = project.channels.iter().find(|c| Some(c.id) == t.channel).map(|c| c.role);
        (t.content.notes || t.content.audio) && matches!(role, None | Some(suhina_engine::model::ChannelRole::Regular))
    })
}

/// Neighbours in selection order: following tracks, then preceding tracks nearest first.
/// Keep alternatives because empty-container cleanup may remove the closest neighbour too.
pub(super) fn tracks_after_removing(project: &suhina_engine::model::Project, removed: &[TrackId]) -> Vec<TrackId> {
    let numbered: Vec<TrackId> =
        project.tracks.iter().map(|t| t.id).filter(|id| project.track_number(*id).is_some()).collect();
    let Some(last) = numbered.iter().rposition(|id| removed.contains(id)) else { return Vec::new() };
    let Some(first) = numbered.iter().position(|id| removed.contains(id)) else { return Vec::new() };
    // A deleted group takes the tracks inside it along.
    let inside = |track: TrackId| {
        let mut parent = project.track(track).and_then(|t| t.parent);
        for _ in 0..project.tracks.len() {
            let Some(group) = parent else { return false };
            if removed.contains(&group) {
                return true;
            }
            parent = project.track(group).and_then(|t| t.parent);
        }
        false
    };
    let gone = |id: &TrackId| removed.contains(id) || inside(*id);
    numbered.iter().skip(last + 1).chain(numbered.iter().take(first).rev()).filter(|id| !gone(id)).copied().collect()
}
