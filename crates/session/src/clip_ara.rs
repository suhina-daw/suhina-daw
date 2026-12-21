// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! A clip's ARA plug-in (ADR 0033 › 2, #990, amendment: several ARA plug-ins on a track): the
//! channel's clip hosts, one for each ARA plug-in its clips name, leading its chain, which the
//! device lists do not show, and the clips that play through each (`Clip::ara`, by device id).

use serde_json::{Value, json};
use suhina_model::{DeviceId, LaneData, Project, TrackId};

use crate::commands::Args;
use crate::commands::clip_list;
use crate::{CommandError, Session};

/// Puts each channel's clip hosts back at the front of its chain, in the order they had, where
/// the engine runs them, after a device command put another device before one (#990).
pub(crate) fn keep_hosts_first(p: &mut Project) {
    for channel in &mut p.channels {
        let hosts = channel.devices.iter().filter(|d| d.clip_host).count();
        if channel.devices.iter().take(hosts).all(|d| d.clip_host) {
            continue;
        }
        let (mut first, rest): (Vec<_>, Vec<_>) =
            std::mem::take(&mut channel.devices).into_iter().partition(|d| d.clip_host);
        first.extend(rest);
        channel.devices = first;
    }
}

/// A legacy `ara: true` belongs to the first host before the edit. Preserve the flag while
/// that host stays first. If it moves or disappears, pin its id before dropping lost hosts.
pub(crate) fn keep_legacy_owners(before: &Project, project: &mut Project) {
    for lane in &mut project.arrangement.lanes {
        let Some(track) = lane.track else { continue };
        if !lane.clips.iter().any(|clip| clip.ara == Some(DeviceId::NONE)) {
            continue;
        }
        let old = before.channel_of_track(track).and_then(|c| c.devices.iter().find(|d| d.clip_host)).map(|d| d.id);
        let channel = project.tracks.iter().find(|t| t.id == track).and_then(|t| t.channel);
        let first = project
            .channels
            .iter()
            .find(|c| Some(c.id) == channel)
            .and_then(|c| c.devices.iter().find(|d| d.clip_host))
            .map(|d| d.id);
        if first != old {
            for clip in &mut lane.clips {
                if clip.ara == Some(DeviceId::NONE) {
                    clip.ara = old;
                }
            }
        }
    }
}

/// Takes the ARA plug-in off each arrangement clip of `tracks` that names no clip host of its
/// track: its device was removed, or is no clip host now. It plays as it is.
pub(crate) fn drop_lost_hosts(p: &mut Project, tracks: &[TrackId]) {
    let lost: Vec<(TrackId, suhina_model::ClipId)> = p
        .arrangement
        .lanes
        .iter()
        .filter_map(|l| Some((l.track?, l)))
        .filter(|(t, _)| tracks.contains(t))
        .flat_map(|(t, l)| l.clips.iter().map(move |c| (t, c)))
        .filter(|(t, c)| c.ara.is_some() && p.clip_host_of(*t, c).is_none())
        .map(|(t, c)| (t, c.id))
        .collect();
    for lane in &mut p.arrangement.lanes {
        let Some(track) = lane.track else { continue };
        for clip in &mut lane.clips {
            if lost.contains(&(track, clip.id)) {
                clip.ara = None;
            }
        }
    }
}

