// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Buses (`docs/spec/buses.md`): adding one, routing tracks into it, and the rules every edit
//! leaves it by. The engine plays a bus as it plays a group (`suhina_engine`, buses).

use serde_json::{Value, json};
use suhina_model::{AudioInput, Channel, ChannelId, ChannelRole, MidiInput, MidiOutput, Project, Track, TrackId};

use crate::commands::Args;
use crate::commands::{channel_ids, channel_param, track_at};
use crate::files::{MAX_TRACKS, end_of_buses};
use crate::sends::plays_into;
use crate::{CommandError, Session};

/// Where `channel` plays once its track is put into the group of `group`, whose tracks play into
/// the channels `inside` (the ones moving with it too): into the group, except that
///
/// - one that plays into another of them keeps doing so, as it reaches the group through that one;
/// - an FX track or a bus keeps an output it was given (another bus, another group), and one the
///   group already plays into, as a send from the group does, keeps its own: into the group it
///   would feed itself.
pub(crate) fn output_in_group(
    p: &Project,
    channel: ChannelId,
    group: ChannelId,
    left: Option<ChannelId>,
    inside: &[ChannelId],
) -> Option<ChannelId> {
    let own = p.channel(channel).and_then(|c| c.output);
    if own.is_some_and(|output| inside.contains(&output)) {
        return own;
    }
    let free = p.tracks.iter().any(|t| t.channel == Some(channel) && p.placed_freely(t));
    if free && (given(p, own, left) || plays_into(p, group, channel)) { own } else { Some(group) }
}

/// Whether `output` was chosen: not Main, nor the group `left` the track is in.
pub(crate) fn given(p: &Project, output: Option<ChannelId>, left: Option<ChannelId>) -> bool {
    output.is_some()
        && output != left
        && output.and_then(|id| p.channel(id)).is_some_and(|c| c.role != ChannelRole::Master)
}

/// The channels of `tracks` and of every track inside them.
pub(crate) fn channels_of(p: &Project, tracks: &[TrackId]) -> Vec<ChannelId> {
    tracks.iter().flat_map(|t| p.with_descendants(*t)).filter_map(|t| p.channel_of_track(t).map(|c| c.id)).collect()
}

/// The name of the next bus: "Bus", "Bus 2", "Bus 3" and so on, the lowest that is free.
fn next_name(p: &Project) -> String {
    let taken = |name: &str| p.tracks.iter().any(|t| t.name.eq_ignore_ascii_case(name));
    std::iter::once("Bus".to_string())
        .chain((2..).map(|n| format!("Bus {n}")))
        .take(MAX_TRACKS + 1)
        .find(|name| !taken(name))
        .unwrap_or_else(|| "Bus".to_string())
}

/// `bus.add`: a bus after the last one, with `tracks` routed to it.
pub(crate) fn add_bus(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p = &mut session.project;
    if p.tracks.len() >= MAX_TRACKS {
        return Err(format!("a project holds at most {MAX_TRACKS} tracks").into());
    }
    let name = match Args::new(params).value("name") {
        None => next_name(p),
        Some(v) => v.as_str().map(str::trim).filter(|n| !n.is_empty()).ok_or("name must be a text, not empty")?.into(),
    };
    let feeders = match Args::new(params).value("tracks") {
        None => Vec::new(),
        Some(_) => feeders(p, params)?,
    };
    let id = TrackId(p.tracks.iter().map(|t| t.id.0).max().unwrap_or(0).checked_add(1).ok_or("too many tracks")?);
    let channel =
        ChannelId(p.channels.iter().map(|c| c.id.0).max().unwrap_or(0).checked_add(1).ok_or("too many channels")?);
    let main = p.channels.iter().find(|c| c.role == ChannelRole::Master).map(|c| c.id);
    let output = shared_output(p, &feeders).or(main);
    p.channels.push(Channel { role: ChannelRole::Submix, output, ..Channel::new(channel, name.clone()) });
    let at = end_of_buses(p);
    p.tracks.insert(at, Track { channel: Some(channel), bus: true, ..Track::new(id, name.clone()) });
    for feeder in feeders {
        if let Some(c) = p.channel_mut(feeder) {
            c.output = Some(channel);
        }
    }
    Ok(json!({ "track": id.0, "name": name }))
}

/// The channels of `params.tracks` to route into a new bus. One that already plays into another
/// of them (a track in a group that is named too) reaches the bus through it, and stays.
fn feeders(p: &Project, params: &Value) -> Result<Vec<ChannelId>, CommandError> {
    let named: Vec<ChannelId> = channel_ids(p, params)?.into_iter().map(|(_, channel)| channel).collect();
    if named.iter().any(|id| p.channel(*id).is_some_and(|c| c.role == ChannelRole::Master)) {
        return Err("Main plays into the audio output, not into a bus".into());
    }
    let through_another = |from: ChannelId| {
        let mut next = p.channel(from).and_then(|c| c.output);
        for _ in 0..p.channels.len() {
            match next {
                Some(id) if id != from && named.contains(&id) => return true,
                Some(id) => next = p.channel(id).and_then(|c| c.output),
                None => return false,
            }
        }
        false
    };
    Ok(named.iter().copied().filter(|&id| !through_another(id)).collect())
}

