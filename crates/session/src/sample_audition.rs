// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Temporary sample replacement on a drum kit pad (#1900): previews candidates through the
//! pad's whole chain, keeps the original pad sound for cancel, and commits once on accept.
//! The audition itself is not an undo step; accepting pushes one undo step from the original
//! sound to the chosen candidate, and cancel restores the original without leaving one.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::{Value, json};
use suhina_model::{Branch, Device, DeviceId, DeviceKind, DeviceParam, TrackId};

use crate::commands::{Args, track_or_main_id};
use crate::{CommandError, Session};

static NEXT_TOKEN: AtomicU64 = AtomicU64::new(1);

/// The active replacement session as a frontend reads it: the target and its token.
#[derive(Debug, Clone, PartialEq)]
pub struct SampleReplacement {
    pub track: TrackId,
    pub kit: DeviceId,
    pub pad: usize,
    pub token: u64,
    pub path: Option<PathBuf>,
}

/// A replacement session on one pad: its original branch and the candidate previewed now.
#[derive(Debug, Clone)]
pub(crate) struct SampleAudition {
    pub(crate) track: TrackId,
    pub(crate) kit: DeviceId,
    pub(crate) pad: usize,
    pub(crate) token: u64,
    pub(crate) original: Branch,
    pub(crate) current: Branch,
    pub(crate) path: Option<PathBuf>,
}

impl Session {
    /// The active temporary sample replacement (#1900), if any.
    pub fn sample_replacement(&self) -> Option<SampleReplacement> {
        self.sample_audition.as_ref().map(|a| SampleReplacement {
            track: a.track,
            kit: a.kit,
            pad: a.pad,
            token: a.token,
            path: a.path.clone(),
        })
    }
}

/// The group and branch a `pad.*` command names, with the device path of the kit.
fn target_path(session: &Session, params: &Value) -> Result<(TrackId, DeviceId, Vec<usize>, usize), CommandError> {
    let track = track_or_main_id(&session.project, params)?;
    let channel = session.project.channel_of_track(track).ok_or("the track has no mixer channel")?;
    let path = crate::device_groups::device_path(&channel.devices, params, "device")?;
    let kit = suhina_model::device_at(&channel.devices, &path).ok_or("the device is missing")?;
    if !kit.as_group().is_some_and(|g| g.drum_kit) {
        return Err("the device is not a drum kit".into());
    }
    let pad = Args::new(params).index("pad", "from 0, as in track.devices")?;
    if pad >= suhina_model::MAX_DRUM_PADS {
        return Err(format!("the drum kit has no pad {pad}").into());
    }
    Ok((track, kit.id, path, pad))
}

/// Finds a kit by its id on its track, returning its path.
pub(crate) fn find_kit(project: &suhina_model::Project, track: TrackId, kit: DeviceId) -> Option<Vec<usize>> {
    let channel = project.channel_of_track(track)?;
    suhina_model::walk_devices(&channel.devices)
        .into_iter()
        .find(|(_, d)| d.id == kit && d.id.is_some())
        .map(|(path, _)| path)
}

fn target_branch<'a>(project: &'a suhina_model::Project, audition: &SampleAudition) -> Option<&'a Branch> {
    let path = find_kit(project, audition.track, audition.kit)?;
    let channel = project.channel_of_track(audition.track)?;
    let device = suhina_model::device_at(&channel.devices, &path)?;
    device.as_group()?.branches.get(audition.pad)
}

fn set_branch(session: &mut Session, audition: &SampleAudition, branch: Branch) -> Result<(), CommandError> {
    let path = find_kit(&session.project, audition.track, audition.kit).ok_or("the drum kit is missing")?;
    let channel = session.project.channel_of_track_mut(audition.track).ok_or("the track has no mixer channel")?;
    let device = suhina_model::device_at_mut(&mut channel.devices, &path).ok_or("the drum kit is missing")?;
    let group = device.as_group_mut().ok_or("the drum kit is missing")?;
    let slot = group.branches.get_mut(audition.pad).ok_or("the pad is missing")?;
    *slot = branch;
    Ok(())
}

fn target_is_original(session: &Session, audition: &SampleAudition) -> bool {
    target_branch(&session.project, audition).is_some_and(|branch| branch == &audition.original)
}

impl SampleAudition {
    /// The branch the playing engine should hear for this audition, when a candidate is
    /// previewed and the project still holds the original branch on the pad.
    pub(crate) fn heard_branch(&self, project: &suhina_model::Project) -> Option<Branch> {
        self.path.as_ref()?;
        target_branch(project, self).filter(|branch| *branch == &self.original).map(|_| self.current.clone())
    }
}

