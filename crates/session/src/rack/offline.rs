// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! A project's plug-ins started for an offline render.

use super::*;

/// A project's plug-ins started for an offline render (ADR 0006: offline renders run the same
/// plug-ins through the same engine, without a deadline). Keep it until the render is done:
/// dropping it ends the host processes.
pub struct OfflinePlugins {
    /// For the renderer.
    pub plugins: Plugins,
    controls: Vec<Plugin>,
    /// The audio sources of the ARA documents plug-ins were loaded with (ADR 0033).
    _ara_sources: Vec<(String, suhina_plugins::AudioSource)>,
    /// What the user should hear about: missing plug-ins, ones that could not start or did not
    /// take their state.
    pub notices: Vec<String>,
}

impl OfflinePlugins {
    /// No plug-ins: a render without a catalog passes plug-in devices through.
    pub fn none() -> Self {
        Self { plugins: Plugins::new(), controls: Vec::new(), _ara_sources: Vec::new(), notices: Vec::new() }
    }

    /// Plug-ins running for this render.
    pub fn running(&self) -> usize {
        self.controls.len()
    }

    /// The ids of the host processes the running plug-ins are in, in the order they started:
    /// consecutive plug-ins in one process share a round trip a block (ADR 0006, decision 2).
    pub fn process_ids(&self) -> Vec<u32> {
        self.controls.iter().map(Plugin::process_id).collect()
    }
}

/// One plug-in device started as an offline render starts it ([`start_offline_device`]): its
/// control and audio halves, for a caller that runs its blocks itself (`suhina-cli plugin
/// run-device`). Keep it until the render is done: dropping it ends the host process.
pub struct OfflineDevice {
    pub control: Plugin,
    pub audio: PluginAudio,
    /// Whether the plug-in is an instrument.
    pub instrument: bool,
    /// Whether imported parameter ids match the installed plug-in.
    pub parameter_identity_matches: bool,
    /// The parameter values the project holds for the plug-in, as the events that set them: the
    /// engine sends them to a render's plug-in over its saved state. Empty when a state was given
    /// in place of the saved one, or when the ids are another plug-in's.
    pub set_values: Vec<suhina_plugins::Event>,
    /// The imported lanes' parameters to look for in a plug-in that stands in.
    imported: Vec<super::catalog::ImportedParam>,
    /// Why the plug-in did not take the state the project saved, if it did not; it runs with
    /// its own defaults then.
    pub refused: Option<String>,
    /// The audio sources of the ARA document it was loaded with (ADR 0033).
    _ara_sources: Vec<(String, suhina_plugins::AudioSource)>,
}

/// Starts every plug-in device of `project` that is installed, at `sample_rate`, and waits for
/// each. A plug-in that edits clips is given its track's audio clips from `audio` (ADR 0033).
pub fn start_offline(project: &Project, audio: &AudioPool, env: &PluginEnv, sample_rate: u32) -> OfflinePlugins {
    start_offline_without(project, audio, env, sample_rate, &[])
}