/// Takes the clip-host mark off each channel device whose plug-in does not edit clips: the
/// catalog finds the plug-in, does not list it as an ARA one, and no host found it to support ARA
/// since. An earlier build took the plug-ins of a shell module for ARA ones (#1673) and made them
/// clip hosts, pinned first in their chains (before the instrument) and left out of the device
/// lists. A clip host `clip.setAra` made of a plug-in nothing has said supports ARA yet keeps its
/// mark until a host answers for it (`Rack::awaits_ara`). The clips that named a device that lost
/// its mark no longer name one, so they play as they are. A device whose plug-in is not installed
/// keeps its mark. Runs before each device edit, in its undo step. Returns whether anything
/// changed.
pub(crate) fn drop_false_hosts(session: &mut Session) -> bool {
    let Some(env) = session.plugins.env() else { return false };
    let mut false_hosts: Vec<(usize, usize)> = Vec::new();
    for (channel_at, channel) in session.project.channels.iter().enumerate() {
        for (at, device) in channel.devices.iter().enumerate().filter(|(_, d)| d.clip_host) {
            let Some((found, _)) = crate::plugins::device_plugin(&env.catalog, device) else { continue };
            let spec = found.plugin.spec();
            if env.catalog.ara_enabled(&spec)
                && !found.plugin.ara
                && !session.plugins.found_to_edit_clips(&spec)
                && !session.plugins.awaits_ara(&spec)
            {
                false_hosts.push((channel_at, at));
            }
        }
    }
    if false_hosts.is_empty() {
        return false;
    }
    let mut channels = Vec::new();
    for &(channel_at, at) in &false_hosts {
        if let Some(channel) = session.project.channels.get_mut(channel_at) {
            channels.push(channel.id);
            if let Some(device) = channel.devices.get_mut(at) {
                device.clip_host = false;
            }
        }
    }
    let tracks: Vec<TrackId> = session
        .project
        .tracks
        .iter()
        .filter(|t| t.channel.is_some_and(|c| channels.contains(&c)))
        .map(|t| t.id)
        .collect();
    drop_lost_hosts(&mut session.project, &tracks);
    true
}

/// Whether the clip plays audio on `track`.
pub(crate) fn plays_audio(p: &Project, track: TrackId, content: suhina_model::ContentId) -> bool {
    p.content(content).is_some_and(|c| {
        c.lanes.iter().any(|l| matches!(l.data, LaneData::Audio(_)) && (l.target.is_none() || l.target == Some(track)))
    })
}

/// Makes the ARA plug-in that is `track`'s first device its clip host, its audio clips playing
/// through it, as a track-wide ARA device did before clips named their own (#990). Does nothing
/// when it is a clip host already. Returns whether it changed anything.
#[cfg(test)]
pub(crate) fn make_host(p: &mut Project, track: TrackId) -> bool {
    let Some(first) = p.channel_of_track_mut(track).and_then(|c| c.devices.first_mut()) else { return false };
    if first.clip_host {
        return false;
    }
    first.clip_host = true;
    let host = first.id;
    let audio: Vec<suhina_model::ContentId> = p
        .arrangement
        .lanes
        .iter()
        .filter(|l| l.track == Some(track))
        .flat_map(|l| &l.clips)
        .map(|c| c.content)
        .filter(|&c| plays_audio(p, track, c))
        .collect();
    // Clips that name it already (moved here with their edits) keep it alone; otherwise every
    // audio clip of the track, as the plug-in edited the whole track before.
    let any =
        p.arrangement.lanes.iter().filter(|l| l.track == Some(track)).flat_map(|l| &l.clips).any(|c| c.ara.is_some());
    if !any {
        for clip in p.arrangement.lanes.iter_mut().filter(|l| l.track == Some(track)).flat_map(|l| l.clips.iter_mut()) {
            if audio.contains(&clip.content) {
                clip.ara = Some(host);
            }
        }
    }
    true
}

/// The index in `track`'s chain of an archive-bound ARA device from before clips named their
/// hosts, when the track has no explicit clip host yet. Its saved state carries the archive and
/// it was not switched to an insert.
pub(crate) fn legacy_host(session: &Session, track: TrackId) -> Option<usize> {
    let p = &session.project;
    if !p.clip_hosts(track).is_empty() {
        return None;
    }
    session.ara_device(track).or_else(|| {
        p.channel_of_track(track)?.devices.iter().position(|device| {
            crate::devices::is_plugin(&device.kind)
                && !device.clip_host
                && !device.is_ara_insert()
                && device.state.as_deref().is_some_and(suhina_plugins::protocol::carries_ara_archive)
        })
    })
}

