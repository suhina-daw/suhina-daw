// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! What the Launcher view shows, derived from the project and the engine's monitor: columns
//! (tracks, then buses, then return tracks), scenes and the state of every slot. Pure data, so the view and
//! its tests share one source of truth.

use suhina_engine::model::{
    ChannelRole, LaunchSettings, MappingTarget, Meter, Project, Rgb, SceneId, TimeSignature, Track, TrackId,
};
use suhina_engine::{LauncherMonitor, PlayingMeter, Queued};

use crate::interaction::outputs::{OutputTarget, SendTarget, output_targets, send_knobs, send_targets};

/// The color a track at `index` among the tracks shows: its own, or for a track saved without
/// one, Suhina's fixed color for its place.
pub fn track_color(track: &Track, index: usize) -> Rgb {
    suhina_session::colors::track_color(track.color, index)
}

/// A theme color as a project's track color.
pub fn to_rgb(color: egui::Color32) -> Rgb {
    let [r, g, b, _] = color.to_srgba_unmultiplied();
    Rgb(r, g, b)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColumnKind {
    /// A track with clips (notes or audio).
    Track,
    /// A group track; its slots launch the tracks inside it.
    Group,
    /// A bus, fed by other tracks' outputs and sends; it has no clip slots.
    Bus,
    /// A return track, fed by sends; it has no clip slots.
    Return,
}

impl ColumnKind {
    /// `track`'s kind, its channel having `role` (`None` without one).
    pub fn of(track: &Track, role: Option<ChannelRole>) -> Self {
        match role {
            Some(ChannelRole::Effect) => Self::Return,
            Some(ChannelRole::Submix) if track.bus => Self::Bus,
            Some(ChannelRole::Submix) => Self::Group,
            _ if track.is_folder() => Self::Group,
            _ => Self::Track,
        }
    }

    /// Whether tracks of the kind have clip slots: a group's launch the tracks inside it.
    pub fn has_slots(self) -> bool {
        matches!(self, Self::Track | Self::Group)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlotState {
    /// No clip and no stop button.
    Empty,
    /// No clip; launching it stops the track.
    EmptyStop,
    Stopped,
    /// Starts at the next quantisation point.
    Queued,
    Playing,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Slot {
    pub state: SlotState,
    /// The clip's name; empty for an empty slot or an unnamed clip.
    pub name: String,
    /// A deactivated clip does not play when launched.
    pub enabled: bool,
    /// The clip's loop length in beats, for its progress while playing.
    pub length: f64,
    /// The clip's launch settings; `None` for an empty slot.
    pub launch: Option<LaunchSettings>,
    /// The clip's own color; `None` takes its track's.
    pub color: Option<Rgb>,
    /// The clip's id; `None` for an empty slot.
    pub clip: Option<suhina_engine::model::ClipId>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Column {
    /// An FX track at the end of the list, which stays at the view's edge ([`TrackGrid::dock`]).
    pub docked: bool,
    /// An FX track put among the other tracks, where it stays though none follows it.
    pub among: bool,
    /// Presentation-only parent, without an audio mixer strip.
    pub folder: bool,
    pub track: TrackId,
    pub name: String,
    pub color: Rgb,
    pub kind: ColumnKind,
    /// The track plays notes: a double-click on an empty slot makes a MIDI clip there.
    pub notes: bool,
    /// Index into the launcher's columns and the monitor's, if the track has slots.
    pub launcher: Option<usize>,
    /// One per scene; empty for a bus and a return track.
    pub slots: Vec<Slot>,
    /// The track's stop is queued for the next quantisation point.
    pub stop_queued: bool,
    pub mute: bool,
    pub solo: bool,
    /// Also heard on the cue output (`track.setCue`).
    pub cue: bool,
    /// The track plays notes, so it can be armed to play a MIDI controller (ADR 0017), and
    /// whether it is: the session knows, not the project, so [`TrackGrid::build`] leaves it false.
    pub armable: bool,
    pub armed: bool,
    /// How far the track's freeze is, `None` when it is not frozen; set by the app.
    pub frozen: Option<suhina_session::FreezeState>,
    /// The scene whose slot records a take now (`docs/spec/recording.md`); set by the app.
    pub recording: Option<usize>,
    /// What the track hears while armed.
    pub midi_input: suhina_engine::model::MidiInput,
    /// The track plays notes, or audio: which of its inputs it has.
    pub plays_notes: bool,
    pub plays_audio: bool,
    pub audio_input: suhina_engine::model::AudioInput,
    /// Where the track's notes also go (MIDI To, `docs/spec/midi-output.md`).
    pub midi_output: suhina_engine::model::MidiOutput,
    /// The other tracks MIDI To can name: id, name, and whether it is refused (it would send the
    /// notes back round to this track).
    pub midi_targets: Vec<(suhina_engine::model::TrackId, String, bool)>,
    pub volume_db: f64,
    /// The track's place in the project's track order, as `track.move` counts it, and how many
    /// groups it is inside.
    pub position: usize,
    pub depth: usize,
    /// The group the track is directly in.
    pub parent: Option<TrackId>,
    /// The group track or bus this track plays into; `None` is the main output (`track.setOutput`).
    pub output: Option<TrackId>,
    /// The actual non-main output, even when it has no group track in the routing menu.
    pub output_name: Option<String>,
    /// -1 is full left, 1 full right.
    pub pan: f64,
    /// The sends its track was given, in the order of the tracks they go to; none on an FX track.
    pub sends: Vec<SendKnob>,
    /// The track's devices and plug-ins in chain order, for the channel strip's list.
    pub devices: Vec<StripDevice>,
    /// Which side of the mixer's crossfader the track is on (`docs/spec/crossfader.md`).
    pub crossfade_assign: suhina_engine::model::CrossfadeAssign,
}

/// A device in a channel strip's list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StripDevice {
    /// Its index among the channel's devices, as the device commands take it: the clip host
    /// is not listed (#990), so the list's row is not always the device's index.
    pub at: usize,
    pub name: String,
    pub enabled: bool,
    /// A plug-in, run outside Suhina; otherwise a built-in effect or instrument.
    pub plugin: bool,
    /// An Instrument, whose menu also saves a preset with its samples collected.
    pub instrument: bool,
    /// For a device group: how many devices it holds, at every depth.
    pub group: Option<usize>,
}

/// A track's send to one return track, as the mixer strip shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct SendKnob {
    /// The return track.
    pub target: TrackId,
    pub name: String,
    /// The color of the track it goes to.
    pub color: Rgb,
    /// Minus infinity without a send.
    pub level_db: f64,
    pub pre_fader: bool,
}

/// What a channel's enabled automation plays at `beat`: its volume in dB and its pan, each when
/// it has a lane with points (#706).
pub fn played_mixer(channel: &suhina_engine::model::Channel, beat: f64) -> (Option<f64>, Option<f64>) {
    let lane = |param: &str| channel.automation.iter().find(|l| l.param == param && l.enabled && !l.points.is_empty());
    (
        lane("volume")
            .and_then(|l| l.value_at(beat, false, &suhina_engine::model::automation::VolumeTaper))
            .map(gain_to_db),
        lane("pan").and_then(|l| l.value_at(beat, false, &suhina_engine::model::automation::Plain)),
    )
}

/// A channel's devices as its strip's list shows them: all but its clip host, the ARA plug-in
/// its clips play through, which belongs to the clips (#990).
fn strip_devices(devices: &[suhina_engine::model::Device]) -> Vec<StripDevice> {
    devices
        .iter()
        .enumerate()
        .filter(|(_, d)| !d.clip_host)
        .map(|(at, d)| StripDevice {
            at,
            name: d.name.clone(),
            enabled: d.enabled,
            plugin: matches!(
                d.kind,
                suhina_engine::model::DeviceKind::Clap { .. }
                    | suhina_engine::model::DeviceKind::Vst3 { .. }
                    | suhina_engine::model::DeviceKind::Vst2 { .. }
                    | suhina_engine::model::DeviceKind::Au { .. }
                    | suhina_engine::model::DeviceKind::Au3 { .. }
            ),
            instrument: matches!(&d.kind, suhina_engine::model::DeviceKind::Builtin(id) if id == "instrument"),
            group: d
                .as_group()
                .map(|g| g.branches.iter().map(|b| suhina_engine::model::count_devices(&b.devices)).sum()),
        })
        .collect()
}

impl Column {
    /// The column as its output list is opened for it, with the view's selected tracks.
    pub fn output_of<'a>(&'a self, selection: &'a [TrackId]) -> crate::interaction::outputs::OutputOf<'a> {
        crate::interaction::outputs::OutputOf {
            track: self.track,
            name: &self.name,
            output: self.output,
            main: self.output_name.is_none(),
            selection,
        }
    }

    /// Where the track sits in the track list.
    pub fn place(&self) -> crate::interaction::nesting::Place {
        crate::interaction::nesting::Place {
            track: self.track,
            parent: self.parent,
            depth: self.depth,
            position: self.position,
            group: self.kind == ColumnKind::Group,
            bus: self.kind == ColumnKind::Bus,
            fx: self.kind == ColumnKind::Return,
            docked: self.docked,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Scene {
    /// Names the scene wherever it moves.
    pub id: SceneId,
    /// Counted from 1, as commands take it.
    pub number: usize,
    pub name: String,
    pub tempo_bpm: Option<f64>,
    pub time_signature: Option<TimeSignature>,
    /// Every clip in the row is playing, and at least one is.
    pub playing: bool,
}

impl Scene {
    /// What the scene's menu shows, of `count` scenes; `picked` are the selected scenes when this
    /// is one of them.
    pub fn menu<'a>(&'a self, count: usize, picked: &'a [SceneId]) -> crate::interaction::menus::SceneMenu<'a> {
        crate::interaction::menus::SceneMenu {
            number: self.number,
            name: &self.name,
            tempo_bpm: self.tempo_bpm,
            time_signature: self.time_signature,
            count,
            picked,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct TrackGrid {
    pub columns: Vec<Column>,
    /// The groups and buses an output can name, for every output list.
    pub output_targets: Vec<OutputTarget>,
    /// The FX tracks, groups and buses a track can be given a send to.
    pub send_targets: Vec<SendTarget>,
    /// The MIDI input ports there are, for the tracks' MIDI input menus; set by the app.
    pub midi_ports: Vec<String>,
    /// The MIDI output ports there are, for MIDI To.
    pub midi_output_ports: Vec<String>,
    /// The audio device Main plays out of, for Main's I/O section; set by the app.
    pub output_device: String,
    /// The devices that read a key (sidechain), for the tracks' Sidechain to menus.
    pub key_readers: Vec<crate::interaction::menus::KeyReader>,
    /// The channels of the audio input device open now (0 when none is), for the tracks'
    /// audio input menus; set by the app.
    pub input_channels: u16,
    pub scenes: Vec<Scene>,
    /// The Launcher windows control surfaces show, for their outlines; set by the app.
    pub control_surfaces: Vec<suhina_session::ControlSurfaceWindow>,
    pub running: bool,
    /// Beats since the transport started.
    pub beat: f64,
    pub tempo_bpm: f64,
    /// The bars playing: the project's meter, or, while the engine plays, the time signature a
    /// launched scene changed it to.
    pub meter: PlayingMeter,
    /// The project's meter: bars through its time-signature changes.
    pub project_meter: Meter,
    /// The keys and notes mapped to slots, scenes and stop buttons that still exist, with the
    /// label the mapping mode shows (`docs/spec/ui-session-view.md` › Launch keys).
    pub mapped: Vec<(MappingTarget, String)>,
    /// The main output's volume in dB.
    pub main_volume_db: f64,
    /// The mixer's crossfader: 0 at A, 1 at B.
    pub main_crossfader: f64,
    /// The main channel's devices, for its strip's list.
    pub main_devices: Vec<StripDevice>,
    /// The metronome: on, its level, its sounds and those it picks from; set by the app.
    pub metronome: suhina_session::MetronomeState,
    /// Where the metronome's click joins the output; set by the app.
    pub click_route: suhina_engine::ClickRoute,
}

impl TrackGrid {
    /// Whether the FX tracks at the end, in no folder or group, stay at the view's edge, in sight
    /// (Settings › Arrangement › FX tracks at end), or scroll with the others.
    pub fn dock(&mut self, dock: bool) {
        let ends = self.columns.iter().rposition(|c| c.kind != ColumnKind::Return || c.parent.is_some() || c.among);
        for (index, column) in self.columns.iter_mut().enumerate() {
            column.docked = dock && ends.is_none_or(|last| index > last);
        }
    }

    /// The first of the buses and FX tracks the scrolling columns end with, before which a gap is
    /// left; `None` with no other track before them.
    pub fn tail(&self) -> Option<TrackId> {
        self.last_run().filter(|c| !c.docked).map(|c| c.track)
    }

    /// The first of the buses and FX tracks the list ends with, docked or not: those in no group that
    /// were not put right after the other tracks. `None` with no other track before them.
    pub fn last_run(&self) -> Option<&Column> {
        let free = |c: &Column| c.parent.is_none() && matches!(c.kind, ColumnKind::Bus | ColumnKind::Return);
        let last = self.columns.iter().rposition(|c| !free(c))?;
        self.columns.iter().skip(last + 1).find(|c| !c.among)
    }

    /// The grid for `project`; with a monitor, slots show what the engine plays and has queued.
    pub fn build(project: &Project, monitor: Option<&LauncherMonitor>) -> Self {
        let scene_count = project.launcher.scenes.len();
        let statuses = monitor.and_then(LauncherMonitor::snapshot);

        let mut columns = Vec::new();
        let mut number = 0;
        for (index, track) in project.tracks.iter().enumerate() {
            let channel = track.channel.and_then(|id| project.channel(id));
            let role = channel.map(|c| c.role);
            if role == Some(ChannelRole::Master) {
                continue;
            }
            let kind = ColumnKind::of(track, role);
            if kind != ColumnKind::Return {
                number += 1;
            }
            let launcher = project.launcher.columns.iter().position(|c| c.track == track.id);
            let status = statuses
                .as_ref()
                .and_then(|columns| columns.iter().find(|column| column.track == track.id))
                .map(|column| column.status);
            let playing = status.and_then(|s| s.playing);
            let queued = status.and_then(|s| s.queued);
            let slots = match (kind, launcher.and_then(|i| project.launcher.columns.get(i))) {
                (ColumnKind::Bus | ColumnKind::Return, _) => Vec::new(),
                (_, None) => {
                    vec![
                        Slot {
                            state: SlotState::Empty,
                            name: String::new(),
                            enabled: true,
                            length: 0.0,
                            launch: None,
                            color: None,
                            clip: None,
                        };
                        scene_count
                    ]
                }
                (_, Some(column)) => (0..scene_count)
                    .map(|scene| {
                        let slot = column.slots.get(scene);
                        let clip = slot.and_then(|s| s.clip.as_ref());
                        let state = match clip {
                            None if slot.is_some_and(|s| s.has_stop) => SlotState::EmptyStop,
                            None => SlotState::Empty,
                            Some(_) if playing == Some(scene) => SlotState::Playing,
                            Some(_) if queued == Some(Queued::Launch(scene)) => SlotState::Queued,
                            Some(_) => SlotState::Stopped,
                        };
                        Slot {
                            state,
                            name: clip
                                .and_then(|c| project.content(c.content))
                                .map(|c| c.name.clone())
                                .unwrap_or_default(),
                            enabled: clip.is_none_or(|c| c.enabled),
                            length: clip.map_or(0.0, |c| c.loop_range.map_or(c.length, |r| r.end - r.start)),
                            launch: clip.map(|c| c.launch),
                            color: clip.and_then(|c| c.color),
                            clip: clip.map(|c| c.id),
                        }
                    })
                    .collect(),
            };
            columns.push(Column {
                docked: false,
                among: track.among_tracks,
                folder: track.is_folder(),
                track: track.id,
                // Its `#` read as its number (#946).
                name: if kind == ColumnKind::Return {
                    track.name.clone()
                } else {
                    suhina_engine::model::names::shown_with_number(&track.name, number)
                },
                color: track_color(track, index),
                kind,
                notes: kind == ColumnKind::Track && track.content.notes,
                launcher,
                slots,
                stop_queued: queued == Some(Queued::Stop),
                mute: channel.is_some_and(|c| c.mute),
                solo: channel.is_some_and(|c| c.solo),
                cue: channel.is_some_and(|c| c.cue),
                armable: kind == ColumnKind::Track && (track.content.notes || track.content.audio),
                armed: false,
                frozen: None,
                recording: None,
                midi_input: track.midi_input.clone(),
                plays_notes: kind == ColumnKind::Track && track.content.notes,
                plays_audio: kind == ColumnKind::Track && track.content.audio,
                audio_input: track.audio_input,
                midi_output: track.midi_output.clone(),
                midi_targets: if kind == ColumnKind::Track && track.content.notes {
                    crate::interaction::menus::midi_targets(project, track.id)
                } else {
                    Vec::new()
                },
                volume_db: channel.map_or(0.0, |c| gain_to_db(c.volume)),
                position: index,
                depth: crate::interaction::nesting::depth(project, track.parent),
                parent: track.parent,
                output: channel
                    .and_then(|c| c.output)
                    .and_then(|id| project.tracks.iter().find(|t| t.channel == Some(id)))
                    .map(|t| t.id),
                output_name: output_name(project, channel),
                pan: channel.map_or(0.0, |c| c.pan),
                sends: match (kind, channel) {
                    (ColumnKind::Return, _) | (_, None) => Vec::new(),
                    (_, Some(channel)) => send_knobs(project, channel),
                },
                devices: channel.map_or_else(Vec::new, |c| strip_devices(&c.devices)),
                crossfade_assign: track.crossfade_assign,
            });
        }

        let scenes = project
            .launcher
            .scenes
            .iter()
            .enumerate()
            .map(|(index, scene)| {
                let with_clips: Vec<&Column> = columns
                    .iter()
                    .filter(|c| {
                        c.slots.get(index).is_some_and(|s| !matches!(s.state, SlotState::Empty | SlotState::EmptyStop))
                    })
                    .collect();
                let playing = !with_clips.is_empty()
                    && with_clips.iter().all(|c| c.slots.get(index).is_some_and(|s| s.state == SlotState::Playing));
                Scene {
                    id: scene.id,
                    number: index + 1,
                    name: scene.name.clone(),
                    tempo_bpm: scene.tempo_bpm,
                    time_signature: scene.time_signature,
                    playing,
                }
            })
            .collect();

        let (running, beat, tempo_bpm) = match monitor {
            Some(m) => (m.running(), m.beat(), m.tempo_bpm()),
            None => (false, 0.0, project.transport.tempo_bpm),
        };
        let beat = if beat.is_finite() { beat.max(0.0) } else { 0.0 };
        let meter = monitor.map_or(
            PlayingMeter { time_signature: project.transport.time_signature, ..PlayingMeter::default() },
            LauncherMonitor::meter,
        );
        let mut mapped: Vec<(MappingTarget, String)> = Vec::new();
        for m in project.controller_mappings.iter().filter(|m| suhina_session::target_exists(project, &m.target)) {
            match mapped.iter_mut().find(|(t, _)| *t == m.target) {
                Some((_, label)) => *label = format!("{label} {}", m.source.label()),
                None => mapped.push((m.target, m.source.label())),
            }
        }
        let mut grid = Self {
            output_targets: output_targets(project),
            send_targets: send_targets(project),
            columns,
            midi_ports: Vec::new(),
            midi_output_ports: Vec::new(),
            output_device: String::new(),
            key_readers: crate::interaction::menus::key_readers(project),
            input_channels: 0,
            scenes,
            control_surfaces: Vec::new(),
            running,
            beat,
            tempo_bpm,
            meter,
            project_meter: project.transport.meter(),
            mapped,
            main_volume_db: project
                .channels
                .iter()
                .find(|c| c.role == ChannelRole::Master)
                .map_or(0.0, |c| gain_to_db(c.volume)),
            main_crossfader: project.crossfader.0,
            main_devices: project
                .channels
                .iter()
                .find(|c| c.role == ChannelRole::Master)
                .map_or_else(Vec::new, |c| strip_devices(&c.devices)),
            metronome: suhina_session::MetronomeState::default(),
            click_route: suhina_engine::ClickRoute::PreFader,
        };
        grid.follow_automation(project);
        grid.dock(true);
        grid
    }

    /// The strips show what automation plays at the playhead, running or stopped: volume and
    /// pan, on returns and Main too (#706, #811).
    fn follow_automation(&mut self, project: &Project) {
        let channel_of = |track: TrackId| {
            let id = project.track(track)?.channel?;
            project.channel(id)
        };
        for column in &mut self.columns {
            let Some(channel) = channel_of(column.track) else { continue };
            let (volume, pan) = played_mixer(channel, self.beat);
            if let Some(volume) = volume {
                column.volume_db = volume;
            }
            if let Some(pan) = pan {
                column.pan = pan;
            }
        }
        if let Some(main) = project.channels.iter().find(|c| c.role == ChannelRole::Master)
            && let (Some(volume), _) = played_mixer(main, self.beat)
        {
            self.main_volume_db = volume;
        }
    }

    /// The time signature playing: the project meter's at the playhead, or the one a launched
    /// scene set.
    pub fn time_signature(&self) -> TimeSignature {
        if self.meter.follows_map {
            self.project_meter.position(self.beat).time_signature
        } else {
            self.meter.time_signature
        }
    }

    /// The bar (counted from 1) the project's signature at the playhead starts from: 1 for the
    /// start signature, the bar of the last change before the playhead otherwise. The control
    /// bar's signature field edits the signature from there.
    pub fn signature_bar(&self) -> u32 {
        self.project_meter
            .changes()
            .take_while(|(_, beat, _)| *beat <= self.beat)
            .last()
            .map_or(1, |(bar, _, _)| bar.saturating_add(1))
    }

    /// The project's signature from [`Self::signature_bar`], what the field edits; it differs
    /// from [`Self::time_signature`] while a launched scene's signature plays.
    pub fn project_time_signature(&self) -> TimeSignature {
        self.project_meter.position(self.beat).time_signature
    }

    /// The keys and notes mapped to `target`, as the mapping mode shows them.
    pub fn mapped_to(&self, target: MappingTarget) -> Option<&str> {
        self.mapped.iter().find(|(t, _)| *t == target).map(|(_, label)| label.as_str())
    }

    /// The transport position as bar.beat.sixteenth, counted from 1.
    pub fn position(&self) -> String {
        let (bar, in_bar) = self.meter.locate(self.beat, &self.project_meter);
        let beat = in_bar.floor() as u64 + 1;
        let sixteenth = ((in_bar.fract()) * 4.0).floor() as u64 + 1;
        format!("{bar}.{beat}.{sixteenth}")
    }
}

/// Label the actual output rather than treating destinations outside the group picker as Main.
pub(crate) fn output_name(project: &Project, channel: Option<&suhina_engine::model::Channel>) -> Option<String> {
    let id = channel?.output?;
    let Some(target) = project.channel(id) else { return Some("Missing output".into()) };
    if target.role == ChannelRole::Master {
        None
    } else if target.mute {
        Some(format!("{} (muted)", target.name))
    } else {
        Some(target.name.clone())
    }
}

/// A gain factor in dB; silence is negative infinity.
pub fn gain_to_db(gain: f64) -> f64 {
    if gain > 0.0 { 20.0 * gain.log10() } else { f64::NEG_INFINITY }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo::demo_project;

    #[test]
    fn routed_outputs_keep_their_names_and_mutes_outside_the_group_picker() {
        let mut project = demo_project();
        let source = project.tracks[0].id;
        let source_channel = project.tracks[0].channel.unwrap();
        let target = project.tracks[1].channel.unwrap();
        project.channel_mut(source_channel).unwrap().output = Some(target);
        for role in [ChannelRole::Regular, ChannelRole::Effect, ChannelRole::Submix] {
            let bus = project.channel_mut(target).unwrap();
            bus.role = role;
            bus.name = "Shared bus".into();
            bus.mute = true;
            let grid = TrackGrid::build(&project, None);
            let column = grid.columns.iter().find(|c| c.track == source).unwrap();
            assert_eq!(column.output_name.as_deref(), Some("Shared bus (muted)"));
            let timeline = crate::arrangement::timeline::Timeline::build(&project, None);
            let lane = timeline.lanes.iter().find(|l| l.track == source).unwrap();
            assert_eq!(lane.output_name, column.output_name);
        }
        project.tracks.retain(|t| t.channel != Some(target));
        let channel = project.channel(source_channel);
        assert_eq!(output_name(&project, channel).as_deref(), Some("Shared bus (muted)"));
        project.channel_mut(target).unwrap().mute = false;
        assert_eq!(output_name(&project, project.channel(source_channel)).as_deref(), Some("Shared bus"));
        project.channel_mut(target).unwrap().role = ChannelRole::Master;
        assert_eq!(output_name(&project, project.channel(source_channel)), None);
    }

    #[test]
    fn shared_groups_have_send_controls_without_a_duplicate_return_column() {
        let mut p = demo_project();
        let source = p.tracks[0].id;
        let target_track = p.tracks[1].id;
        let target = p.tracks[1].channel.unwrap();
        p.channel_mut(target).unwrap().role = ChannelRole::Submix;
        p.channel_of_track_mut(source).unwrap().sends.push(suhina_engine::model::Send {
            target,
            level: 0.5,
            pre_fader: false,
        });
        let grid = TrackGrid::build(&p, None);
        assert_eq!(grid.columns.iter().filter(|c| c.track == target_track).count(), 1);
        assert_eq!(grid.columns.iter().find(|c| c.track == target_track).unwrap().kind, ColumnKind::Group);
        assert!(
            grid.columns.iter().find(|c| c.track == source).unwrap().sends.iter().any(|s| s.target == target_track)
        );
        let timeline = crate::arrangement::timeline::Timeline::build(&p, None);
        assert!(
            timeline.lanes.iter().find(|l| l.track == source).unwrap().sends.iter().any(|s| s.target == target_track)
        );
    }

    #[test]
    fn tracks_come_first_then_returns() {
        let grid = TrackGrid::build(&demo_project(), None);
        let kinds: Vec<ColumnKind> = grid.columns.iter().map(|c| c.kind).collect();
        assert_eq!(
            kinds,
            [
                ColumnKind::Track,
                ColumnKind::Track,
                ColumnKind::Track,
                ColumnKind::Track,
                ColumnKind::Return,
                ColumnKind::Return
            ]
        );
        assert!(grid.columns.iter().all(|c| c.kind == ColumnKind::Return || c.slots.len() == grid.scenes.len()));
        assert!(grid.columns.iter().filter(|c| c.kind == ColumnKind::Return).all(|c| c.slots.is_empty()));
    }

    #[test]
    fn slots_without_an_engine_are_stopped_or_empty() {
        let grid = TrackGrid::build(&demo_project(), None);
        let drums = &grid.columns[0];
        assert_eq!(drums.slots[0].state, SlotState::Stopped);
        assert_eq!(drums.slots[0].name, "Beat A");
        assert!(
            grid.columns
                .iter()
                .flat_map(|c| &c.slots)
                .all(|s| matches!(s.state, SlotState::Stopped | SlotState::Empty | SlotState::EmptyStop))
        );
        assert!(!grid.running);
        assert!(grid.scenes.iter().all(|s| !s.playing));
    }

    #[test]
    fn stopped_strips_show_the_automation_at_the_playhead() {
        use suhina_engine::model::{AutomationLane, AutomationPoint};
        let mut project = demo_project();
        let channel = project.tracks[0].channel.unwrap();
        project.channel_mut(channel).unwrap().automation.push(AutomationLane {
            param: "pan".into(),
            points: vec![AutomationPoint::new(0.0, 1.0)].into(),
            enabled: true,
        });
        let grid = TrackGrid::build(&project, None);
        assert!(!grid.running);
        assert_eq!(grid.columns[0].pan, 1.0, "stopped (#811)");
    }

    #[test]
    fn mixer_values_are_in_db() {
        let grid = TrackGrid::build(&demo_project(), None);
        assert!((grid.columns[0].volume_db - 0.0).abs() < 1e-9);
        assert!((gain_to_db(0.5) - -6.0206).abs() < 1e-3);
        assert_eq!(gain_to_db(0.0), f64::NEG_INFINITY);
    }

    #[test]
    fn position_counts_bars_beats_and_sixteenths_from_one() {
        let grid = TrackGrid { beat: 5.5, ..TrackGrid::default() };
        assert_eq!(grid.position(), "2.2.3");
        let start = TrackGrid::default();
        assert_eq!(start.position(), "1.1.1");
        // 4/4 for bar 1, then 3/4: beat 8.5 is in bar 3, on its second beat.
        use suhina_engine::model::{TimeSignature, TimeSignatureChange};
        let changes = [TimeSignatureChange { bar: 1, time_signature: TimeSignature { numerator: 3, denominator: 4 } }];
        let meter = Meter::new(TimeSignature { numerator: 4, denominator: 4 }, &changes);
        let changing = TrackGrid { beat: 8.5, project_meter: meter, ..TrackGrid::default() };
        assert_eq!(changing.position(), "3.2.3");
        assert_eq!(changing.time_signature(), TimeSignature { numerator: 3, denominator: 4 });
        // The 3/4 starts at bar 2 (beat 4); before it the start signature, from bar 1.
        assert_eq!(changing.signature_bar(), 2);
        let before = TrackGrid { beat: 3.5, ..changing.clone() };
        assert_eq!(before.signature_bar(), 1);
        assert_eq!(before.project_time_signature(), TimeSignature { numerator: 4, denominator: 4 });
    }
}