/// [`start_offline`], leaving out the plug-ins on the tracks `without`: frozen ones that play from
/// their files.
pub(crate) fn start_offline_without(
    project: &Project,
    audio: &AudioPool,
    env: &PluginEnv,
    sample_rate: u32,
    without: &[suhina_model::TrackId],
) -> OfflinePlugins {
    let mut offline = OfflinePlugins::none();
    let mut missing = Vec::new();
    // The render's ARA plug-ins share documents as the playing ones do, so it sounds as heard;
    // a key of its own keeps them apart from the playing ones in the same host process.
    let ara_document = next_ara_document();
    let mut analyzing = Vec::new();
    for found in plugin_devices(project) {
        if found.track.is_some_and(|track| without.contains(&track)) {
            continue;
        }
        let Some(device) = device_of(project, &found) else { continue };
        match start_one(project, audio, env, &found, sample_rate, &ara_document, OfflineSetup::default()) {
            Ok(Some(mut started)) => {
                if let Some(why) = started.refused.take() {
                    offline.notices.push(format!("{} did not take its saved settings ({why})", device.name));
                }
                if !started.parameter_identity_matches && !device.automation.is_empty() {
                    offline.notices.push(format!("{}: imported automation is not played because the replacement has a different parameter identity.", device.name));
                }
                // Its stepped parameters' lanes hold their values, as they do while playing.
                let mut list = started.control.params().ok();
                // A stand-in that gave no list is asked once more, as there is no later listing in
                // a render: without one its imported lanes would wait and its stepped lanes and
                // LFO mappings would lack their metadata (#1810).
                if listing_needed_for_render(project, device, !started.imported.is_empty(), list.as_deref()) {
                    list = started.control.params_within(super::LIST_TIMEOUT).ok().or(list);
                }
                if let Some(list) = &list {
                    offline.plugins.set_steps(found.key, super::steps(list));
                    offline.plugins.set_param_info(found.key, super::param_info(list));
                }
                // Its imported lanes of parameters that list does not have are left out (#1810).
                let unmatched = unmatched_parameters(&started.imported, list.as_deref());
                offline.notices.extend(unmatched_notice(&device.name, &unmatched, &device.automation));
                if !unmatched.is_empty() {
                    offline.plugins.set_held(found.key, held_lanes(&unmatched));
                }
                // Its latency with its saved settings, which it may report only after taking them:
                // the render's graph is built once, and does not follow a later change.
                let latency = started.control.settle_latency().unwrap_or_else(|| {
                    offline.notices.push(format!(
                        "{}: its latency could not be confirmed, so the export may start late",
                        device.name
                    ));
                    started.control.latency()
                });
                let info = PluginSlotInfo {
                    instrument: started.instrument,
                    note_instances: started.instrument && matches!(&device.kind, DeviceKind::Faust { .. }),
                    latency,
                };
                let hosted = Hosted::new(started.audio)
                    .with_parameter_identity(started.parameter_identity_matches)
                    .with_instrument_transport(started.instrument, sample_rate);
                offline.plugins.insert(found.key, info, Box::new(hosted));
                if !started._ara_sources.is_empty() {
                    analyzing.push((offline.controls.len(), false));
                }
                offline.controls.push(started.control);
                offline._ara_sources.extend(started._ara_sources);
            }
            Ok(None)
                if device.clip_host
                    && find(&env.catalog, device).is_some_and(|(m, _)| !env.catalog.ara_enabled(&m.plugin.spec())) => {}
            Ok(None) => missing.push(missing_name(device)),
            Err(e) => offline.notices.push(format!("{} could not start: {e}", device.name)),
        }
    }
    if !missing.is_empty() {
        offline.notices.push(format!("not installed, passed through: {}", missing.join(", ")));
    }
    if !analyzing.is_empty() && !wait_for_analysis(&mut offline.controls, &mut analyzing, None) {
        offline.notices.push("ARA analysis was still running when the render started".into());
    }
    offline
}

/// Whether an offline render must ask a plug-in once more for its parameter listing because
/// the first one was missing or empty and the project needs that metadata: imported or project
/// automation lanes (steps and imported matching), or an LFO mapping targeting this device.
pub(super) fn listing_needed_for_render(
    project: &Project,
    device: &Device,
    imported_lanes: bool,
    list: Option<&[suhina_plugins::ParamInfo]>,
) -> bool {
    let empty = list.is_none_or(|list| list.is_empty());
    empty
        && (imported_lanes
            || !device.automation.is_empty()
            || project.modulations.iter().any(|mapping| mapping.target == device.id))
}