/// Makes the archive-bound device at `at` in `track`'s chain its clip host before an explicit
/// host is added, naming every audio clip it edited to it: the clips keep their edits while a
/// different editor is chosen for one of them. Returns the promoted device's id.
pub(crate) fn adopt_legacy_host(session: &mut Session, track: TrackId) -> Option<DeviceId> {
    let at = legacy_host(session, track)?;
    let host = {
        let device = session.project.channel_of_track_mut(track)?.devices.get_mut(at)?;
        if device.clip_host {
            return None;
        }
        device.clip_host = true;
        device.id
    };
    let audio: Vec<suhina_model::ContentId> = session
        .project
        .arrangement
        .lanes
        .iter()
        .filter(|l| l.track == Some(track))
        .flat_map(|l| &l.clips)
        .map(|c| c.content)
        .filter(|&c| plays_audio(&session.project, track, c))
        .collect();
    for clip in
        session.project.arrangement.lanes.iter_mut().filter(|l| l.track == Some(track)).flat_map(|l| l.clips.iter_mut())
    {
        if audio.contains(&clip.content) {
            clip.ara = Some(host);
        }
    }
    keep_hosts_first(&mut session.project);
    Some(host)
}

/// `clip.setAra {clips, on, plugin?}`: the clips play through an ARA plug-in on their track, or no
/// longer do (ADR 0033 › 2, amendment: several ARA plug-ins on a track). With `plugin`, its clip
/// host on the track, added after the track's other clip hosts when it has none; without, the
/// track's first clip host, or the installed one (Melodyne first) added as one. A track whose
/// ARA plug-in edited all its clips before makes it its clip host. Only audio clips on the
/// arrangement take one; each clip names the host by its device id.
pub(crate) fn set_ara(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let on = Args::new(params).bool("on")?;
    let clips = clip_list(&session.project, params)?;
    let mut tracks: Vec<TrackId> = Vec::new();
    for &(track, _) in &clips {
        if !tracks.contains(&track) {
            tracks.push(track);
        }
    }
    for &(track, index) in &clips {
        let content = session
            .project
            .arrangement
            .lanes
            .iter()
            .find(|l| l.track == Some(track))
            .and_then(|l| l.clips.get(index))
            .map(|c| c.content)
            .ok_or("the clip is missing")?;
        if !plays_audio(&session.project, track, content) {
            return Err("only an audio clip plays through an ARA plug-in".into());
        }
    }
    let wanted = Args::new(params).raw_str("plugin").map(str::to_string);
    if let Some(render) = session.pending_ara_render.take() {
        render.install(session, &clips, wanted.as_deref())?;
        if wanted.is_none() {
            return Ok(json!({"clips":1,"on":true}));
        }
    }
    let mut hosts: Vec<(TrackId, DeviceId)> = Vec::new();
    if on {
        for &track in &tracks {
            let host = host_for(session, track, wanted.as_deref())?;
            hosts.push((track, host));
        }
    }
    for &(track, index) in &clips {
        let host = hosts.iter().find(|(t, _)| *t == track).map(|&(_, host)| host);
        if let Some(clip) = session
            .project
            .arrangement
            .lanes
            .iter_mut()
            .find(|l| l.track == Some(track))
            .and_then(|l| l.clips.get_mut(index))
        {
            if host.is_some_and(|id| clip.audio.ara_stages.iter().any(|s| s.host == id)) {
                return Err("The editor already has a stage on this clip".into());
            }
            if !on && clip.ara.is_none() {
                clip.audio.ara_stages.clear();
            }
            clip.ara = host;
        }
    }
    Ok(json!({ "clips": clips.len(), "on": on }))
}

