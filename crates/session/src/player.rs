// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! [`Player`]: the running engine a session plays through, and [`OutputHandle`], what keeps
//! its audio output open.

use suhina_engine::{Controller, LauncherMonitor, Plugins};
use suhina_model::Project;

use crate::{CommandError, LiveOutput, OutputInfo, ParamEdit};

/// What keeps a player's audio output open (a stream, the thread that owns it): closed when it is
/// dropped, or by [`OutputHandle::close`] when the output layer opens another output and wants the
/// running plug-ins back.
/// Device output shutdown is bounded: if it does not finish in time, the output
/// layer refuses another open until the previous audio thread has ended.
pub trait OutputHandle: Send {
    /// Whether the output supports retaining complete project engines.
    fn can_exchange_renderer(&self) -> bool {
        false
    }
    /// Exchanges the project engine without closing the device. The returned
    /// engine belongs to the previous project and may be retained until resumed.
    fn exchange_renderer(
        &mut self,
        _next: Box<suhina_engine::Renderer>,
    ) -> Result<Box<suhina_engine::Renderer>, String> {
        Err("this audio output cannot retain its device across projects".into())
    }

    /// Closes the output and gives back its sample rate and the plug-ins it ran, when they come
    /// back in time.
    fn close(self: Box<Self>) -> Option<(u32, Plugins)>;
}

/// A running audio engine that plays the session's project: transport and launcher commands
/// go to it. Whatever keeps the audio output open (a stream, a thread) is held in `keep_alive`
/// and closed when the player is dropped, or handed back with [`Player::into_parts`].
pub struct Player {
    controller: Controller,
    keep_alive: Option<Box<dyn OutputHandle>>,
    output: Option<std::sync::Arc<dyn LiveOutput>>,
    /// The launch quantisation last sent, which a new output is given again.
    quantization: Option<suhina_engine::Quantization>,
    parked: Option<Box<suhina_engine::Renderer>>,
    resetting: Option<std::sync::mpsc::Receiver<Result<Box<suhina_engine::Renderer>, String>>>,
    live_input: Option<suhina_engine::LiveSender>,
    /// A temporary route. A normal playback graph update restores the project mix.
    pub(crate) ara_preview: Option<(suhina_model::TrackId, suhina_model::ClipId, usize)>,
}

/// `controller`, with the follow actions' random numbers seeded from the clock, so each
/// playback picks its own (offline renders keep the engine's fixed seed).
fn seeded(mut controller: Controller) -> Controller {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    // A full queue means the engine is not running yet; it then keeps its fixed seed.
    let _ = controller.send(suhina_engine::LaunchCommand::SeedRandom(nanos as u64));
    controller
}

impl Player {
    pub fn new(controller: Controller, keep_alive: Option<Box<dyn OutputHandle>>) -> Self {
        Self {
            controller: seeded(controller),
            keep_alive,
            output: None,
            quantization: None,
            parked: None,
            resetting: None,
            live_input: None,
            ara_preview: None,
        }
    }

    /// A player whose output reports what it runs with (`audio.info`).
    pub fn with_output(
        controller: Controller,
        keep_alive: Option<Box<dyn OutputHandle>>,
        output: std::sync::Arc<dyn LiveOutput>,
    ) -> Self {
        Self {
            controller: seeded(controller),
            keep_alive,
            output: Some(output),
            quantization: None,
            parked: None,
            resetting: None,
            live_input: None,
            ara_preview: None,
        }
    }

    pub(crate) fn can_park(&self) -> bool {
        self.keep_alive.as_ref().is_some_and(|owner| owner.can_exchange_renderer())
    }

    pub(crate) fn prepare(
        project: &Project,
        audio: &suhina_engine::AudioPool,
        assets: &suhina_engine::DeviceAssets,
        rate: u32,
    ) -> Result<Self, String> {
        Self::prepare_with_plugins(project, audio, assets, rate, Plugins::new())
    }

