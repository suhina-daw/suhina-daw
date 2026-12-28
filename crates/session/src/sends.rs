// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Sends and return tracks: the send of a track to a return, a bus or a group (level, before or after the fader)
//! and adding, removing and renaming returns. The engine plays them (`suhina_engine`, sends).

use serde_json::{Value, json};
use suhina_model::{Channel, ChannelId, ChannelRole, ContentKinds, Project, Send, Track, TrackId};

use crate::commands::Args;
use crate::commands::{channel_ids, channel_param, remove_track, track_at};
use crate::files::MAX_TRACKS;
use crate::{CommandError, Session};

/// The loudest a send can be, in dB: all of the track's signal, never more of it.
const MAX_SEND_DB: f64 = 0.0;

/// The return track in `params[key]` and its channel; an error for any other track.
fn return_at(p: &Project, params: &Value, key: &str) -> Result<(TrackId, ChannelId), CommandError> {
    destination_at(p, params, key, false)
}

fn destination_at(
    p: &Project,
    params: &Value,
    key: &str,
    allow_group: bool,
) -> Result<(TrackId, ChannelId), CommandError> {
    let track = track_at(p, params, key)?;
    let channel = p
        .tracks
        .iter()
        .find(|t| t.id == track)
        .and_then(|t| t.channel)
        .and_then(|id| p.channel(id))
        .filter(|c| c.role == ChannelRole::Effect || (allow_group && c.role == ChannelRole::Submix))
        .ok_or_else(|| {
            format!(
                "{key} must be a {}; project.tracks lists them",
                if allow_group { "FX track, a bus or a group" } else { "FX track" }
            )
        })?;
    Ok((track, channel.id))
}

/// Whether the channel `from` plays, through outputs and sends, into `to`.
pub(crate) fn plays_into(p: &Project, from: ChannelId, to: ChannelId) -> bool {
    channels_fed_by(p, from).contains(&to)
}

/// `from`, then every channel it plays into through outputs and sends, at any distance.
pub fn channels_fed_by(p: &Project, from: ChannelId) -> Vec<ChannelId> {
    let mut seen = vec![from];
    let mut at = 0;
    while let Some(&id) = seen.get(at) {
        if let Some(c) = p.channel(id) {
            for next in c.output.into_iter().chain(c.sends.iter().map(|s| s.target)) {
                if !seen.contains(&next) {
                    seen.push(next);
                }
            }
        }
        at += 1;
    }
    seen
}

/// The send of the track in `params` to the return in `params.return`, made (silent, after the
/// fader) when there is none. Refused when it would feed the track back into itself.
fn send_param<'a>(session: &'a mut Session, params: &Value) -> Result<(&'a mut Send, String), CommandError> {
    let p = &session.project;
    let (ret, target) = destination_at(p, params, "return", true)?;
    let from = channel_param(session, params)?.id;
    let p = &session.project;
    let name = p.track(ret).map(|t| t.name.clone()).unwrap_or_default();
    if from == target {
        return Err("a track cannot send to itself".into());
    }
    let exists = p.channel(from).is_some_and(|c| c.sends.iter().any(|s| s.target == target));
    if !exists && plays_into(p, target, from) {
        return Err(format!("a send to {name:?} would make a loop: it plays back into this track").into());
    }
    let channel = channel_param(session, params)?;
    if !channel.sends.iter().any(|s| s.target == target) {
        channel.sends.push(Send { target, level: 0.0, pre_fader: false });
    }
    let send = channel.sends.iter_mut().find(|s| s.target == target).ok_or("the send is missing")?;
    Ok((send, name))
}

pub(crate) fn set_send(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let db = match Args::new(params).value("level") {
        Some(Value::String(s)) if s == "-inf" => f64::NEG_INFINITY,
        Some(v) => v.as_f64().filter(|n| n.is_finite()).ok_or("level must be a number in dB or \"-inf\"")?,
        None => return Err("level must be a number in dB or \"-inf\"".into()),
    };
    if db > MAX_SEND_DB {
        return Err(format!("level must be at most {MAX_SEND_DB} dB, got {db}").into());
    }
    let gain = if db < -150.0 { 0.0 } else { 10f64.powf(db / 20.0) };
    let (ret, _) = destination_at(&session.project, params, "return", true)?;
    let from = channel_param(session, params)?.id;
    let track = session.project.tracks.iter().find(|t| t.channel == Some(from)).map(|t| t.id);
    let heard_before = track.is_some_and(|t| suhina_engine::send_heard(&session.project, t, ret));
    let (send, name) = send_param(session, params)?;
    let was = send.level;
    send.level = gain;
    // Crossing silence changes solo reachability, including the source's direct output.
    let solo_changed =
        (was > 0.0) != (gain > 0.0) && session.project.channels.iter().any(|c| c.solo && c.role != ChannelRole::Master);
    // A send that plays neither before nor after (a muted track's, one at silence): nothing the
    // engine plays changes, so no new graph (each step of a muted track's knob built one).
    if !solo_changed && !heard_before && !track.is_some_and(|t| suhina_engine::send_heard(&session.project, t, ret)) {
        session.sync.unheard = true;
    }
    // A turn of a send that plays: a playing engine takes it as a message, smoothed, instead of
    // a new graph (one a step held the window up 60 to 80 ms in a large project). One that
    // starts from silence is not in the graph yet and takes a new one.
    if !solo_changed
        && was > 0.0
        && let Some(track) = track
    {
        session.sync.mixer_edits = vec![crate::ParamEdit {
            track,
            device: suhina_engine::MIXER_SEND,
            param: ret.0 as usize,
            value: gain,
            key: 0,
        }];
    }
    let level = (gain > 0.0).then(|| (20.0 * gain.log10() * 100.0).round() / 100.0);
    Ok(json!({ "return": name, "level_db": level }))
}

