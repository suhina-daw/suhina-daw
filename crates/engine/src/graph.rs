// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! [`Graph`]: everything a renderer derives from a project, and [`Graph::build`], which derives
//! it (#764 › 5). An edit builds a new graph off the audio thread and the renderer swaps it in
//! (ADR 0005).

use super::*;

/// Everything a renderer derives from the project. An edit builds a new one off the audio thread
/// and the renderer swaps it in (ADR 0005).
pub(crate) struct Graph {
    /// The tracks that hear the audio input, and whether each is heard this block.
    pub(crate) inputs: Vec<input::InputRoute>,
    pub(crate) inputs_heard: Vec<bool>,
    pub(crate) events: Vec<ArrangedNote>,
    /// The arrangement notes' expression curves ([`chain::mpe`]): prepared here, read on the
    /// audio thread, freed with the graph.
    pub(crate) curves: Vec<chain::mpe::CurveChange>,
    pub(crate) audio_events: Vec<ArrangedAudio>,
    /// Warped clips stretched as they play (ADR 0003), rendered ahead and mixed block by block.
    pub(crate) stretch_events: Vec<StretchEvent>,
    /// The ARA clips a clip host plays, by start (#990).
    pub(crate) hosted: Vec<HostedClip>,
    pub(crate) ahead: AheadReader,
    pub(crate) length: u64,
    pub(crate) launcher: ClipLauncher,
    /// The tempo map counted in frames: every beat of this graph is placed through it
    /// (`docs/spec/tempo-map.md`).
    pub(crate) tempo: Arc<TempoMap>,
    /// The span playback repeats, in beats (`Transport::looping`): the transport turns them
    /// into frames through the tempo map as it plays, so the loop keeps its beats when the
    /// tempo changes.
    pub(crate) loop_beats: Option<(f64, f64)>,
    /// Device chains of the tracks that have devices (ADR 0004).
    pub(crate) chains: Vec<Chain>,
    /// The source render's capture, when the graph was built for one ([`RenderOptions::source`]).
    pub(crate) capture: Option<GraphCapture>,
    /// Every track's bus and the gains its sources are mixed at (muted tracks at zero), so
    /// sounding voices follow an edit to their track's mix.
    pub(crate) routes: Vec<(TrackId, u32, (f32, f32))>,
    /// Latency compensation: the most delay any chain adds, in frames, and the delay of
    /// everything that does not go through a chain (each chain delays itself up to it).
    pub(crate) track_latency: u32,
    /// How late the sound is at the output: `track_latency`, then the main channel's own devices.
    pub(crate) latency: u32,
    pub(crate) direct_delay: Delay,
    /// Every track's block of sound, for its level meter.
    pub(crate) levels: meters::Levels,
    /// The main fader when the main channel runs no chain: the volume every track's gains were
    /// built with, and a fader move since as a factor on the mix (#763 › 4). `None` when the
    /// main channel runs a chain (its chain takes the move), is muted or has a volume lane.
    pub(crate) main_fader: Option<(f64, crate::chain::LiveVolume)>,
    /// The click's latency compensation where it joins the main output past the main channel
    /// ([`crate::ClickRoute`]): as late as a sound that goes straight to the output is when it
    /// leaves the main channel, through `direct_delay` and the main channel's chain.
    pub(crate) click_delay: Delay,
    /// The click's latency compensation where it joins the cue output: as late as the tracks
    /// cued there are where the cue takes them ([`click_cue_latency`]).
    pub(crate) click_cue_delay: Delay,
    /// The main channel is there, runs no chain and is silent (muted, or its volume at nothing):
    /// a click that follows its fader is silent too. A project without one plays at unity.
    pub(crate) main_silent: bool,
    /// The clips whose gain envelope arrived as a message on this graph (`Controller::
    /// set_clip_envelope`): the message's number, the clip's lane and index. A graph built before
    /// a message and swapped in after it takes those clips' envelopes from the graph it replaces,
    /// as parameter messages are applied again. Allocated with room for
    /// [`ENVELOPE_MESSAGES`]; the oldest give way.
    pub(crate) envelope_messages: Vec<(u64, usize, usize)>,
}

/// Clips a graph remembers envelope messages for (`Graph::envelope_messages`).
pub(crate) const ENVELOPE_MESSAGES: usize = 64;