    fn prepare_with_plugins(
        project: &Project,
        audio: &suhina_engine::AudioPool,
        assets: &suhina_engine::DeviceAssets,
        rate: u32,
        plugins: Plugins,
    ) -> Result<Self, String> {
        let mut renderer = Box::new(
            suhina_engine::Renderer::build(
                project,
                suhina_engine::RenderInputs::from_audio(audio, crate::devices())
                    .with_assets(assets)
                    .with_plugins(plugins),
                rate,
                suhina_engine::RenderOptions::STOPPED,
            )
            .map_err(|e| e.to_string())?,
        );
        let mut controller = renderer.controller();
        controller.run_stretch_worker(&mut renderer).map_err(|e| e.to_string())?;
        let mut player = Self::new(controller, None);
        player.parked = Some(renderer);
        Ok(player)
    }

    pub(crate) fn reconfigure_suspended(
        mut self,
        project: &Project,
        audio: &suhina_engine::AudioPool,
        assets: &suhina_engine::DeviceAssets,
        rate: u32,
    ) -> Result<Self, String> {
        self.settle_suspended();
        let renderer = self.parked.take().ok_or("the project has no retained renderer")?;
        let mut plugins = renderer.into_plugins();
        // The renderer carries what it was built with; a lane held back, a parameter shape or a
        // stepped parameter changed since then is in the controller, which hands the newest to
        // the graph built from these (#1810).
        self.controller.carry_over(&mut plugins);
        plugins.reconfigure(rate, std::time::Duration::from_secs(10)).map_err(|e| e.to_string())?;
        Self::prepare_with_plugins(project, audio, assets, rate, plugins)
    }

    /// Leaves a silent engine on the device, retaining this project's engine.
    pub(crate) fn park(&mut self) -> Result<Self, String> {
        let mut silent = Box::new(
            suhina_engine::Renderer::stopped(
                &Project::default(),
                &suhina_engine::AudioPool::new(),
                self.sample_rate(),
                crate::devices(),
            )
            .map_err(|e| e.to_string())?,
        );
        let controller = silent.controller();
        let owner = self.keep_alive.as_mut().ok_or("the player has no device owner")?;
        let mut previous = owner.exchange_renderer(silent)?;
        previous.settle_suspended(&mut self.controller);
        if previous.has_retained_plugins() {
            let (send, receive) = std::sync::mpsc::channel();
            std::thread::Builder::new()
                .name("suhina-project-audio-reset".into())
                .spawn(move || {
                    let started = std::time::Instant::now();
                    let result = previous
                        .reset_suspended_plugins(std::time::Duration::from_secs(10))
                        .map(|()| previous)
                        .map_err(|e| e.to_string());
                    suhina_plugins::trace!(
                        "project audio preparation: {} in {:.1} ms",
                        if result.is_ok() { "ready" } else { "failed" },
                        started.elapsed().as_secs_f64() * 1000.0
                    );
                    if send.send(result).is_ok() {
                        suhina_plugins::wake();
                    }
                })
                .map_err(|e| e.to_string())?;
            self.resetting = Some(receive);
        } else {
            self.parked = Some(previous);
        }
        Ok(Self {
            controller,
            keep_alive: self.keep_alive.take(),
            output: self.output.take(),
            quantization: None,
            parked: None,
            resetting: None,
            live_input: None,
            ara_preview: None,
        })
    }

    /// Whether the sandbox preparation worker has a reply still to collect.
    pub(crate) fn reset_pending(&self) -> bool {
        self.resetting.is_some()
    }

    /// Takes the worker's reply without waiting.
    pub(crate) fn reset_ready(&mut self) -> Result<bool, String> {
        let Some(receive) = &self.resetting else { return Ok(true) };
        let result = match receive.try_recv() {
            Ok(result) => result,
            Err(std::sync::mpsc::TryRecvError::Empty) => return Ok(false),
            Err(std::sync::mpsc::TryRecvError::Disconnected) => Err("the project audio reset worker failed".into()),
        };
        self.resetting = None;
        self.parked = Some(result?);
        Ok(true)
    }

    /// Returns this project's retained engine to the continuously open device.
    pub(crate) fn resume(&mut self, idle: &mut Self, cue_gain: f32) -> Result<(), String> {
        if self.sample_rate() != idle.sample_rate() {
            return Err("the retained project needs sample-rate reconfiguration".into());
        }
        let owner = idle.keep_alive.as_mut().ok_or("the idle player has no device owner")?;
        self.settle_suspended();
        let mut renderer = self.parked.take().ok_or("the project has no retained renderer")?;
        renderer.use_process_render_pool();
        renderer.handle(suhina_engine::LaunchCommand::SetCue { gain: Some(cue_gain), separate: None });
        let retired = owner.exchange_renderer(renderer)?;
        drop(retired);
        self.keep_alive = idle.keep_alive.take();
        self.output = idle.output.take();
        Ok(())
    }