/// `pad.beginSampleReplace {track, device, pad}`: enters a temporary replacement session on a
/// pad whose instrument after any leading MIDI effects is a Sampler, or an empty pad. Returns the token and the current sample of
/// the target.
pub(crate) fn begin(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let (track, kit, path, pad) = target_path(session, params)?;
    if !kit.is_some() {
        return Err("the drum kit has no device id yet".into());
    }
    crate::freeze_lock::refuse(&session.project, track, "devices")?;
    // Starting a new replacement mode leaves the earlier one as it was: restore its original
    // pad without adding an undo step.
    if session.sample_audition.is_some() {
        cancel(session, &Value::Null)?;
    }
    let channel = session.project.channel_of_track(track).ok_or("the track has no mixer channel")?;
    let device = suhina_model::device_at(&channel.devices, &path).ok_or("the device is missing")?;
    let branch = device.as_group().and_then(|g| g.branches.get(pad)).ok_or("the pad is missing")?.clone();
    let slot = crate::device_groups::pad_instrument_index(&branch);
    match branch.devices.get(slot) {
        None => {}
        Some(d) if matches!(&d.kind, DeviceKind::Builtin(id) if id == "sampler") => {}
        Some(_) => return Err("sample replacement needs a pad whose instrument is a Sampler, or an empty pad".into()),
    }
    let token = NEXT_TOKEN.fetch_add(1, Ordering::Relaxed).max(1);
    let sample = branch.devices.get(slot).and_then(Device::sample_file).map(str::to_owned);
    let current = branch.clone();
    session.sample_audition = Some(SampleAudition { track, kit, pad, token, original: branch, current, path: None });
    Ok(json!({ "token": token, "track": track.0, "pad": pad, "sample": sample, "path": Value::Null }))
}

/// `pad.previewSample {track, device, pad, path, token?}`: loads `path` on the pad's Sampler
/// temporarily, through the same chain, without an undo step. `token` guards against a stale
/// decode after the audition moved on.
pub(crate) fn preview(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let path_arg = Args::new(params).raw_str("path").ok_or("path must be an audio file")?;
    let path = crate::files::absolute(std::path::Path::new(path_arg));
    let token = match Args::new(params).value("token") {
        None | Some(Value::Null) => None,
        Some(v) => Some(v.as_u64().ok_or("token must be a whole number from pad.beginSampleReplace")?),
    };
    let target = target_path(session, params)?;
    crate::freeze_lock::refuse(&session.project, target.0, "devices")?;
    // Check the active audition and target before decoding, so an unreadable file or a removed
    // target changes neither the project nor the sound.
    let (audition_token, audition_track, audition_kit, audition_pad) = {
        let Some(a) = session.sample_audition.as_ref() else {
            return Err("no sample replacement is active".into());
        };
        if let Some(token) = token
            && token != a.token
        {
            return Err("the sample preview is stale: a newer replacement is active".into());
        }
        if (a.track, a.kit, a.pad) != (target.0, target.1, target.3) {
            return Err("the sample replacement targets another pad".into());
        }
        if !target_is_original(session, a) {
            let audible = a.path.is_some();
            session.sample_audition = None;
            if audible {
                session.update_player(None)?;
            }
            return Err("the pad changed while the sample was being prepared; nothing was replaced".into());
        }
        (a.token, a.track, a.kit, a.pad)
    };
    {
        let channel = session.project.channel_of_track(target.0).ok_or("the track has no mixer channel")?;
        let branch =
            target_branch(&session.project, session.sample_audition.as_ref().ok_or("no sample replacement is active")?)
                .ok_or("the pad is missing")?;
        crate::device_groups::refuse_mapped_pad_sample(&channel.devices, &target.2, target.3, branch)?;
    }
    let audio = crate::devices::decoded_sample(session, &path)?;
    let fallback = session.player().map_or(session.project().transport.tempo_bpm, |p| p.monitor().tempo_bpm());
    let Some(mut audition) = session.sample_audition.clone() else {
        return Err("no sample replacement is active".into());
    };
    if audition.token != audition_token
        || (audition.track, audition.kit, audition.pad) != (audition_track, audition_kit, audition_pad)
    {
        return Err("the sample preview is stale: the replacement changed while the file decoded".into());
    }
    if !target_is_original(session, &audition) {
        let audible = audition.path.is_some();
        session.sample_audition = None;
        if audible {
            session.update_player(None)?;
        }
        return Err("the pad changed while the sample was being prepared; nothing was replaced".into());
    }
    let mut branch = audition.original.clone();
    let slot = crate::device_groups::pad_instrument_index(&branch);
    match branch.devices.get(slot) {
        None => {
            let mut sampler = Device::new("Sampler", DeviceKind::Builtin("sampler".into()));
            sampler.params =
                vec![DeviceParam::new("root", f64::from(branch.key_low)), DeviceParam::new("playback", 1.0)];
            branch.devices.insert(slot, sampler);
        }
        Some(first) if matches!(&first.kind, DeviceKind::Builtin(id) if id == "sampler") => {}
        Some(_) => return Err("sample replacement needs a pad whose instrument is a Sampler, or an empty pad".into()),
    }
    let device = branch.devices.get_mut(slot).ok_or("the pad has no device")?;
    let bpm = crate::devices::load_sampler_sample(device, &path, &audio, fallback);
    // The preview lives beside the project, not in it: it is heard through the engine overlay
    // and saved or undone only when accepted.
    audition.current = branch;
    audition.path = Some(path.clone());
    session.sample_audition = Some(audition);
    session.update_player(None)?;
    let audition = session.sample_audition.as_ref().map(|audition| {
        let branch = &audition.current;
        let midi = 100u8.max(branch.velocity_low).min(branch.velocity_high);
        (audition.track, branch.key_low, midi)
    });
    if let Some((track, key, midi)) = audition {
        let _ = crate::preview::audition_note(session, track, key, midi, 0.5);
    }
    Ok(json!({
        "path": path.display().to_string(),
        "frames": audio.frames(),
        "source_bpm": bpm,
        "token": audition_token,
    }))
}

