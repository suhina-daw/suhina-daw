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

/// The tracks every other one can send to, in the order their knobs stand: the returns and the
/// groups something already sends to, then every bus.
pub(crate) fn send_destinations(project: &Project) -> Vec<&Track> {
    let role = |t: &Track| t.channel.and_then(|id| project.channel(id)).map(|c| c.role);
    let sent_to = |t: &Track| {
        t.channel.is_some_and(|id| project.channels.iter().any(|c| c.sends.iter().any(|send| send.target == id)))
    };
    let first = project.tracks.iter().filter(|t| {
        !t.bus
            && match role(t) {
                Some(ChannelRole::Effect) => true,
                Some(ChannelRole::Submix) => sent_to(t),
                _ => false,
            }
    });
    first.chain(project.tracks.iter().filter(|t| t.bus && role(t).is_some())).collect()
}

/// `track`'s send to each of `destinations` but itself.
pub(crate) fn send_knobs(
    project: &Project,
    destinations: &[&Track],
    track: &Track,
    channel: &Channel,
) -> Vec<SendKnob> {
    destinations
        .iter()
        .filter(|to| to.id != track.id)
        .map(|to| {
            let send = channel.sends.iter().find(|s| Some(s.target) == to.channel);
            let index = project.tracks.iter().position(|t| t.id == to.id).unwrap_or(0);
            SendKnob {
                target: to.id,
                name: to.name.clone(),
                color: super::grid::track_color(to, index),
                level_db: send.map_or(f64::NEG_INFINITY, |s| gain_to_db(s.level)),
                pre_fader: send.is_some_and(|s| s.pre_fader),
            }
        })
        .collect()
}

#[cfg(test)]
#[path = "outputs_tests.rs"]
mod tests;