    pub(crate) fn settle_suspended(&mut self) {
        if let Some(renderer) = self.parked.as_mut() {
            renderer.settle_suspended(&mut self.controller);
        }
    }

    /// What the output runs with now, when it says, with the engine's render threads and the
    /// blocks they missed (ADR 0038).
    pub fn output_info(&self) -> Option<OutputInfo> {
        self.output.as_ref().map(|o| {
            let (misses, worst, worst_misses) = self.controller.render_misses();
            OutputInfo {
                render_threads: u16::try_from(suhina_engine::process_render_threads()).unwrap_or(u16::MAX),
                render_misses: misses,
                worst_render_track: (worst_misses > 0).then(|| u32::try_from(worst).unwrap_or(u32::MAX)),
                worst_render_misses: worst_misses,
                ..o.info()
            }
        })
    }

    /// Blocks a chain came back from a render worker late, and the track (its id) that missed
    /// most with its count (ADR 0038 › 3).
    pub fn render_misses(&self) -> (u64, u64, u64) {
        self.controller.render_misses()
    }

    pub fn control_panel_open(&self) -> bool {
        self.output.as_ref().is_some_and(|output| output.control_panel_open())
    }

    pub fn open_control_panel(&self) -> Result<(), String> {
        self.output.as_ref().ok_or("no audio output is open")?.open_control_panel()
    }

    /// Asks the output's ASIO driver for its buffer sizes again ([`LiveOutput::check_driver`]).
    pub fn check_driver(&self) {
        if let Some(output) = &self.output {
            output.check_driver();
        }
    }

    /// The controller and whatever keeps the output open, for the output layer to close it in
    /// its own way (taking its plug-ins back) before opening another.
    pub fn into_parts(self) -> (Controller, Option<Box<dyn OutputHandle>>) {
        (self.controller, self.keep_alive)
    }

    pub fn send(&mut self, command: suhina_engine::LaunchCommand) -> Result<(), CommandError> {
        self.controller.send(command).map_err(CommandError::from)?;
        if let suhina_engine::LaunchCommand::SetQuantization(q) = command {
            self.quantization = Some(q);
        }
        Ok(())
    }

    /// The clicks its metronome and count-in play ([`suhina_engine::Controller::set_clicks`]).
    pub fn set_clicks(&mut self, clicks: std::sync::Arc<suhina_engine::ClickSet>) -> Result<(), CommandError> {
        self.controller.set_clicks(clicks).map_err(CommandError::from)
    }

    /// The launch quantisation last sent to this player, if any.
    pub fn quantization(&self) -> Option<suhina_engine::Quantization> {
        self.quantization
    }

    pub fn monitor(&self) -> &LauncherMonitor {
        self.controller.monitor()
    }

    /// Makes the engine play `project` from now on, keeping what is playing (ADR 0005).
    pub fn update(&mut self, project: &Project) -> Result<(), CommandError> {
        let began = std::time::Instant::now();
        let updated = self.controller.update(project).map_err(CommandError::from);
        if updated.is_ok() {
            self.ara_preview = None;
        }
        trace_update(began);
        updated
    }

    /// Like [`Player::update`], for a project with one scene inserted or removed since the last
    /// update: what plays and what is queued move with their slots.
    pub fn update_with_scenes(
        &mut self,
        project: &Project,
        scenes: Option<suhina_engine::SceneShift>,
    ) -> Result<(), suhina_engine::ControlError> {
        let began = std::time::Instant::now();
        let updated = self.controller.update_with_scenes(project, scenes);
        if updated.is_ok() {
            self.ara_preview = None;
        }
        trace_update(began);
        updated
    }