/// The group or bus every one of `feeders` plays into, so a bus put after them keeps its
/// processing in their path; `None` when they play into Main or into different ones.
pub(crate) fn shared_output(p: &Project, feeders: &[ChannelId]) -> Option<ChannelId> {
    let output = |id: &ChannelId| p.channel(*id).and_then(|c| c.output);
    let first = feeders.first().and_then(output)?;
    let sums = p.channel(first).is_some_and(|c| c.role == ChannelRole::Submix);
    (sums && feeders.iter().all(|id| output(id) == Some(first))).then_some(first)
}

/// `track.setOutput`: where `track`, or every one of `tracks`, plays: Main, a group or a bus.
pub(crate) fn set_output(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let args = Args::new(params);
    let from = match (args.has("track"), args.has("tracks")) {
        (true, true) => return Err("give track or tracks, not both".into()),
        (false, false) => return Err("give track (one track) or tracks (a list)".into()),
        (true, false) => vec![channel_param(session, params)?.id],
        (false, true) => channel_ids(&session.project, params)?.into_iter().map(|(_, channel)| channel).collect(),
    };
    let p = &mut session.project;
    if from.iter().any(|id| p.channel(*id).is_some_and(|c| c.role == ChannelRole::Master)) {
        return Err("Main plays into the audio output; it has no other output".into());
    }
    let to = match args.value("to") {
        Some(Value::String(main)) if main.eq_ignore_ascii_case("main") => None,
        Some(_) => {
            let track = track_at(p, params, "to")?;
            let target = p.channel_of_track(track).ok_or("the target track has no mixer channel")?;
            if target.role != ChannelRole::Submix {
                return Err(format!(
                    "{:?} is not a group or a bus; route to \"main\", a group or a bus",
                    p.shown_track_name(track)
                )
                .into());
            }
            Some((target.id, p.shown_track_name(track)))
        }
        None => return Err("to must be \"main\", a group track or a bus".into()),
    };
    if let Some((target, name)) = &to {
        for id in &from {
            if plays_into(p, *target, *id) {
                return Err(loop_error(p, *id, name));
            }
        }
    }
    for id in from {
        if let Some(channel) = p.channel_mut(id) {
            channel.output = to.as_ref().map(|(target, _)| *target);
        }
    }
    Ok(json!({ "to": to.map_or_else(|| "main".to_string(), |(_, name)| name) }))
}

/// Why the track of `from` cannot play into the track named `to`, which plays into it.
pub(crate) fn loop_error(p: &Project, from: ChannelId, to: &str) -> CommandError {
    let from = p.tracks.iter().find(|t| t.channel == Some(from)).map(|t| p.shown_track_name(t.id)).unwrap_or_default();
    if from == to {
        return format!("{from:?} cannot play into itself").into();
    }
    format!("{from:?} cannot play into {to:?}: {to:?} already plays into it, which would make a loop").into()
}

/// Refuses an edit that left a bus as one cannot be: holding tracks or clips, frozen, or with an
/// input or a MIDI output. Looked at after every edit, so it holds for a command that reaches the
/// bus through a selection, a range or a drag as well.
pub(crate) fn check(p: &Project) -> Result<(), CommandError> {
    for bus in p.tracks.iter().filter(|t| t.bus) {
        let refuse = |why: &str| -> Result<(), CommandError> { Err(format!("{:?} is a bus: {why}", bus.name).into()) };
        if p.tracks.iter().any(|t| t.parent == Some(bus.id)) {
            return refuse("tracks play into it through their outputs and sends, and none go inside it");
        }
        let lanes = p.arrangement.lanes.iter().any(|l| l.track == Some(bus.id) && !l.clips.is_empty());
        let takes = p.arrangement.takes.iter().any(|t| t.track == bus.id);
        let slots = p.launcher.columns.iter().any(|c| c.track == bus.id && c.slots.iter().any(|s| s.clip.is_some()));
        if lanes || takes || slots {
            return refuse("it holds no clips");
        }
        if bus.frozen {
            return refuse("it cannot be frozen");
        }
        if bus.midi_input != MidiInput::default() || bus.audio_input != AudioInput::default() {
            return refuse("it hears what other tracks play into it, and no input");
        }
        if bus.midi_output != MidiOutput::default() {
            return refuse("it plays no notes to send on");
        }
    }
    Ok(())
}
