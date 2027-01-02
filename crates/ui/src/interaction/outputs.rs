// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Where a track can play (`docs/spec/buses.md` › Routing into a bus): the list every output
//! drop-down opens, in the track headers, the mixer strips and their I/O section, and the
//! returns, groups and buses a track can send to.

use egui::Ui;
use serde_json::json;
use suhina_engine::model::{Channel, ChannelRole, Project, Track, TrackId};

use crate::interaction::grid::{SendKnob, gain_to_db};
use crate::kit::menu;
use crate::kit::widgets::Action;

/// A group or a bus an output can name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputTarget {
    pub track: TrackId,
    pub name: String,
    pub bus: bool,
    /// The tracks it plays into itself, through outputs and sends: none of them can play into it.
    pub plays_into: Vec<TrackId>,
}

/// Every group and bus of `project`, in track order.
pub fn output_targets(project: &Project) -> Vec<OutputTarget> {
    project
        .tracks
        .iter()
        .filter_map(|track| {
            let channel = project.channel(track.channel?)?;
            if channel.role != ChannelRole::Submix {
                return None;
            }
            let fed = suhina_session::channels_fed_by(project, channel.id);
            Some(OutputTarget {
                track: track.id,
                name: project.shown_track_name(track.id),
                bus: track.bus,
                plays_into: project
                    .tracks
                    .iter()
                    .filter(|t| t.id != track.id && t.channel.is_some_and(|c| fed.contains(&c)))
                    .map(|t| t.id)
                    .collect(),
            })
        })
        .collect()
}

/// The track whose output list is open.
pub struct OutputOf<'a> {
    pub track: TrackId,
    pub name: &'a str,
    /// The group or bus it plays into now, and whether that is Main.
    pub output: Option<TrackId>,
    pub main: bool,
    /// The selected tracks, all of which a pick routes when this one is among them.
    pub selection: &'a [TrackId],
}

/// The output list: Main, then the groups, then the buses, under a heading each. One that plays
/// into the track, or into a selected one the pick would route, is grayed and says why.
pub fn output_list(ui: &mut Ui, of: &OutputOf<'_>, targets: &[OutputTarget], actions: &mut Vec<Action>) {
    let several = of.selection.len() > 1 && of.selection.contains(&of.track);
    let routed: Vec<TrackId> =
        if several { of.selection.iter().copied().filter(|t| *t != TrackId::MAIN).collect() } else { vec![of.track] };
    let mut pick = |to: serde_json::Value| {
        let params = if several {
            json!({ "tracks": routed.iter().map(|t| t.0).collect::<Vec<_>>(), "to": to })
        } else {
            json!({ "track": of.track.0, "to": to })
        };
        actions.push(Action::new("track.setOutput", params));
    };
    let height = (ui.ctx().content_rect().height() * 0.6).max(120.0);
    egui::ScrollArea::vertical().max_height(height).auto_shrink([true, true]).show(ui, |ui| {
        if menu::item(ui, "Main", of.main).clicked() {
            if several || !of.main {
                pick("main".into());
            }
            ui.close();
        }
        for (heading, buses) in [("Groups", false), ("Buses", true)] {
            let mut listed = targets.iter().filter(|t| t.bus == buses && t.track != of.track).peekable();
            if listed.peek().is_some() {
                menu::heading(ui, heading);
            }
            for target in listed {
                let on = of.output == Some(target.track);
                let refused = refusal(target, &routed, of);
                let entry = menu::Entry::new(&target.name).chosen(on).enabled(refused.is_none()).show(ui);
                if let Some(why) = refused {
                    entry.on_hover_text(why);
                } else if entry.clicked() {
                    if several || !on {
                        pick(target.track.0.into());
                    }
                    ui.close();
                }
            }
        }
    });
}

/// Why `target` cannot be the output of every track in `routed`, if it cannot.
fn refusal(target: &OutputTarget, routed: &[TrackId], of: &OutputOf<'_>) -> Option<String> {
    if routed.contains(&target.track) {
        return Some(format!("{} is one of the selected tracks: it cannot play into itself", target.name));
    }
    let blocked = routed.iter().find(|t| target.plays_into.contains(t))?;
    let who = if *blocked == of.track { of.name } else { "a selected track" };
    Some(format!("{} already plays into {who}, so this would make a loop", target.name))
}

/// An FX track, a group or a bus a track can be given a send to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SendTarget {
    pub track: TrackId,
    pub name: String,
    kind: ChannelRole,
    bus: bool,
    /// The tracks it plays into itself, through outputs and sends: none of them can send to it.
    plays_into: Vec<TrackId>,
}