/// `pad.acceptSampleReplace {track, device, pad, token?}`: commits the previewed sample as one
/// undoable change; the chain, effects, note, choke and sibling pads stay as they are.
pub(crate) fn accept(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let target = target_path(session, params)?;
    crate::freeze_lock::refuse(&session.project, target.0, "devices")?;
    if let Some(token) = Args::new(params).value("token").filter(|v| !v.is_null()) {
        let token = token.as_u64().ok_or("token must be a whole number from pad.beginSampleReplace")?;
        if session.sample_audition.as_ref().is_some_and(|a| a.token != token) {
            return Err("the sample preview is stale: a newer replacement is active".into());
        }
    }
    let audition = session.sample_audition.clone().ok_or("no sample replacement is active")?;
    if (audition.track, audition.kit, audition.pad) != (target.0, target.1, target.3) {
        return Err("the sample replacement targets another pad".into());
    }
    if !target_is_original(session, &audition) {
        let audible = audition.path.is_some();
        session.sample_audition = None;
        if audible {
            session.update_player(None)?;
        }
        return Err("the pad changed while the sample was being auditioned; nothing was accepted".into());
    }
    let Some(path) = audition.path.clone() else {
        return Err("no sample has been previewed yet".into());
    };
    {
        let channel = session.project.channel_of_track(target.0).ok_or("the track has no mixer channel")?;
        let branch = target_branch(&session.project, &audition).ok_or("the pad is missing")?;
        crate::device_groups::refuse_mapped_pad_sample(&channel.devices, &target.2, target.3, branch)?;
    }
    // The project never held the preview; accepting puts the candidate branch in as one undo
    // step from the original project.
    let before = session.project.clone();
    set_branch(session, &audition, audition.current.clone())?;
    if let Err(errors) = session.project.validate() {
        session.project = before;
        return Err(CommandError::new(format!("pad.acceptSampleReplace would leave an invalid project: {errors:?}")));
    }
    if let Err(error) = session.project.assign_ids() {
        session.project = before;
        return Err(error.into());
    }
    if let Err(error) = crate::freeze_lock::check("pad.acceptSampleReplace", &before, &session.project) {
        session.project = before;
        return Err(error);
    }
    session.sample_audition = None;
    session.push_undo(before);
    session.history.changes = session.history.changes.wrapping_add(1);
    session.update_player(None)?;
    Ok(json!({ "accepted": true, "path": path.display().to_string(), "pad": audition.pad }))
}

/// `pad.cancelSampleReplace {track, device, pad, token?}`: restores the pad's original sound
/// without an undo entry.
pub(crate) fn cancel(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let Some(audition) = session.sample_audition.clone() else {
        return Ok(json!({ "cancelled": false }));
    };
    if !params.is_null() {
        if let Some(token) = Args::new(params).value("token").filter(|v| !v.is_null()) {
            let token = token.as_u64().ok_or("token must be a whole number from pad.beginSampleReplace")?;
            if token != audition.token {
                return Err("the sample preview is stale: a newer replacement is active".into());
            }
        }
        // A call naming no track, device or pad cancels whichever replacement is active (or
        // checks only the token); a call that names a target must name the active one's target.
        let names_target = ["track", "device", "pad"].iter().any(|key| params.get(*key).is_some_and(|v| !v.is_null()));
        if names_target {
            let target = target_path(session, params)?;
            if (audition.track, audition.kit, audition.pad) != (target.0, target.1, target.3) {
                return Err("the sample replacement targets another pad".into());
            }
        }
    }
    session.sample_audition = None;
    // The project never held the preview; cancelling just stops the engine hearing it. A
    // target removed or edited elsewhere is not resurrected or overwritten.
    let restored = target_is_original(session, &audition);
    if audition.path.is_some() {
        session.update_player(None)?;
    }
    Ok(json!({ "cancelled": true, "restored": restored, "path": Value::Null }))
}

/// `pad.sampleReplaceState`: the active temporary replacement, if any.
pub(crate) fn state(session: &mut Session, _: &Value) -> Result<Value, CommandError> {
    Ok(match &session.sample_audition {
        Some(a) => json!({
            "active": true,
            "track": a.track.0,
            "device": { "id": a.kit.0 },
            "pad": a.pad,
            "token": a.token,
            "path": a.path.as_ref().map(|p| p.display().to_string()),
            "sample": a.current.devices.get(crate::device_groups::pad_instrument_index(&a.current)).and_then(Device::sample_file),
        }),
        None => json!({ "active": false }),
    })
}