/// The level a send starts at when none is given, in dB: heard, and under the track itself.
const NEW_SEND_DB: f64 = -12.0;

/// `track.addSend {track or tracks, return, level?}`: gives each track a send to the FX track, bus
/// or group; one that has it already keeps it as it is.
pub(crate) fn add_send(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let db = match Args::new(params).value("level") {
        None => NEW_SEND_DB,
        Some(Value::String(s)) if s == "-inf" => f64::NEG_INFINITY,
        Some(v) => v.as_f64().filter(|n| n.is_finite()).ok_or("level must be a number in dB or \"-inf\"")?,
    };
    if db > MAX_SEND_DB {
        return Err(format!("level must be at most {MAX_SEND_DB} dB, got {db}").into());
    }
    let level = if db < -150.0 { 0.0 } else { 10f64.powf(db / 20.0) };
    let (ret, target) = destination_at(&session.project, params, "return", true)?;
    let from = senders(&session.project, params)?;
    let added = give_sends(&mut session.project, &from, target, level)?;
    Ok(json!({ "return": session.project.shown_track_name(ret), "added": added }))
}

/// Gives each of the channels `from` a send to `target`, and says how many had none.
fn give_sends(p: &mut Project, from: &[ChannelId], target: ChannelId, level: f64) -> Result<usize, CommandError> {
    let mut added = 0;
    for &id in from {
        let track = p.tracks.iter().find(|t| t.channel == Some(id)).map(|t| t.id);
        let name = track.map(|t| p.shown_track_name(t)).unwrap_or_default();
        let has = p.channel(id).is_some_and(|c| c.sends.iter().any(|s| s.target == target));
        if has {
            continue;
        }
        if id == target {
            return Err(format!("{name:?} cannot send to itself").into());
        }
        if plays_into(p, target, id) {
            return Err(format!("a send from {name:?} would make a loop: what it goes to plays back into it").into());
        }
        if let Some(channel) = p.channel_mut(id) {
            channel.sends.push(Send { target, level, pre_fader: false });
            added += 1;
        }
    }
    Ok(added)
}

/// The channels of `params.track`, or of `params.tracks`.
fn senders(p: &Project, params: &Value) -> Result<Vec<ChannelId>, CommandError> {
    let args = Args::new(params);
    match (args.has("track"), args.has("tracks")) {
        (true, true) => Err("give track or tracks, not both".into()),
        (false, false) => Err("give track (one track) or tracks (a list)".into()),
        (true, false) => {
            let track = track_at(p, params, "track")?;
            Ok(vec![p.channel_of_track(track).ok_or("the track has no mixer channel")?.id])
        }
        (false, true) => Ok(channel_ids(p, params)?.into_iter().map(|(_, channel)| channel).collect()),
    }
}

/// `track.removeSend {track or tracks, return}`: takes the send away, so the track shows none there.
pub(crate) fn remove_send(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let (ret, target) = destination_at(&session.project, params, "return", true)?;
    let from = senders(&session.project, params)?;
    let mut removed = 0;
    for channel in session.project.channels.iter_mut().filter(|c| from.contains(&c.id)) {
        let had = channel.sends.len();
        channel.sends.retain(|s| s.target != target);
        removed += had - channel.sends.len();
    }
    if removed == 0 {
        return Err(format!("no send to {:?} to remove", session.project.shown_track_name(ret)).into());
    }
    Ok(json!({ "return": session.project.shown_track_name(ret), "removed": removed }))
}