/// An offline render can outrun an editor that reads the source in the background.
/// Give all editors one model update (250 ms plus scheduling room) together. Only
/// those reporting progress need a longer wait. Never block live audio or wait forever.
fn wait_for_analysis(
    controls: &mut [Plugin],
    pending: &mut Vec<(usize, bool)>,
    cancel: Option<&std::sync::atomic::AtomicBool>,
) -> bool {
    let start = Instant::now();
    loop {
        let initial = start.elapsed() < Duration::from_millis(400);
        pending.retain_mut(|(index, active)| {
            let Some(control) = controls.get_mut(*index) else { return false };
            if let Some(progress) = control.take_ara_analysis() {
                *active = progress.is_some();
            }
            initial || *active
        });
        if pending.is_empty() {
            return true;
        }
        if cancel.is_some_and(|c| c.load(std::sync::atomic::Ordering::Relaxed))
            || start.elapsed() >= Duration::from_secs(30)
        {
            return false;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Starts the one plug-in device `key` of `project` as [`start_offline`] starts each: the same
/// installed plug-in, saved state, process group and clips (ADR 0033); with `state`, that in
/// place of the state the project saved. `Ok(None)` when no installed plug-in stands for it,
/// or `key` is no plug-in device of `project`.
pub fn start_offline_device(
    project: &Project,
    audio: &AudioPool,
    env: &PluginEnv,
    key: u64,
    sample_rate: u32,
    state: Option<SavedState>,
) -> Result<Option<OfflineDevice>, PluginError> {
    start_single(project, audio, env, key, sample_rate, OfflineSetup { state, ..OfflineSetup::default() })
}

#[derive(Default)]
pub(crate) struct OfflineSetup {
    pub state: Option<SavedState>,
    /// A single ARA stage reads its document and needs only a stereo return.
    pub stage_frames: Option<u32>,
    pub cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
}

pub(crate) fn start_single(
    project: &Project,
    audio: &AudioPool,
    env: &PluginEnv,
    key: u64,
    sample_rate: u32,
    setup: OfflineSetup,
) -> Result<Option<OfflineDevice>, PluginError> {
    let Some(found) = plugin_devices(project).into_iter().find(|d| d.key == key) else { return Ok(None) };
    let cancel = setup.cancel.clone();
    let mut device = start_one(project, audio, env, &found, sample_rate, &next_ara_document(), setup)?;
    if let Some(started) = &mut device
        && !started._ara_sources.is_empty()
        && !wait_for_analysis(std::slice::from_mut(&mut started.control), &mut vec![(0, false)], cancel.as_deref())
    {
        return Err(PluginError::Timeout("ARA analysis"));
    }
    Ok(device)
}

pub(super) fn device_of<'a>(project: &'a Project, found: &suhina_engine::PluginDevice) -> Option<&'a Device> {
    project
        .channels
        .iter()
        .find(|c| c.id == found.channel)
        .and_then(|c| suhina_model::device_at(&c.devices, &found.path))
}

/// The events that set the parameter values of `device`, as many a block as the engine sends.
fn set_values(device: &Device) -> Vec<suhina_plugins::Event> {
    let values = device.params.iter().filter(|p| p.value.is_finite());
    values
        .filter_map(|p| Some((suhina_engine::param_id(&p.id)?, p.value)))
        .enumerate()
        .map(|(n, (id, value))| {
            let block = u32::try_from(n / suhina_engine::MAX_BLOCK_PARAMS).unwrap_or(u32::MAX);
            let frame = block.saturating_mul(suhina_plugins::offline::BLOCK_FRAMES);
            suhina_plugins::Event::param(frame, id, value.clamp(f64::from(f32::MIN), f64::from(f32::MAX)) as f32)
        })
        .collect()
}

/// Starts the plug-in device `found` for an offline render, in the ARA document
/// `ara_document`, with the supplied state or else the state the project saved; `Ok(None)` when it is not
/// installed.
fn start_one(
    project: &Project,
    audio: &AudioPool,
    env: &PluginEnv,
    found: &suhina_engine::PluginDevice,
    sample_rate: u32,
    ara_document: &str,
    setup: OfflineSetup,
) -> Result<Option<OfflineDevice>, PluginError> {
    let Some(device) = device_of(project, found) else { return Ok(None) };
    let (spec, instrument, group, parameter_identity_matches, imported) = match &device.kind {
        // A Faust device has no catalog entry: its source is the spec.
        DeviceKind::Faust { path } => {
            let spec = format!("faust:{path}");
            (spec.clone(), device.instrument, Some(spec), true, Vec::new())
        }
        _ => {
            let Some((matched, instrument)) = find(&env.catalog, device) else { return Ok(None) };
            (
                matched.plugin.spec(),
                instrument,
                env.launch_group(&matched),
                parameter_identity_matches(device, matched.plugin),
                imported_parameters(device, matched.plugin),
            )
        }
    };
    if device.clip_host && !env.catalog.ara_enabled(&spec) {
        return Ok(None);
    }
    let set_values = if setup.state.is_none() && parameter_identity_matches { set_values(device) } else { Vec::new() };
    let state = setup.state.or_else(|| saved_state(device));
    let mut ara_sources = Vec::new();
    // Bound to its clips as the live rack binds it ([`crate::ara::binds_clips`]).
    let ara = found
        .track
        .filter(|_| env.catalog.ara_enabled(&spec) && crate::ara::binds_clips(device, state.as_ref()))
        .and_then(|t| crate::ara::Layout::of(project, audio, t, found.position).document(audio));
    let ara = ara.map(|(mut document, sources)| {
        ara_sources = sources;
        ara_document.clone_into(&mut document.document);
        document
    });
    let launch = Launch {
        host: env.host.clone(),
        plugin: spec,
        channels: if setup.stage_frames.is_some() { 2 } else { 4 },
        max_frames: setup.stage_frames.unwrap_or(MAX_BLOCK_FRAMES as u32),
        sample_rate: f64::from(sample_rate),
        timeout: START_TIMEOUT,
        group,
        ara,
    };
    let rendering_ara = launch.ara.is_some();
    let (control, audio, refused) = start(launch, state, rendering_ara, setup.cancel.is_some())?;
    Ok(Some(OfflineDevice {
        control,
        audio,
        instrument,
        parameter_identity_matches,
        set_values,
        imported,
        refused,
        _ara_sources: ara_sources,
    }))
}