    /// Sets one parameter of a device on a track from the next audio block, without building a
    /// new graph (ADR 0005, amendment).
    pub fn set_device_param(&mut self, change: ParamEdit) -> Result<(), CommandError> {
        if change.device == suhina_engine::MIXER_PLUGIN {
            let id = u32::try_from(change.param).map_err(|_| "the parameter id is too large")?;
            return self.set_plugin_param(change.track, change.key, id, change.value);
        }
        self.controller
            .set_device_param(change.track, change.device, change.param, change.value)
            .map_err(CommandError::from)
    }

    /// Updates one LFO mapping's range and polarity from the next audio block without building a
    /// new graph.
    pub(crate) fn set_mapping_range(&mut self, edit: crate::MappingEdit) -> Result<(), CommandError> {
        self.controller
            .set_mapping_range(edit.track, edit.source, edit.slot, edit.min, edit.max, edit.bipolar)
            .map_err(CommandError::from)
    }

    /// Sets parameter `id` of the plug-in device `key` on `track`'s chain, inside a device group
    /// too and whatever the id, from the next audio block, without building a new graph.
    pub fn set_plugin_param(
        &mut self,
        track: suhina_model::TrackId,
        key: u64,
        id: u32,
        value: f64,
    ) -> Result<(), CommandError> {
        self.controller.set_plugin_param(track, key, id, value).map_err(CommandError::from)
    }

    /// Puts a clip's gain envelope, the clip at `index` on arrangement lane `lane`, in place on
    /// what plays, without building a new graph.
    pub fn set_clip_envelope(
        &mut self,
        lane: usize,
        index: usize,
        clip: &suhina_model::Clip,
    ) -> Result<(), CommandError> {
        self.controller.set_clip_envelope(lane, index, clip).map_err(CommandError::from)
    }

    /// Builds the engine's graphs from now on with the project's file-backed devices' parsed
    /// models and IRs ([docs/spec/nam-amp-and-cab.md]).
    pub fn set_device_assets(&mut self, assets: std::sync::Arc<suhina_engine::DeviceAssets>) {
        self.controller.set_assets(assets);
    }

    /// Builds the engine's graphs from now on with the frozen tracks' sounds
    /// (`docs/spec/track-freeze.md` › The player).
    pub(crate) fn set_frozen(&mut self, frozen: suhina_engine::FrozenTracks) {
        self.controller.set_frozen(frozen);
    }

    /// Drops what the engine has let go of: the plug-in processors of old graphs among it.
    pub(crate) fn collect(&mut self) {
        self.controller.collect();
    }

    /// The models and IRs the engine's graphs are built with now.
    pub fn device_assets(&self) -> &std::sync::Arc<suhina_engine::DeviceAssets> {
        self.controller.assets()
    }

    /// The engine's sample rate.
    pub fn sample_rate(&self) -> u32 {
        self.controller.sample_rate()
    }

    /// What graphs built from now on know about the project's plug-in devices (ADR 0006).
    pub fn set_plugin_info(&mut self, info: std::collections::HashMap<u64, suhina_engine::PluginSlotInfo>) {
        self.controller.set_plugin_info(info);
    }

    /// Which parameters of each plug-in device take steps, for the graphs built from now on: their
    /// lanes hold each value until the next point (#1205).
    pub fn set_plugin_steps(&mut self, steps: suhina_engine::PluginSteps) {
        self.controller.set_plugin_steps(steps);
    }

    /// The shapes and listed values of each plug-in device's parameters, for modulation graphs
    /// built from now on.
    pub fn set_plugin_params(&mut self, params: suhina_engine::PluginParams) {
        self.controller.set_plugin_params(params);
    }

    /// What [`Player::set_plugin_steps`] last told this player's engine, or what it was built with.
    pub(crate) fn plugin_steps(&self) -> &suhina_engine::PluginSteps {
        self.controller.plugin_steps()
    }

    /// What [`Player::set_plugin_params`] last told this player's engine, or what it was built with.
    pub(crate) fn plugin_params(&self) -> &suhina_engine::PluginParams {
        self.controller.plugin_params()
    }

    /// What [`Player::set_plugin_held`] last told this player's engine, or what it was built with.
    pub(crate) fn plugin_held(&self) -> &suhina_engine::PluginHeld {
        self.controller.plugin_held()
    }