pub(crate) fn set_send_mode(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let pre_fader = match Args::new(params).raw_str("mode") {
        Some(mode) if mode.eq_ignore_ascii_case("pre") => true,
        Some(mode) if mode.eq_ignore_ascii_case("post") => false,
        _ => return Err("mode must be \"pre\" (before the track's volume and pan) or \"post\"".into()),
    };
    let (send, name) = send_param(session, params)?;
    send.pre_fader = pre_fader;
    Ok(json!({ "return": name, "mode": if pre_fader { "pre" } else { "post" } }))
}

/// The name of the next FX track: "A FX", "B FX" and so on, then "FX n". A letter another FX track's
/// name starts with ("A Reverb") is passed by, as the strips and sends show it alone.
fn next_name(p: &Project) -> String {
    let taken = |name: &str| p.tracks.iter().any(|t| t.name.eq_ignore_ascii_case(name));
    let used = |letter: char| {
        let start = format!("{letter} ");
        let fx = |t: &Track| p.channel_of_track(t.id).is_some_and(|c| c.role == ChannelRole::Effect);
        p.tracks.iter().any(|t| fx(t) && t.name.starts_with(&start))
    };
    ('A'..='Z')
        .filter(|&letter| !used(letter))
        .map(|letter| format!("{letter} FX"))
        .chain((27..).map(|n| format!("FX {n}")))
        .take(MAX_TRACKS + 32)
        .find(|name| !taken(name))
        .unwrap_or_else(|| "FX".to_string())
}

pub(crate) fn add_return(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let from = match Args::new(params).has("tracks") {
        true => senders(&session.project, params)?,
        false => Vec::new(),
    };
    let p = &mut session.project;
    if p.tracks.len() >= MAX_TRACKS {
        return Err(format!("a project holds at most {MAX_TRACKS} tracks").into());
    }
    let name = match Args::new(params).value("name") {
        None => next_name(p),
        Some(v) => v.as_str().map(str::trim).filter(|n| !n.is_empty()).ok_or("name must be a text, not empty")?.into(),
    };
    let id = TrackId(p.tracks.iter().map(|t| t.id.0).max().unwrap_or(0).checked_add(1).ok_or("too many tracks")?);
    let channel =
        ChannelId(p.channels.iter().map(|c| c.id.0).max().unwrap_or(0).checked_add(1).ok_or("too many channels")?);
    let main = p.channels.iter().find(|c| c.role == ChannelRole::Master).map(|c| c.id);
    p.channels.push(Channel {
        id: channel,
        name: name.clone(),
        role: ChannelRole::Effect,
        volume: 1.0,
        pan: 0.0,
        mute: false,
        solo: false,
        cue: false,
        output: main,
        sends: Vec::new(),
        devices: Vec::new(),
        automation: Vec::new(),
        extensions: Default::default(),
    });
    // After every other track, in the order they were added, until it is moved.
    p.tracks.push(Track {
        folder: false,
        crossfade_assign: Default::default(),
        frozen: false,
        bus: false,
        among_tracks: false,
        id,
        name: name.clone(),
        color: None,
        content: ContentKinds::default(),
        channel: Some(channel),
        parent: None,
        extensions: Default::default(),
        midi_output: Default::default(),
        audio_input: Default::default(),
        midi_input: Default::default(),
    });
    give_sends(p, &from, channel, 10f64.powf(NEW_SEND_DB / 20.0))?;
    Ok(json!({ "track": id.0, "name": name }))
}

pub(crate) fn remove_return(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let (track, channel) = return_at(&session.project, params, "return")?;
    // Every send to it goes with it.
    remove_track(&mut session.project, track, channel);
    Ok(json!({ "removed": track.0 }))
}

pub(crate) fn rename_return(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let name = Args::new(params).raw_str("name").map(str::trim).filter(|n| !n.is_empty());
    let name = name.ok_or("name must be a text, not empty")?.to_string();
    let (track, channel) = return_at(&session.project, params, "return")?;
    let p = &mut session.project;
    if let Some(t) = p.track_mut(track) {
        t.name.clone_from(&name);
    }
    if let Some(c) = p.channel_mut(channel) {
        c.name.clone_from(&name);
    }
    Ok(json!({ "name": name }))
}

/// A channel's sends as `project.tracks` lists them.
pub(crate) fn sends_json(p: &Project, channel: &Channel) -> Vec<Value> {
    channel
        .sends
        .iter()
        .map(|s| {
            let target = p.tracks.iter().find(|t| t.channel == Some(s.target));
            let level =
                (s.level.is_finite() && s.level > 0.0).then(|| (20.0 * s.level.log10() * 100.0).round() / 100.0);
            json!({
                "return": target.map(|t| t.id.0),
                "name": target.map(|t| t.name.clone()),
                "level_db": level,
                "mode": if s.pre_fader { "pre" } else { "post" },
            })
        })
        .collect()
}