/// The device id of the clip host on `track` that clips set to play through `wanted` (or, without
/// it, through the track's ARA plug-in) name, adding it when the track has none (`clip.setAra`).
fn host_for(session: &mut Session, track: TrackId, wanted: Option<&str>) -> Result<DeviceId, CommandError> {
    let kind = match wanted {
        Some(plugin) => Some(plugin_kind(session, plugin)?),
        None => None,
    };
    // An archive-bound ARA device from before clip hosts keeps all its clips while the first
    // explicit host is chosen: name them to it first, so a different plug-in picked for one clip
    // does not take the others out of its document.
    if legacy_host(session, track).is_some() {
        adopt_legacy_host(session, track);
    }
    let hosts = session.project.clip_hosts(track);
    let chain = session.project.channel_of_track(track).map(|c| c.devices.clone()).unwrap_or_default();
    let found = hosts.iter().copied().find(|&at| match &kind {
        Some(kind) => chain.get(at).is_some_and(|d| d.kind == *kind),
        None => chain.get(at).is_some_and(|device| {
            session
                .plugins
                .env()
                .and_then(|env| {
                    crate::plugins::device_plugin(&env.catalog, device)
                        .map(|(found, _)| env.catalog.ara_enabled(&found.plugin.spec()))
                })
                .unwrap_or(true)
        }),
    });
    let at = match found {
        Some(at) => at,
        None => {
            let plugin = match wanted {
                Some(plugin) => plugin.to_string(),
                None => session
                    .ara_plugin()
                    .map(|(_, spec)| spec)
                    .ok_or("no plug-in that edits clips (such as Melodyne) is installed; plugin.scan looks for it")?,
            };
            let added =
                crate::devices::add_plugin(session, &json!({ "track": track.0, "plugin": plugin, "clip_host": true }))?;
            if added["clip_host"] != json!(true) {
                return Err(format!("{plugin} does not edit clips over ARA").into());
            }
            added["device"].as_u64().and_then(|n| usize::try_from(n).ok()).ok_or("the clip host was not added")?
        }
    };
    // The host has an id now, so the clips can name it.
    session.project.assign_ids()?;
    session
        .project
        .channel_of_track(track)
        .and_then(|c| c.devices.get(at))
        .map(|d| d.id)
        .filter(|id| id.is_some())
        .ok_or_else(|| "the clip host has no id".into())
}

/// The device kind of the installed plug-in `plugin` (a name, id or spec, as `device.addPlugin`
/// takes it).
fn plugin_kind(session: &Session, plugin: &str) -> Result<suhina_model::DeviceKind, CommandError> {
    let env = session.plugins.env().ok_or("no plug-in catalog is open; plugin.scan looks for installed ones")?;
    let found = env
        .catalog
        .find(plugin)
        .or_else(|| env.catalog.plugins().find(|p| p.spec() == plugin))
        .ok_or_else(|| format!("no plug-in {plugin:?} in the catalog; plugin.list lists them"))?;
    if !env.catalog.ara_enabled(&found.spec()) {
        return Err("ARA is disabled for this plug-in".into());
    }
    Ok(crate::rack::device_kind(found))
}

/// Copy, paste and move can also introduce a second instance. Allow existing
/// projects to be edited while refusing new duplicates on the same channel.
pub(crate) fn check_unique_hosts(before: &Project, project: &Project) -> Result<(), CommandError> {
    for channel in &project.channels {
        for (i, host) in channel.devices.iter().enumerate().filter(|(_, d)| d.clip_host) {
            let count = |devices: &[suhina_model::Device]| {
                devices.iter().filter(|d| d.clip_host && d.kind == host.kind).count()
            };
            let earlier = count(&channel.devices[..i]);
            if earlier > 0
                && earlier >= before.channels.iter().find(|c| c.id == channel.id).map_or(0, |c| count(&c.devices))
            {
                return Err(format!("{} already edits clips on this track", host.name).into());
            }
        }
    }
    Ok(())
}