    /// Which imported lanes of each plug-in device wait for their plug-in, for the graphs built
    /// from now on: they are left out, and the device's set values play.
    pub fn set_plugin_held(&mut self, held: suhina_engine::PluginHeld) {
        self.controller.set_plugin_held(held);
    }

    /// Builds the engine's graphs from now on with `audio` (ADR 0011).
    pub fn set_audio(&mut self, audio: std::sync::Arc<suhina_engine::AudioPool>) {
        self.controller.set_audio(audio);
    }

    /// Whether a preview plays, and where (ADR 0011).
    pub fn preview_monitor(&self) -> &suhina_engine::PreviewMonitor {
        self.controller.preview_monitor()
    }

    /// The audio thread's CPU load: the smoothed share of wall time it spends rendering,
    /// in per mille (1000 is busy all of the time).
    pub fn cpu_monitor(&self) -> &suhina_engine::CpuMonitor {
        self.controller.cpu_monitor()
    }

    /// Frames of stretched (warped) clips that were not ready in time and played as silence,
    /// so far.
    pub fn stretch_underruns(&self) -> u64 {
        self.controller.stretch_underruns()
    }

    /// Edits while playing whose new graph had to restart the stretched clips, so far.
    pub fn stretch_moves(&self) -> u64 {
        self.controller.stretch_moves()
    }

    /// Plug-in blocks not answered in time, and the plug-in (its key) that missed most.
    pub fn plugin_misses(&self) -> (u64, u64, u64) {
        self.controller.plugin_misses()
    }

    /// Plug-in blocks refused while the host was busy, and the longest answered
    /// real-time round trip in microseconds.
    pub fn plugin_time(&self) -> (u64, u32) {
        self.controller.plugin_time()
    }

    /// The level meters of the main output and every track.
    pub fn meter_monitor(&self) -> &suhina_engine::MeterMonitor {
        self.controller.meter_monitor()
    }

    /// The level meters' monitor by its own arc, for a front end's frame data (the EQ panel's
    /// analyser, docs/spec/eq.md › The panel › The analyser).
    pub fn meter_monitor_arc(&self) -> std::sync::Arc<suhina_engine::MeterMonitor> {
        self.controller.meter_monitor_arc()
    }

    pub(crate) fn controller_mut(&mut self) -> &mut Controller {
        &mut self.controller
    }

    /// The sending end of the engine's live-note queue (ADR 0017); `None` once taken.
    pub fn take_live_input(&mut self) -> Option<suhina_engine::LiveSender> {
        self.live_input.take().or_else(|| self.controller.take_live_input())
    }

    /// The reading end of the engine's MIDI output queue (`docs/spec/midi-output.md`); `None`
    /// once taken.
    pub fn take_midi_out(&mut self) -> Option<suhina_engine::MidiOutReceiver> {
        self.controller.take_midi_out()
    }

    pub(crate) fn retain_live_input(&mut self, sender: suhina_engine::LiveSender) {
        self.live_input = Some(sender);
    }

    /// The reading end of what the engine records (`docs/spec/recording.md`); `None` once taken.
    pub fn take_recorder(&mut self) -> Option<suhina_engine::RecordReceiver> {
        self.controller.take_recorder()
    }

    /// Hands a running plug-in's audio half to the engine for the plug-in device `key`. It
    /// comes back when the engine's queue has no room for it yet, to be handed over again.
    pub fn send_plugin(
        &mut self,
        key: u64,
        processor: Box<dyn suhina_engine::PluginProcessor>,
    ) -> Result<(), suhina_engine::PluginNotTaken> {
        self.controller.send_plugin(key, processor)
    }
}

/// Traces an engine update that took the caller's thread [`suhina_plugins::trace::SLOW_WORK`] or
/// more, with what its graph's build took part by part.
fn trace_update(began: std::time::Instant) {
    let took = began.elapsed();
    if took >= suhina_plugins::trace::SLOW_WORK {
        suhina_plugins::trace!(
            "slow engine update: {:.1} ms ({})",
            took.as_secs_f64() * 1000.0,
            suhina_engine::build_report::last()
        );
    }
}

#[cfg(test)]
#[path = "player_reset_tests.rs"]
mod reset_tests;

#[cfg(test)]
#[path = "player_settings_tests.rs"]
mod settings_tests;