/// Every FX track, group and bus of `project`, in track order.
pub fn send_targets(project: &Project) -> Vec<SendTarget> {
    let target = |track: &Track| {
        let channel = project.channel(track.channel?)?;
        if !matches!(channel.role, ChannelRole::Effect | ChannelRole::Submix) {
            return None;
        }
        let fed = suhina_session::channels_fed_by(project, channel.id);
        let into = |t: &&Track| t.id != track.id && t.channel.is_some_and(|c| fed.contains(&c));
        Some(SendTarget {
            track: track.id,
            name: project.shown_track_name(track.id),
            kind: channel.role,
            bus: track.bus,
            plays_into: project.tracks.iter().filter(into).map(|t| t.id).collect(),
        })
    };
    project.tracks.iter().filter_map(target).collect()
}

/// The tracks a pick in a send menu is for, and the sends the one it was opened on has.
pub struct SendsOf<'a> {
    pub track: TrackId,
    pub sends: &'a [SendKnob],
    /// The selected tracks, all of which a pick is for when this one is among them.
    pub selection: &'a [TrackId],
}

/// What a track sends to: the FX tracks, groups and buses under a heading each, the ones it has a
/// send to ticked. A pick gives it the send or takes it away; the last entry adds an FX track with
/// a send to it. One that plays into the track is grayed and says why.
pub fn send_list(ui: &mut Ui, of: &SendsOf<'_>, targets: &[SendTarget], actions: &mut Vec<Action>) {
    let several = of.selection.len() > 1 && of.selection.contains(&of.track);
    let from: Vec<TrackId> =
        if several { of.selection.iter().copied().filter(|t| *t != TrackId::MAIN).collect() } else { vec![of.track] };
    let tracks = json!(from.iter().map(|t| t.0).collect::<Vec<_>>());
    // Groups and buses are on summing channels, told apart by whether the track is a bus.
    let sections = [
        ("FX tracks", ChannelRole::Effect, false),
        ("Groups", ChannelRole::Submix, false),
        ("Buses", ChannelRole::Submix, true),
    ];
    for (heading, kind, bus) in sections {
        let mut listed =
            targets.iter().filter(|t| (t.kind, t.bus) == (kind, bus) && !from.contains(&t.track)).peekable();
        if listed.peek().is_some() {
            menu::heading(ui, heading);
        }
        for target in listed {
            let on = of.sends.iter().any(|s| s.target == target.track);
            let loops = !on && target.plays_into.iter().any(|t| from.contains(t));
            let entry = menu::Entry::new(&target.name).check(on).enabled(!loops).show(ui);
            if loops {
                entry.on_hover_text(format!("{} plays into this track, so a send would make a loop", target.name));
            } else if entry.clicked() {
                let command = if on { "track.removeSend" } else { "track.addSend" };
                actions.push(Action::new(command, json!({ "tracks": tracks, "return": target.track.0 })));
                ui.close();
            }
        }
    }
    menu::separator(ui);
    if menu::command(ui, menu::icons::FX, "New FX track", None, true).clicked() {
        actions.push(Action::new("return.add", json!({ "tracks": tracks })));
        ui.close();
    }
}

/// The entry of a send's own menu that takes it away from its track.
pub fn remove_send_entry(ui: &mut Ui, track: TrackId, target: TrackId, actions: &mut Vec<Action>) {
    if menu::command(ui, menu::icons::CLOSE, "Remove send", None, true).clicked() {
        actions.push(Action::new("track.removeSend", json!({ "track": track.0, "return": target.0 })));
        ui.close();
    }
}

/// The sends `channel` has, in the order of the tracks they go to, so every strip has them alike.
pub(crate) fn send_knobs(project: &Project, channel: &Channel) -> Vec<SendKnob> {
    let knob = |(index, to): (usize, &Track)| {
        let send = channel.sends.iter().find(|s| Some(s.target) == to.channel)?;
        Some(SendKnob {
            target: to.id,
            name: to.name.clone(),
            color: super::grid::track_color(to, index),
            level_db: gain_to_db(send.level),
            pre_fader: send.pre_fader,
        })
    };
    if channel.sends.is_empty() { Vec::new() } else { project.tracks.iter().enumerate().filter_map(knob).collect() }
}

#[cfg(test)]
#[path = "outputs_tests.rs"]
mod tests;