impl Graph {
    /// Builds the graph for `project`: validates it and prepares every event and voice. Allocates;
    /// call it off the audio thread. The file-backed devices' files come from `assets`. With
    /// `source`, the graph is built for a source render: the node has a chain even without
    /// devices ([`RenderOptions::source`]). The frozen tracks that still render to their sound in
    /// `frozen` play it instead of their clips and devices.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn build(
        project: &Project,
        audio: &AudioPool,
        assets: &crate::DeviceAssets,
        devices: &dyn suhina_device_sdk::DeviceFactory,
        sample_rate: u32,
        plugins: &mut Plugins,
        source: Option<TrackId>,
        frozen: &crate::FrozenTracks,
    ) -> Result<Box<Self>, RenderError> {
        if !(8_000..=crate::MAX_SAMPLE_RATE).contains(&sample_rate) {
            return Err(RenderError::InvalidSampleRate(sample_rate));
        }
        let build_began = std::time::Instant::now();
        let bpm = project.transport.tempo_bpm;
        if !bpm.is_finite() || !(1.0..=999.0).contains(&bpm) {
            return Err(RenderError::InvalidTempo(bpm));
        }
        project.validate().map_err(RenderError::InvalidProject)?;
        if let Some(track) = source
            && !project.tracks.iter().any(|t| t.id == track && t.channel.is_some())
        {
            return Err(RenderError::UnknownSource(track));
        }
        // Compared with the project as it is, before anything is taken out of it below.
        let frozen = frozen.playing(project, sample_rate);
        // Mixer parameters that follow lanes are built at their neutral values and applied
        // after the track's chain, frame by frame (#395).
        let neutral = automation::neutral(project);
        let project = neutral.as_ref().unwrap_or(project);
        // A source render is one node's mix, and nothing after the node is in it: the graph is
        // built from a copy whose channels above the source — its groups and the master — are
        // at unity and unmuted, so their faders are not in the node's file. The node's own
        // channel, and every channel under it, keep theirs.
        let above;
        let project = match source {
            Some(track) => {
                above = source_rest(project, track);
                &above
            }
            None => project,
        };

        let tempo = Arc::new(project.transport.tempo_map(f64::from(sample_rate)));
        // Audio events follow the map only when it changes (the clock's fast path), so a constant
        // tempo plays exactly as it always did.
        let clock = crate::tempo::TempoClock::of_with(&tempo, bpm, tempo.start_per_beat());
        let column_of = |track: TrackId| {
            project
                .launcher
                .columns
                .iter()
                .position(|c| c.track == track)
                .and_then(|i| u32::try_from(i).ok())
                .unwrap_or(NO_COLUMN)
        };
        // Device chains, group buses and latency compensation: every track is heard as late as
        // the path whose devices delay it most.
        // The tempo map as a number, for the stretch voices' keys: a voice on another map plays
        // other frames.
        let tempo_key = {
            use std::hash::{Hash, Hasher};
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            format!("{:?}", *tempo).hash(&mut hasher);
            hasher.finish()
        };
        let chains_began = std::time::Instant::now();
        let (chains, latency) =
            buses::build(project, audio, sample_rate, plugins, column_of, (assets, devices), source, &frozen)?;
        let chains_took = chains_began.elapsed();
        let mut voices_took = std::time::Duration::ZERO;
        // The source render's capture: the node's chain, its subtree's chains and a block
        // buffer for the sum at the node.
        let capture = source.map(|track| GraphCapture {
            chain: chains.iter().position(|c| c.track == track).unwrap_or(usize::MAX),
            keep: chains
                .iter()
                .map(|c| c.track == track || buses::in_source(project, c.track, node_channel(project, track)))
                .collect(),
            buffer: vec![0.0; MAX_BLOCK * 2],
        });
        let mut events = Vec::new();
        let mut curves = chain::mpe::Curves::default();
        let mut audio_events = Vec::new();
        let mut stretch_events = Vec::new();
        let mut stretch_voices = Vec::new();
        let mut stretch_heard = Vec::new();
        // Second voices of the stretched clips that play across the loop's wrap (#1268).
        let mut stretch_twins = Vec::new();
        let loop_frames = project
            .transport
            .looping()
            .map(|r| (tempo::frame_of(&tempo, r.start), tempo::frame_of(&tempo, r.end)))
            .filter(|(start, end)| end > start);
        let mut hosted = Vec::new();
        let release = (RELEASE_SECONDS * f64::from(sample_rate)) as u64;
        // Where the frozen tracks' clips end: they play nothing here, and the arrangement is as
        // long as with them.
        let mut frozen_end = 0u64;
        for (lane_index, lane) in project.arrangement.lanes.iter().enumerate() {
            for (clip_index, placed) in lane.clips.iter().enumerate().filter(|(_, c)| c.enabled) {
                // A part of a comp crossfades with a part of another take it meets (#989).
                let crossfaded = crossfade::crossfaded(project, lane, placed, bpm);
                let clip = crossfaded.as_ref();
                let Some(content) = project.content(clip.content) else { continue };
                for (content_index, content_lane) in content.lanes.iter().enumerate() {
                    let Some(track) = content_lane.target.or(lane.track) else { continue };
                    let Some((bus, (gain_left, gain_right))) = route(project, &chains, track) else { continue };
                    let column = column_of(track);
                    let meter = meters::meter_slot(project, track);
                    match &content_lane.data {
                        LaneData::Notes(_) => {
                            let before = events.len();
                            collect_notes(
                                clip,
                                content_lane,
                                &tempo,
                                (track, gain_left, gain_right, column, bus, meter),
                                musical_scale(content.scale),
                                clip.swing.effective(project.transport.swing),
                                (&mut events, &mut curves),
                            );
                            if frozen.contains_key(&track) {
                                let ends = events.drain(before..).map(|e: ArrangedNote| e.end.saturating_add(release));
                                frozen_end = ends.fold(frozen_end, u64::max);
                            }
                        }
                        LaneData::Audio(region) => {
                            let Some(data) = audio.files.get(region.pool_key().as_ref()) else { continue };
                            if frozen.contains_key(&track) {
                                frozen_end = frozen_end.max(tempo::frame_of(&tempo, clip.start + clip.length));
                                continue;
                            }
                            let gains = (gain_left * AUDIO_HEADROOM, gain_right * AUDIO_HEADROOM);
                            // A track whose chain has clip hosts: an ARA clip is its host's to play,
                            // at its gain and fades; its other clips, and one whose host does not
                            // run, go past them (#990, ADR 0033 › Amendment: several ARA plug-ins on
                            // a track).
                            let chain =
                                usize::try_from(bus).ok().and_then(|b| b.checked_sub(1)).and_then(|i| chains.get(i));
                            let has_host = chain.is_some_and(|c| c.ara.is_some());
                            let host = chain
                                .and_then(|c| project.clip_host_of(track, clip).and_then(|device| c.host_slot(device)));
                            if let Some(host) = host {
                                let gain =
                                    if clip.audio.gain.is_finite() { clip.audio.gain.max(0.0) as f32 } else { 0.0 };
                                let to_frame = |beats: f64| tempo::frame_of(&tempo, beats);
                                hosted.push(HostedClip {
                                    start: to_frame(clip.start),
                                    end: to_frame(clip.start + clip.length),
                                    gain_left: gains.0 * gain,
                                    gain_right: gains.1 * gain,
                                    fades: Fades::on(clip, &crate::tempo::TempoClock::of(&tempo), sample_rate),
                                    column,
                                    bus,
                                    host,
                                });
                                continue;
                            }
                            let past_host = has_host;
                            // Warped clips are time-stretched as they play; the rest, and clips
                            // the stretcher cannot handle, are re-pitched.
                            let voice_began = std::time::Instant::now();
                            let voice = (clip.audio.warped && clip.audio.stretch != suhina_model::StretchMode::Repitch)
                                .then(|| StretchVoice::on_map(clip, data.clone(), &tempo, sample_rate))
                                .flatten();
                            voices_took += voice_began.elapsed();
                            if let Some(voice) = voice {
                                let gain =
                                    if clip.audio.gain.is_finite() { clip.audio.gain.max(0.0) as f32 } else { 0.0 };
                                let to_frame = |beats: f64| tempo::frame_of(&tempo, beats);
                                let (start, end) = (to_frame(clip.start), to_frame(clip.start + clip.length));
                                let length = end.saturating_sub(start);
                                let key = ahead::voice_key(clip, region, data, (start, length), tempo_key);
                                // Played up to the loop end and again after the wrap: its voice is
                                // read to the wrap, so a twin waits at the loop start.
                                if loop_frames.is_some_and(|(_, loop_end)| start < loop_end && loop_end <= end)
                                    && let Some(twin) = StretchVoice::on_map(clip, data.clone(), &tempo, sample_rate)
                                {
                                    stretch_twins.push((stretch_voices.len(), twin));
                                }
                                stretch_voices.push((voice, start, length, key, clip.id.0));
                                stretch_heard.push(track_gains(project, track).is_some());
                                stretch_events.push(StretchEvent {
                                    start,
                                    end,
                                    gain_left: gains.0 * gain,
                                    gain_right: gains.1 * gain,
                                    fades: Fades::on(clip, &crate::tempo::TempoClock::of(&tempo), sample_rate),
                                    column,
                                    bus,
                                    meter,
                                    past_host,
                                    key: (lane_index, clip_index, content_index),
                                });
                                continue;
                            }
                            let timing = audio::Timing { clock: clock.clone(), sample_rate };
                            audio_events.extend(AudioEvent::new(clip, data.clone(), timing, gains).map(|event| {
                                ArrangedAudio {
                                    event,
                                    column,
                                    bus,
                                    meter,
                                    key: (lane_index, clip_index, content_index),
                                    past_host,
                                }
                            }));
                        }
                    }
                }
            }
        }
        // Notes that start together go out lowest first, so an instrument that plays one note at a
        // time (the last one it is given) plays the highest of a chord.
        events.sort_by_key(|e| (e.start, e.key));
        audio_events.sort_by_key(|a| a.event.start);
        hosted.sort_by_key(|h: &HostedClip| h.start);

        let notes_end = events.iter().map(|e| e.end.saturating_add(release)).max().unwrap_or(0);
        let length = audio_events
            .iter()
            .map(|a| a.event.end)
            .chain(stretch_events.iter().map(|e: &StretchEvent| e.end))
            .chain(hosted.iter().map(|clip| clip.end))
            .max()
            .unwrap_or(0)
            .max(notes_end)
            .max(frozen_end);
        // A passthrough chain (a cued track's, or one into a bus) adds no tail of its own.
        // A frozen track's devices do, as when they run.
        let frozen_devices = frozen
            .keys()
            .any(|track| project.channel_of_track(*track).is_some_and(|c| c.devices.iter().any(|d| d.enabled)));
        let tail = if !frozen_devices && chains.iter().all(|c| !c.has_devices()) {
            0
        } else {
            (CHAIN_TAIL_SECONDS * f64::from(sample_rate)) as u64
        };
        let length = if length > 0 { length + tail + u64::from(latency) } else { 0 };
        let seconds = length as f64 / f64::from(sample_rate);
        if seconds > MAX_RENDER_SECONDS {
            return Err(RenderError::TooLong { seconds });
        }

        let inputs: Vec<input::InputRoute> = project
            .tracks
            .iter()
            // A frozen track has no devices to hear its input through.
            .filter(|t| !frozen.contains_key(&t.id))
            .filter_map(|t| {
                let (left, right) = match t.audio_input.channels {
                    suhina_model::InputChannels::None => return None,
                    suhina_model::InputChannels::Mono(c) => (usize::from(c.checked_sub(1)?), usize::from(c - 1)),
                    suhina_model::InputChannels::Stereo(c) => (usize::from(c.checked_sub(1)?), usize::from(c)),
                };
                // A track that is not heard (muted, or another track soloed) and has no chain
                // still hears its input, at no gain: armed, it records it, so a take is never
                // lost to a mute or a solo; only what it monitors is silent.
                let (bus, (gain_left, gain_right)) = route(project, &chains, t.id).unwrap_or((0, (0.0, 0.0)));
                let gains = (gain_left * AUDIO_HEADROOM, gain_right * AUDIO_HEADROOM);
                Some(input::InputRoute { track: t.id, left, right, monitor: t.audio_input.monitor, bus, gains })
            })
            .collect();
        let rings_began = std::time::Instant::now();
        let voices = stretch_voices.len();
        let mut ahead = AheadReader::new(stretch_voices, stretch_twins, sample_rate);
        ahead.set_heard(&stretch_heard);
        let rings_took = rings_began.elapsed();
        let launcher_began = std::time::Instant::now();
        let launcher = ClipLauncher::new(project, audio, sample_rate, &chains, Arc::clone(&tempo));
        let launcher_took = launcher_began.elapsed();
        // A chain whose notes carry curves plays them as MPE, when it can (`chain::mpe`).
        let mut chains = chains;
        let curved = events.iter().filter(|e| !e.curve.is_empty()).map(|e| e.bus).chain(launcher.curved_buses());
        for bus in curved {
            if let Some(chain) = bus_chain(&mut chains, bus) {
                chain.enable_mpe();
            }
        }
        let levels_began = std::time::Instant::now();
        let levels = meters::Levels::build(project, &chains);
        let levels_took = levels_began.elapsed();
        let ms = |d: std::time::Duration| d.as_secs_f64() * 1000.0;
        build_report::set(format!(
            "graph {:.1} ms: before the chains {:.1} ms, device chains {:.1} ms, {voices} stretch voices {:.1} ms, their rings {:.1} ms, launcher {:.1} ms, levels {:.1} ms",
            ms(build_began.elapsed()),
            ms(chains_began.duration_since(build_began)),
            ms(chains_took),
            ms(voices_took),
            ms(rings_took),
            ms(launcher_took),
            ms(levels_took),
        ));
        // The main channel's chain delays what reaches the output by its devices' latency and
        // its own compensation; a click joining after it is that much later too.
        let output_latency = chains
            .iter()
            .find(|c| c.track == TrackId::MAIN)
            .map_or(0, |main| main.latency.saturating_add(u32::try_from(main.delay.frames()).unwrap_or(u32::MAX)))
            .saturating_add(latency);
        let click_cue_latency = click_cue_latency(&chains, latency);
        Ok(Box::new(Graph {
            envelope_messages: Vec::with_capacity(ENVELOPE_MESSAGES),
            inputs_heard: vec![false; inputs.len()],
            inputs,
            events,
            curves: curves.changes,
            audio_events,
            stretch_events,
            hosted,
            ahead,
            length,
            launcher,
            tempo,
            loop_beats: project.transport.looping().map(|r| (r.start, r.end)),
            routes: project
                .tracks
                .iter()
                .map(|t| {
                    let (bus, gains) = route(project, &chains, t.id).unwrap_or((0, (0.0, 0.0)));
                    (t.id, bus, gains)
                })
                .collect(),
            levels,
            chains,
            capture,
            track_latency: latency,
            latency: output_latency,
            direct_delay: Delay::new(latency as usize),
            main_fader: main_fader(project, source),
            click_delay: Delay::new(output_latency as usize),
            click_cue_delay: Delay::new(click_cue_latency as usize),
            main_silent: project.main_channel().is_some() && main_fader(project, source).is_none(),
        }))
    }
}

/// How late the click on the cue output is: as late as the latest cued track is where the cue
/// takes it, which is where the track plays into its group or the output, past its own delay
/// (`Chain::mix`), so a group's devices after it do not count. With no track cued, as late as
/// the mix reaching the output past the tracks (`latency`).
fn click_cue_latency(chains: &[Chain], latency: u32) -> u32 {
    chains
        .iter()
        .filter(|c| c.cue.is_some())
        .map(|c| {
            // As `buses::build` set the chain's delay: from where its sound arrives to its target.
            // The builder has validated the complete path before allocating these delays.
            let arrived = c.input_latency.saturating_add(c.latency);
            arrived.saturating_add(u32::try_from(c.delay.frames()).unwrap_or(u32::MAX))
        })
        .max()
        .unwrap_or(latency)
}

/// The main volume a live fader move is taken relative to, when the main channel runs no chain
/// and its volume reaches every track's gains: not muted, not on a lane, above silence. A source
/// render has none.
fn main_fader(project: &Project, source: Option<TrackId>) -> Option<(f64, crate::chain::LiveVolume)> {
    if source.is_some() || crate::buses::main_runs_chain(project) {
        return None;
    }
    let main = project.main_channel()?;
    (!main.mute && main.volume.is_finite() && main.volume > 0.0)
        .then(|| (main.volume, crate::chain::LiveVolume::default()))
}

/// The channel `track`'s sounds play through, or the id the validation keeps out of reach: a
/// track without a channel has none.
fn node_channel(project: &Project, track: TrackId) -> ChannelId {
    project.track(track).and_then(|t| t.channel).unwrap_or(ChannelId(u32::MAX))
}

/// The project for a source render: the channels above the source — its groups and the master
/// — at unity and unmuted, so nothing after the node is in the render. The node's own channel
/// and every channel under it keep their volume, pan and mute. Allocates.
fn source_rest(project: &Project, source: TrackId) -> Project {
    let mut rest = project.clone();
    let Some(own) = project.track(source).and_then(|t| t.channel) else {
        return rest;
    };
    for id in project.output_chain(own) {
        if let Some(channel) = rest.channel_mut(id) {
            channel.volume = 1.0;
            channel.mute = false;
        }
    }
    // A channel with no output plays into the master without naming it: the master is above
    // every node too, so its fader and mute are not in the render either. The source's own
    // channel keeps its fader.
    for channel in rest.channels.iter_mut().filter(|c| c.role == ChannelRole::Master && c.id != own) {
        channel.volume = 1.0;
        channel.mute = false;
    }
    rest
}
