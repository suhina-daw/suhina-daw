// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! What the Arrangement view shows, derived from the project and the engine's monitor: one lane
//! per track with its clips placed in beats, and marks for the notes inside each clip. Pure data,
//! like [`crate::interaction::grid`].

use std::sync::Arc;
use suhina_engine::LauncherMonitor;

use suhina_engine::model::{
    ChannelRole, Clip, ClipContent, ClipId, FadeCurve, LaneData, LoopRange, Meter, Project, Rgb, TimeSignature, TrackId,
};

use crate::interaction::grid::{ColumnKind, gain_to_db, track_color};
use crate::interaction::nesting::depth;
use crate::kit::waveform::Waveforms;

/// Note marks drawn per clip at most; the rest are left out.
const MAX_MARKS: usize = 4096;

#[derive(Debug, Clone, PartialEq)]
pub struct NoteMark {
    /// Beats from the clip's start.
    pub start: f64,
    pub length: f64,
    pub key: u8,
}

/// How an audio clip reads its file: which file, and the file position at each clip beat.
#[derive(Debug, Clone, PartialEq)]
pub struct AudioView {
    /// The region's pool key (`AudioRegion::pool_key`), the key of the decoded audio and its waveform.
    pub file: String,
    /// Where the clip starts in its content, in beats, and its loop.
    pub offset: f64,
    pub loop_range: Option<(f64, f64)>,
    /// Warped clips follow project beats even when there are no usable markers.
    pub warped: bool,
    /// Warp markers as (beat, seconds), sorted; with fewer than two, a fixed rate.
    pub markers: Vec<(f64, f64)>,
    pub seconds_per_beat: f64,
    /// Clip beats per project beat (transpose on an unwarped clip).
    pub rate: f64,
    pub gain_db: f64,
    /// The clip's gain envelope: points of a content beat and dB from the gain, in beat order
    /// (ADR 0035).
    pub envelope: Vec<suhina_engine::model::GainPoint>,
}

impl AudioView {
    /// The tempo the clip's audio is warped from, by its first and last warp markers: what
    /// `clip.setTempo` scales it from. `None` without two rising markers (unwarped audio).
    pub fn tempo(&self) -> Option<f64> {
        let (Some(first), Some(last)) = (self.markers.first(), self.markers.last()) else { return None };
        let (beats, seconds) = (last.0 - first.0, last.1 - first.1);
        let bpm = beats / seconds * 60.0;
        (beats > 0.0 && seconds > 0.0 && bpm.is_finite()).then_some(bpm)
    }

    /// The file position, in seconds, `elapsed` playback beats after the clip starts, as the
    /// engine plays it. Before the start (`elapsed` below 0: the earlier passes a drag of a
    /// looping clip's left edge reaches) as `clip.trim` makes them: back inside the loop from an
    /// offset in it, straight back to the content's start from an intro, the loop before that.
    pub fn seconds(&self, elapsed: f64) -> f64 {
        let mut beat = self.offset + elapsed * self.rate;
        if let Some((start, end)) = self.loop_range.filter(|(s, e)| e > s)
            && (beat >= end || beat < 0.0 || (self.offset >= start && beat < start))
        {
            beat = start + (beat - start).rem_euclid(end - start);
        }
        if self.markers.len() < 2 {
            return beat * self.seconds_per_beat;
        }
        let last = self.markers.len() - 1;
        let i = self.markers.iter().position(|(b, _)| *b > beat).unwrap_or(self.markers.len()).clamp(1, last);
        match (self.markers.get(i - 1), self.markers.get(i)) {
            (Some(&(b0, s0)), Some(&(b1, s1))) if b1 > b0 => s0 + (beat - b0) * (s1 - s0) / (b1 - b0),
            (Some(&(_, s0)), _) => s0,
            _ => 0.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ClipBox {
    /// Which clip it is: commands name it by this id, so a selection or a drag keeps naming the
    /// same clip when others move (ADR 0025).
    pub id: ClipId,
    /// Where it is on the track now, in start order, as `project.clips` counts it.
    pub index: usize,
    pub start: f64,
    pub length: f64,
    pub name: String,
    pub enabled: bool,
    pub audio: bool,
    /// Fade-in and fade-out, in beats (`clip.setFades`).
    pub fade_in: f64,
    pub fade_out: f64,
    /// The fades' shapes and curves.
    pub fade_in_curve: FadeCurve,
    pub fade_out_curve: FadeCurve,
    /// For an audio clip, how to draw its waveform.
    pub audio_view: Option<AudioView>,
    pub notes: Vec<NoteMark>,
    /// Where a looping clip starts another pass through its loop, in beats from its start: the
    /// clip marks each with a continuous vertical line and a small top notch (#700).
    pub seams: Vec<f64>,
    /// Loop source timing, retained for right-edge previews beyond the committed length.
    pub loop_range: Option<LoopRange>,
    pub offset: f64,
    /// The sub-row the clip is drawn in, and how many the lane has: more than one where clips
    /// overlap (stacked), so each stays visible.
    pub row: usize,
    pub rows: usize,
    /// How early the clip's left edge can go: where its content starts (the song's start for a
    /// looping clip), as `clip.trim` allows.
    pub earliest_start: f64,
    /// How late its right edge can go: where its audio ends, for an audio clip that does not
    /// loop; `None` when it can go on (a MIDI or looping clip).
    pub latest_end: Option<f64>,
    /// The color it shows: its own, or its track's.
    pub color: Rgb,
    /// What the clip is known by from one build to the next (its content, its start and its id),
    /// so a stacked clip keeps its sub-row when another goes. The id tells apart two clips that
    /// play the same content from the same beat (an import's doubled placements): with the
    /// content and the start alone they shared one entry and swapped rows on every build.
    pub stack_key: (u32, u64, u32),
    /// The number on its track (from 1) of the take it was comped from, for a part of a comp: it
    /// is named and colored after that take (#989).
    pub take: Option<usize>,
    /// The name of the ARA plug-in it plays through: its channel's clip host it names (#990, ADR
    /// 0033 › Amendment: several ARA plug-ins on a track).
    pub ara: Option<String>,
    /// The spec of that ARA plug-in, as the clip's menu compares it with the installed ones; set
    /// by the window from the session.
    pub ara_spec: Option<String>,
    /// A linked copy: its content is linked and another arrangement clip plays it too (#1414).
    pub linked: bool,
    /// What its content holds (its lanes and length), so clips that play the same notes or
    /// audio can be offered Link; 0 for a content that is missing.
    pub material: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Lane {
    /// Presentation-only parent: no audio controls or routing of its own.
    pub folder: bool,
    pub track: TrackId,
    pub name: String,
    pub color: Rgb,
    pub kind: ColumnKind,
    /// The track plays notes: a double-click on an empty spot of its lane makes a MIDI clip.
    pub notes: bool,
    /// How many groups the track is inside, and the one it is directly in.
    pub depth: usize,
    pub parent: Option<TrackId>,
    /// The track's place in the project's track order, as `track.move` counts it.
    pub position: usize,
    pub mute: bool,
    pub solo: bool,
    /// Also heard on the cue output (`track.setCue`).
    pub cue: bool,
    /// The track plays notes, so it can be armed (ADR 0017), and whether it is: the session
    /// knows, not the project, so [`Timeline::build`] leaves it false.
    pub armable: bool,
    pub armed: bool,
    /// How far the track's freeze is, `None` when it is not frozen; set by the app.
    pub frozen: Option<suhina_session::FreezeState>,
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
    pub pan: f64,
    /// The track's sends, one per return track in track order (none on a return), as the
    /// Launcher view's strip has them.
    pub sends: Vec<crate::interaction::grid::SendKnob>,
    /// The group track this track plays into; `None` is the main output.
    pub output: Option<TrackId>,
    /// The actual non-main output, including routes outside the group picker.
    pub output_name: Option<String>,
    /// The track plays launched clips instead of its arrangement clips.
    pub overrides: bool,
    pub clips: Vec<ClipBox>,
}

/// A marker on the timeline, as the marker row under the ruler draws it.
#[derive(Debug, Clone, PartialEq)]
pub struct MarkerFlag {
    /// Index in beat order, as `marker.move` and `project.markers` count it.
    pub index: usize,
    pub beat: f64,
    pub name: String,
}

/// The arrangement's loop region, as the loop brace row under the ruler draws it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LoopBrace {
    pub start: f64,
    pub end: f64,
    /// Playback repeats it.
    pub enabled: bool,
}

/// The sub-row each stacked clip was put in, by track and [`ClipBox::stack_key`], with the span
/// it had: the next build keeps it there, and a new clip inside that span (a split's parts) takes
/// that row.
pub type StackRows = std::collections::HashMap<(TrackId, (u32, u64, u32)), (usize, f64, f64)>;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Timeline {
    /// Current recording spans supplied by the session, not committed editable clips.
    pub recording_spans: Vec<(TrackId, f64, f64)>,
    /// Tracks in project order, then return tracks.
    pub lanes: Vec<Lane>,
    /// The sub-row each stacked clip was put in, by track and [`ClipBox::stack_key`]: the next
    /// build keeps them there, so deleting one clip of a stack leaves the others where they are.
    pub stack_rows: StackRows,
    /// The MIDI input ports there are, for the tracks' MIDI inputs; set by the app.
    pub midi_ports: Vec<String>,
    /// The MIDI output ports there are, for MIDI To.
    pub midi_output_ports: Vec<String>,
    /// The devices that read a key (sidechain), for the tracks' Sidechain to menus.
    pub key_readers: Vec<crate::interaction::menus::KeyReader>,
    /// The channels of the audio input device open now (0 when none is); set by the app.
    pub input_channels: u16,
    /// The main channel's volume, if the project has one.
    pub main_volume_db: Option<f64>,
    /// The project's swing, 0 to 1, for the swing slider beside Resize all (#1221).
    pub swing: f64,
    /// Where the last clip ends, in beats.
    pub end: f64,
    pub bar_beats: f64,
    /// Bars through the time-signature changes; the ruler numbers bars with it.
    pub meter: Meter,
    /// Tempo and time-signature changes, as the ruler marks them (`docs/spec/tempo-map.md` ›
    /// The Arrangement).
    pub marks: Vec<RulerMark>,
    pub running: bool,
    /// The playhead, in beats from the start.
    pub beat: f64,
    /// The play start marker: where the transport starts, in beats.
    pub start_beat: f64,
    /// Where a seek from the ruler goes while it waits for its launch boundary (#657).
    pub pending_jump: Option<f64>,
    /// The arrangement's markers, in beat order.
    pub markers: Vec<MarkerFlag>,
    /// The loop region, when the project has one (on or off).
    pub loop_brace: Option<LoopBrace>,
    /// Any lane's track plays launched clips instead of its arrangement clips: the
    /// arrangement view dims its lanes and shows Back to arrangement.
    pub overrides: bool,
    /// Waveforms of the project's audio files, set by the app once they are decoded.
    pub waveforms: Arc<Waveforms>,
    /// The notes ARA plug-ins found in audio clips, by clip, set by the app every frame (#720).
    pub ara_notes: std::collections::HashMap<ClipId, suhina_session::ClipNotes>,
    /// The plug-in catalog revision the clips' `ara_spec` fields were filled from.
    pub ara_specs_revision: Option<u64>,
    /// What an ARA plug-in is doing with a track's audio clips, by track: its name, and how far
    /// its analysis has come (`None` while it loads).
    pub ara_activity: std::collections::HashMap<TrackId, (String, Option<f32>)>,
    /// The project's tempo map in seconds, for the waveform and the notes above it.
    pub tempo: Option<suhina_engine::model::TempoMap>,
    /// The parameters each track's automation lanes can show, with their points.
    pub automation: crate::arrangement::automation_lanes::Params,
    /// The take lanes under tracks that recorded into the arrangement (`docs/spec/recording.md` ›
    /// Take lanes), in the order they were recorded.
    pub takes: Vec<TakeRow>,
    /// The takes recording into the arrangement now, set by the app every frame (#909).
    pub live_takes: Vec<suhina_session::LiveTake>,
    /// The cuts between parts of two takes, drawn with their crossfades.
    pub comp_cuts: Vec<CompCut>,
}

/// A cut between parts of two takes on a track.
#[derive(Debug, Clone, PartialEq)]
pub struct CompCut {
    pub track: TrackId,
    /// The part before the cut.
    pub left: ClipId,
    /// The part after the cut.
    pub right: ClipId,
    pub beat: f64,
    /// The crossfade's whole length, in beats.
    pub length: f64,
    /// How both its fades are bent, -1 to 1.
    pub curve: f64,
    /// The longest it can be beside the parts' other fades, in beats.
    pub room: f64,
    /// Beats a minute, to say its length in milliseconds.
    pub bpm: f64,
}

/// A take lane under a track.
#[derive(Debug, Clone, PartialEq)]
pub struct TakeRow {
    pub track: TrackId,
    pub number: usize,
    pub name: String,
    pub clips: Vec<ClipBox>,
    /// Its color: its own, or the palette's in turn ([`take_color`]).
    pub color: Rgb,
    /// The spans of it that are on the track (start, end in beats): drawn lit, the rest dimmed
    /// (#989).
    pub used: Vec<(f64, f64)>,
}

/// The color of a track's take `number` (from 1) while it has none of its own: the palette's
/// colors in turn, three apart so neighbouring takes differ (#953).
pub fn take_color(number: usize) -> Rgb {
    let swatches = crate::interaction::color_picker::swatches();
    swatches[number.saturating_mul(3) % swatches.len()]
}

/// A take as it is shown: its track's name and its own, "Bass Take 2" (#989), so a renamed
/// track's takes follow it.
fn take_name(project: &Project, take: &suhina_engine::model::TakeLane) -> String {
    format!("{} {}", project.shown_track_name(take.track), take.name)
}

/// The number on its track (from 1), name and color of piece `piece` of take `index` of
/// `arrangement.takes`: the piece's own color, else the take's, else the palette's in turn.
fn take_of(project: &Project, index: usize, piece: usize) -> Option<(usize, String, Rgb)> {
    let take = project.arrangement.takes.get(index)?;
    let number = project.arrangement.takes.iter().take(index + 1).filter(|t| t.track == take.track).count();
    let color = take.clips.get(piece).and_then(|c| c.color).or(take.color).unwrap_or_else(|| take_color(number));
    Some((number, take_name(project, take), color))
}

/// How many take lanes a track needs before they are shown.
pub const TAKES_SHOWN_FROM: usize = 1;

impl Lane {
    /// Where the track sits in the track list.
    pub fn place(&self) -> crate::interaction::nesting::Place {
        crate::interaction::nesting::Place {
            track: self.track,
            parent: self.parent,
            depth: self.depth,
            position: self.position,
            group: self.kind == ColumnKind::Group,
        }
    }
}

/// A change marked on the ruler: where it is and what it says ("140 bpm", "→ 140 bpm" for a ramp,
/// "3/4"); a tempo and a signature change on one beat share one mark.
#[derive(Debug, Clone, PartialEq)]
pub struct RulerMark {
    pub beat: f64,
    pub text: String,
    /// The bar (counted from 0) of the time-signature change marked here, which a drag of the
    /// mark moves; `None` for a mark of a tempo change only.
    pub signature_bar: Option<u32>,
}

/// The bar line nearest `beat` (its bar counted from 0), the signature from there and whether a
/// time-signature change starts on it: where the ruler's menu sets a signature and a dragged
/// signature change lands (`docs/spec/tempo-map.md` › Editing in the window).
pub fn bar_line_near(meter: &Meter, beat: f64) -> (u32, TimeSignature, bool) {
    let beat = if beat.is_finite() { beat.max(0.0) } else { 0.0 };
    let at = meter.position(beat);
    let bar = if beat - at.bar_start > at.bar_beats / 2.0 { at.bar.saturating_add(1) } else { at.bar };
    let time_signature = meter.position(meter.bar_start(bar)).time_signature;
    let changed = bar > 0 && meter.changes().any(|(b, _, _)| b == bar);
    (bar, time_signature, changed)
}

/// The ruler's marks for `project`'s tempo and time-signature changes, in beat order.
fn ruler_marks(project: &Project, meter: &Meter) -> Vec<RulerMark> {
    let bpm = |bpm: f64| {
        let rounded = (bpm * 100.0).round() / 100.0;
        if rounded.fract() == 0.0 { format!("{rounded:.0} bpm") } else { format!("{rounded} bpm") }
    };
    let tempo = project
        .transport
        .tempo_changes
        .iter()
        .filter(|p| p.beat.is_finite() && p.beat > 0.0)
        .map(|p| (p.beat, if p.ramp { format!("→ {}", bpm(p.bpm)) } else { bpm(p.bpm) }, None));
    let signatures =
        meter.changes().map(|(bar, beat, ts)| (beat, format!("{}/{}", ts.numerator, ts.denominator), Some(bar)));
    let mut all: Vec<(f64, String, Option<u32>)> = tempo.chain(signatures).collect();
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut marks: Vec<RulerMark> = Vec::new();
    for (beat, text, signature_bar) in all {
        match marks.last_mut() {
            Some(last) if last.beat == beat => {
                last.text.push_str("  ");
                last.text.push_str(&text);
                last.signature_bar = last.signature_bar.or(signature_bar);
            }
            _ => marks.push(RulerMark { beat, text, signature_bar }),
        }
    }
    marks
}

impl Timeline {
    pub(crate) fn playback_time(&self, clip: &ClipBox, start: f64) -> suhina_session::PlaybackTime<'_> {
        clip.audio_view.as_ref().map_or_else(Default::default, |audio| {
            suhina_session::PlaybackTime::arrangement(start, audio.warped, self.tempo.as_ref())
        })
    }

    pub fn build(project: &Project, monitor: Option<&LauncherMonitor>) -> Self {
        Self::build_after(project, monitor, &std::collections::HashMap::new())
    }

    /// [`Timeline::build`], with the sub-rows the previous build gave stacked clips kept.
    pub fn build_after(project: &Project, monitor: Option<&LauncherMonitor>, rows_before: &StackRows) -> Self {
        let mut stack_rows = std::collections::HashMap::new();
        let ts = project.transport.time_signature;
        let bar_beats =
            if ts.denominator == 0 { 4.0 } else { f64::from(ts.numerator.max(1)) * 4.0 / f64::from(ts.denominator) };
        let meter = project.transport.meter();
        let marks = ruler_marks(project, &meter);
        let mut lanes = Vec::new();
        let mut returns = Vec::new();
        let return_tracks: Vec<&suhina_engine::model::Track> = project
            .tracks
            .iter()
            .filter(|t| {
                let channel = t.channel.and_then(|id| project.channel(id));
                channel.is_some_and(|c| {
                    c.role == ChannelRole::Effect
                        || (c.role == ChannelRole::Submix
                            && project
                                .channels
                                .iter()
                                .any(|source| source.sends.iter().any(|send| send.target == c.id)))
                })
            })
            .collect();
        let mut number = 0;
        for (position, track) in project.tracks.iter().enumerate() {
            let channel = track.channel.and_then(|id| project.channel(id));
            let kind = match channel.map(|c| c.role) {
                Some(ChannelRole::Master) => continue,
                Some(ChannelRole::Effect) => ColumnKind::Return,
                Some(ChannelRole::Submix) => ColumnKind::Group,
                None if track.is_folder() => ColumnKind::Group,
                _ => ColumnKind::Track,
            };
            if kind != ColumnKind::Return {
                number += 1;
            }
            let lane_color = track_color(track, position);
            let clips = project
                .arrangement
                .lanes
                .iter()
                .find(|l| l.track == Some(track.id))
                .map(|lane| {
                    lane.clips
                        .iter()
                        .enumerate()
                        .map(|(index, clip)| {
                            let mut shown = clip_box(project, track.id, clip, index, lane_color);
                            // A part of a comp: named and colored after its take (#989).
                            if let Some((number, name, color)) =
                                project.comp_piece(track.id, clip).and_then(|(i, piece)| take_of(project, i, piece))
                            {
                                shown.take = Some(number);
                                shown.name = name;
                                shown.color = clip.color.unwrap_or(color);
                            }
                            shown
                        })
                        .collect()
                })
                .unwrap_or_default();
            let clips = sub_rows(clips, track.id, rows_before, &mut stack_rows);
            let lane = Lane {
                folder: track.is_folder(),
                track: track.id,
                // Its `#` read as its number (#946).
                name: if kind == ColumnKind::Return {
                    track.name.clone()
                } else {
                    suhina_engine::model::names::shown_with_number(&track.name, number)
                },
                color: track_color(track, position),
                kind,
                notes: kind == ColumnKind::Track && track.content.notes,
                depth: depth(project, track.parent),
                parent: track.parent,
                position,
                mute: channel.is_some_and(|c| c.mute),
                solo: channel.is_some_and(|c| c.solo),
                cue: channel.is_some_and(|c| c.cue),
                armable: kind == ColumnKind::Track && (track.content.notes || track.content.audio),
                armed: false,
                frozen: None,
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
                pan: channel.map_or(0.0, |c| c.pan),
                sends: match (kind, channel) {
                    (ColumnKind::Return, _) | (_, None) => Vec::new(),
                    (_, Some(channel)) => return_tracks
                        .iter()
                        .map(|r| {
                            let send = channel.sends.iter().find(|s| Some(s.target) == r.channel);
                            crate::interaction::grid::SendKnob {
                                target: r.id,
                                name: r.name.clone(),
                                level_db: send.map_or(f64::NEG_INFINITY, |s| gain_to_db(s.level)),
                                pre_fader: send.is_some_and(|s| s.pre_fader),
                            }
                        })
                        .collect(),
                },
                output: channel
                    .and_then(|c| c.output)
                    .and_then(|id| project.tracks.iter().find(|t| t.channel == Some(id)))
                    .map(|t| t.id),
                output_name: crate::interaction::grid::output_name(project, channel),
                overrides: false,
                clips,
            };
            if kind == ColumnKind::Return { returns.push(lane) } else { lanes.push(lane) }
        }
        lanes.extend(returns);
        // Linked copies (#1414): a content marked linked that two or more arrangement clips play.
        if project.contents.iter().any(|c| c.linked) {
            let mut plays: std::collections::HashMap<u32, usize> = std::collections::HashMap::new();
            for clip in project.arrangement.lanes.iter().flat_map(|l| &l.clips) {
                *plays.entry(clip.content.0).or_default() += 1;
            }
            for clip in lanes.iter_mut().flat_map(|l: &mut Lane| &mut l.clips) {
                let content = clip.stack_key.0;
                clip.linked = project.content(suhina_engine::model::ContentId(content)).is_some_and(|c| c.linked)
                    && plays.get(&content).is_some_and(|n| *n > 1);
            }
        }
        let markers: Vec<MarkerFlag> = project
            .arrangement
            .markers
            .iter()
            .enumerate()
            .filter(|(_, m)| m.is_valid())
            .map(|(index, m)| MarkerFlag { index, beat: m.beat, name: m.name.clone() })
            .collect();
        let transport = &project.transport;
        let loop_brace = transport.loop_range.filter(|r| r.is_valid_region()).map(|r| LoopBrace {
            start: r.start,
            end: r.end,
            enabled: transport.loop_enabled,
        });
        // The timeline reaches past the last marker and the loop end too, so every marker can be scrolled to.
        let end = lanes
            .iter()
            .flat_map(|l| &l.clips)
            .map(|c| c.start + c.length)
            .chain(markers.iter().map(|m| m.beat))
            .chain(loop_brace.map(|l| l.end))
            .fold(0.0, f64::max);
        let main_volume_db =
            project.channels.iter().find(|c| c.role == ChannelRole::Master).map(|c| gain_to_db(c.volume));
        let takes = take_rows(project);
        let comp_cuts = comp_cuts(project);
        let mut timeline = Self {
            recording_spans: Vec::new(),
            stack_rows,
            ara_notes: std::collections::HashMap::new(),
            ara_specs_revision: None,
            ara_activity: std::collections::HashMap::new(),
            tempo: Some(project.transport.tempo_map(1.0)),
            midi_ports: Vec::new(),
            midi_output_ports: Vec::new(),
            key_readers: crate::interaction::menus::key_readers(project),
            input_channels: 0,
            lanes,
            main_volume_db,
            swing: project.transport.swing,
            end,
            bar_beats,
            meter,
            marks,
            running: false,
            beat: 0.0,
            start_beat: 0.0,
            pending_jump: None,
            markers,
            loop_brace,
            overrides: false,
            waveforms: Arc::default(),
            automation: crate::arrangement::automation_lanes::Params::build(project),
            takes,
            live_takes: Vec::new(),
            comp_cuts,
        };
        timeline.follow(monitor);
        timeline
    }

    /// Takes the transport, playhead and play start marker from the engine, leaving the rest as
    /// it was built.
    /// The headers show what automation plays at the playhead, running or stopped, the project's
    /// values where nothing is automated: volume and pan, on returns and Main too (#706, #811).
    /// Called every frame, after [`Timeline::follow`].
    pub fn follow_automation(&mut self, project: &Project) {
        let channel_of = |track: TrackId| {
            let id = project.track(track)?.channel?;
            project.channel(id)
        };
        for lane in &mut self.lanes {
            let Some(channel) = channel_of(lane.track) else { continue };
            let (volume, pan) = crate::interaction::grid::played_mixer(channel, self.beat);
            lane.volume_db = volume.unwrap_or_else(|| gain_to_db(channel.volume));
            lane.pan = pan.unwrap_or(channel.pan);
        }
        if let Some(main) = project.channels.iter().find(|c| c.role == ChannelRole::Master) {
            let played = crate::interaction::grid::played_mixer(main, self.beat).0;
            self.main_volume_db = Some(played.unwrap_or_else(|| gain_to_db(main.volume)));
        }
    }

    /// While a volume or pan lane is dragged, its header shows what the line as it is dragged
    /// plays at the playhead, before the command is in; while a range is painted on it, the line's
    /// value at the range's moving edge (#811). Called after
    /// [`Timeline::follow_automation`].
    pub fn follow_drag(&mut self, dragged: Option<&crate::arrangement::automation_lanes::Dragged>) {
        use suhina_engine::model::automation::{PAN, Plain, VOLUME, VolumeTaper, value_at};
        let Some(dragged) = dragged.filter(|d| d.key.device.is_none()) else { return };
        let beat = dragged.at.unwrap_or(self.beat);
        if dragged.key.param == VOLUME {
            let Some(db) = value_at(&dragged.points, beat, false, &VolumeTaper).map(gain_to_db) else { return };
            if dragged.track == TrackId::MAIN {
                if self.main_volume_db.is_some() {
                    self.main_volume_db = Some(db);
                }
            } else {
                self.lanes.iter_mut().filter(|l| l.track == dragged.track).for_each(|l| l.volume_db = db);
            }
        } else if dragged.key.param == PAN
            && let Some(pan) = value_at(&dragged.points, beat, false, &Plain)
        {
            self.lanes.iter_mut().filter(|l| l.track == dragged.track).for_each(|l| l.pan = pan);
        }
    }

    pub fn follow(&mut self, monitor: Option<&LauncherMonitor>) {
        let (running, beat, start) = monitor.map_or((false, 0.0, 0.0), |m| (m.running(), m.beat(), m.start_beat()));
        let beats = |b: f64| if b.is_finite() { b.max(0.0) } else { 0.0 };
        self.running = running;
        self.beat = beats(beat);
        self.start_beat = beats(start);
        self.pending_jump = monitor.and_then(LauncherMonitor::pending_jump).filter(|_| running);
        let statuses = monitor.and_then(LauncherMonitor::snapshot);
        // Which tracks play launched clips instead of their arrangement clips: their lanes
        // dim, and the arrangement shows Back to arrangement while any does. A frame whose
        // publication was incomplete keeps the last complete state.
        if let Some(columns) = statuses {
            for lane in &mut self.lanes {
                lane.overrides = columns
                    .iter()
                    .find(|column| column.track == lane.track)
                    .is_some_and(|column| column.status.overrides_arrangement);
            }
            self.overrides = self.lanes.iter().any(|l| l.overrides);
        }
    }
}

/// Which groups the Arrangement view has folded, and the track each folded group's row stands in
/// for (`docs/spec/arrangement-editing.md` › Folded groups). View state: a project does not keep
/// it, so opening a project shows every group open.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Folds {
    /// The groups whose tracks are folded away.
    folded: Vec<TrackId>,
    /// What each of them shows, in the same order: the track whose clips and color its row
    /// takes. Worked out by [`Folds::reconcile`], never set by a click.
    shown: Vec<(TrackId, TrackId)>,
}

impl Folds {
    /// Whether `group`'s tracks are folded away.
    pub fn is_folded(&self, group: TrackId) -> bool {
        self.folded.contains(&group)
    }

    /// The track the folded `group`'s row shows; `None` while the group is open.
    pub fn shown(&self, group: TrackId) -> Option<TrackId> {
        self.shown.iter().find(|(g, _)| *g == group).map(|(_, track)| *track)
    }

    /// Folds `group`'s tracks away, or opens the group again.
    pub fn toggle(&mut self, group: TrackId) {
        match self.folded.iter().position(|g| *g == group) {
            Some(at) => {
                self.folded.remove(at);
            }
            None => self.folded.push(group),
        }
    }

    /// The folded groups as a set, for the views that share them (the Launcher view's columns,
    /// the track list's drop targets).
    pub fn groups(&self) -> std::collections::BTreeSet<TrackId> {
        self.folded.iter().copied().collect()
    }

    /// Folds exactly `groups`: what another view folded or opened. Groups folded already keep
    /// their place; what each shows is worked out again by [`Folds::reconcile`].
    pub fn set_groups(&mut self, groups: &std::collections::BTreeSet<TrackId>) {
        self.folded.retain(|g| groups.contains(g));
        for group in groups {
            self.fold(*group);
        }
    }

    /// Folds `group`'s tracks away, as the group a Stems file arrives in does.
    pub fn fold(&mut self, group: TrackId) {
        if !self.is_folded(group) {
            self.folded.push(group);
        }
    }

    /// Brings the folds in line with the project: groups it no longer has are forgotten (a group
    /// whose tracks are all gone stops being folded), and every folded group shows `targeted`
    /// while that is one of its own tracks, else the first track inside it.
    pub fn reconcile(&mut self, project: &Project, targeted: Option<TrackId>) {
        self.folded.retain(|group| first_inside(project, *group).is_some());
        self.shown = self
            .folded
            .iter()
            .filter_map(|group| {
                let first = first_inside(project, *group)?;
                let show = targeted.filter(|track| holds(project, *group, *track)).unwrap_or(first);
                Some((*group, show))
            })
            .collect();
    }
}

/// The first track inside `group` in project order, when the project has one.
fn first_inside(project: &Project, group: TrackId) -> Option<TrackId> {
    project.tracks.iter().find(|t| t.parent == Some(group)).map(|t| t.id)
}

/// Whether `track` is inside `group`: one of its own tracks, or of a group inside it. A broken
/// parent chain stops the walk.
fn holds(project: &Project, group: TrackId, track: TrackId) -> bool {
    let mut parent = project.track(track).and_then(|t| t.parent);
    let mut hops = 0;
    while let Some(id) = parent {
        if id == group {
            return true;
        }
        hops += 1;
        if hops > project.tracks.len() {
            break;
        }
        parent = project.track(id).and_then(|t| t.parent);
    }
    false
}

/// How many lanes follow the lane at `index` inside it. A project keeps a group's tracks next to
/// the group, so that run is its family.
pub(crate) fn inside_lanes<T: std::borrow::Borrow<Lane>>(lanes: &[T], index: usize) -> usize {
    let depth = lanes.get(index).map_or(0, |l| l.borrow().depth);
    lanes.iter().skip(index.saturating_add(1)).take_while(|l| l.borrow().depth > depth).count()
}

/// The cuts where audio parts of two takes meet on a track, which crossfade (#1078).
fn comp_cuts(project: &Project) -> Vec<CompCut> {
    let bpm = project.transport.tempo_bpm;
    let mut cuts = Vec::new();
    for lane in &project.arrangement.lanes {
        let Some(track) = lane.track else { continue };
        if !project.arrangement.takes.iter().any(|t| t.track == track) {
            continue;
        }
        for left in &lane.clips {
            let beat = left.start + left.length;
            let Some(right) = lane.clips.iter().find(|c| c.id != left.id && (c.start - beat).abs() < 1e-6) else {
                continue;
            };
            let (from, to) = (project.comp_source(track, left), project.comp_source(track, right));
            // Notes do not fade, so only audio parts show one.
            let audio = project
                .content(left.content)
                .is_some_and(|c| c.lanes.iter().any(|l| matches!(l.data, LaneData::Audio(_))));
            if audio
                && from.is_some()
                && to.is_some()
                && from != to
                && ara_host_index(project, track, left).is_none()
                && ara_host_index(project, track, right).is_none()
            {
                cuts.push(CompCut {
                    track,
                    left: left.id,
                    right: right.id,
                    beat,
                    length: Project::comp_crossfade_beats(left, right, bpm),
                    curve: Project::comp_crossfade_curve(left).curve,
                    room: (left.length - left.fade_in).min(right.length - right.fade_out),
                    bpm,
                });
            }
        }
    }
    cuts
}

/// The take lanes of tracks with at least [`TAKES_SHOWN_FROM`] takes, numbered per track.
fn take_rows(project: &Project) -> Vec<TakeRow> {
    let mut rows = Vec::new();
    for track in &project.tracks {
        let takes: Vec<&suhina_engine::model::TakeLane> =
            project.arrangement.takes.iter().filter(|t| t.track == track.id).collect();
        if takes.len() < TAKES_SHOWN_FROM {
            continue;
        }
        let indices: Vec<usize> = (0..project.arrangement.takes.len())
            .filter(|&i| project.arrangement.takes.get(i).is_some_and(|t| t.track == track.id))
            .collect();
        rows.extend(takes.into_iter().zip(indices).enumerate().map(|(i, (take, index))| {
            TakeRow {
                track: track.id,
                // The number the take commands know it by, which stays its own when another goes.
                number: project.take_number(index).unwrap_or(i + 1),
                name: take_name(project, take),
                // Each piece in its own color or the take's, named after the take.
                clips: take
                    .clips
                    .iter()
                    .enumerate()
                    .map(|(piece, clip)| {
                        let own = take.color.unwrap_or_else(|| take_color(i + 1));
                        let shown = clip_box(project, track.id, clip, piece, clip.color.unwrap_or(own));
                        // A MIDI pass ends where its content does, as an audio pass's recording does:
                        // its edges stop there (`take.trimPiece`).
                        let content = project.content(clip.content).map_or(f64::INFINITY, |c| c.length);
                        ClipBox {
                            name: take_name(project, take),
                            take: Some(i + 1),
                            earliest_start: (clip.start - clip.offset).max(0.0),
                            latest_end: shown.latest_end.or(Some(clip.start - clip.offset + content)),
                            ..shown
                        }
                    })
                    .collect(),
                color: take.color.unwrap_or_else(|| take_color(i + 1)),
                used: project.comp_used(index),
            }
        }));
    }
    rows
}

/// A key for what `content` holds (its lanes, its length, its scale), equal for contents that
/// hold the same material ([`ClipBox::material`]).
fn material_key(content: &ClipContent) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::hash::DefaultHasher::new();
    format!("{:?}{:?}", content.lanes, content.scale).hash(&mut hasher);
    content.length.to_bits().hash(&mut hasher);
    hasher.finish()
}

/// The index in `track`'s chain of the ARA plug-in that edits `clip`: its named clip host, the
/// host of its last printed stage, or an archive-bound device from before clips named theirs.
pub(crate) fn ara_host_index(project: &Project, track: TrackId, clip: &Clip) -> Option<usize> {
    let devices = &project.channel_of_track(track)?.devices;
    if let Some(at) = project.clip_host_of(track, clip) {
        return Some(at);
    }
    if let Some(at) =
        clip.audio.ara_stages.last().and_then(|last| devices.iter().position(|d| d.clip_host && d.id == last.host))
    {
        return Some(at);
    }
    if !project.clip_hosts(track).is_empty() {
        return None;
    }
    devices.iter().position(|d| {
        !d.clip_host
            && !d.is_ara_insert()
            && d.state.as_deref().is_some_and(suhina_plugins::protocol::carries_ara_archive)
    })
}

/// How the view draws `clip`, the `index`th of its lane, on `track`, colored `track_color`.
fn clip_box(project: &Project, track: TrackId, clip: &Clip, index: usize, track_color: Rgb) -> ClipBox {
    let content = project.content(clip.content);
    let looped = clip.loop_range.is_some();
    let audio = content.is_some_and(|c| c.lanes.iter().any(|l| matches!(l.data, LaneData::Audio(_))));
    ClipBox {
        id: clip.id,
        color: clip.color.unwrap_or(track_color),
        stack_key: (clip.content.0, clip.start.to_bits(), clip.id.0),
        material: content.map_or(0, material_key),
        // A MIDI clip goes on before its notes (#832); an audio clip's audio starts where it does.
        earliest_start: if looped || !audio { 0.0 } else { (clip.start - clip.offset).max(0.0) },
        latest_end: content.filter(|_| audio && !looped).map(|c| clip.start - clip.offset + c.length),
        index,
        start: clip.start,
        length: clip.length,
        name: content.map(|c| c.name.clone()).unwrap_or_default(),
        enabled: clip.enabled,
        fade_in: clip.fade_in,
        fade_out: clip.fade_out,
        fade_in_curve: clip.fade_in_curve,
        fade_out_curve: clip.fade_out_curve,
        audio: content.is_some_and(|c| c.lanes.iter().any(|l| matches!(l.data, LaneData::Audio(_)))),
        audio_view: content.and_then(|c| audio_view(c, track, clip, project.transport.tempo_bpm)),
        notes: content.map(|c| note_marks(c, clip)).unwrap_or_default(),
        seams: loop_seams(clip),
        loop_range: clip.loop_range,
        offset: clip.offset,
        row: 0,
        rows: 1,
        take: None,
        ara: ara_host_index(project, track, clip)
            .and_then(|at| project.channel_of_track(track)?.devices.get(at))
            .map(|d| d.name.clone()),
        ara_spec: None,
        linked: false,
    }
}

/// What an audio clip on `track` needs to draw its waveform: the engine's mapping from beats to
/// the file. The audio is the lane meant for `track` first, any audio lane otherwise, as the
/// engine and the session's commands choose it, so the waveform and the note starts found in it
/// are the file the clip plays.
pub(crate) fn audio_view(content: &ClipContent, track: TrackId, clip: &Clip, tempo_bpm: f64) -> Option<AudioView> {
    fn lane_audio(lane: &suhina_engine::model::ContentLane) -> Option<&suhina_engine::model::AudioRegion> {
        match &lane.data {
            LaneData::Audio(region) => Some(region),
            LaneData::Notes(_) => None,
        }
    }
    let region = content
        .lanes
        .iter()
        .filter(|l| l.target.is_none_or(|t| t == track))
        .find_map(lane_audio)
        .or_else(|| content.lanes.iter().find_map(lane_audio))?;
    let audio = &clip.audio;
    let mut markers: Vec<(f64, f64)> = audio
        .warp_markers
        .iter()
        .filter(|m| m.time.is_finite() && m.audio_time.is_finite())
        .map(|m| (m.time, m.audio_time))
        .collect();
    markers.sort_by(|a, b| a.0.total_cmp(&b.0));
    markers.dedup_by(|a, b| a.0 == b.0);
    let rate = if audio.warped { 1.0 } else { 2f64.powf(audio.transpose / 12.0) };
    Some(AudioView {
        file: region.pool_key().into_owned(),
        offset: clip.offset,
        loop_range: clip.loop_range.filter(|r| r.end > r.start).map(|r| (r.start, r.end)),
        warped: audio.warped,
        markers: if audio.warped { markers } else { Vec::new() },
        seconds_per_beat: if tempo_bpm > 0.0 { 60.0 / tempo_bpm } else { 0.5 },
        rate: if rate.is_finite() && rate > 0.0 { rate } else { 1.0 },
        gain_db: gain_to_db(audio.gain),
        envelope: audio.envelope_points(),
    })
}

/// Puts overlapping clips in sub-rows: each clip in the row it had in the build before (`before`)
/// while that row is free where it plays, the others in the first row free where they start;
/// every clip learns the lane's count, and `after` what each got. A row left empty between others
/// stays, so the clips under it do not move up.
fn sub_rows(mut clips: Vec<ClipBox>, track: TrackId, before: &StackRows, after: &mut StackRows) -> Vec<ClipBox> {
    let mut rows: Vec<Vec<(f64, f64)>> = Vec::new();
    let free = |rows: &Vec<Vec<(f64, f64)>>, row: usize, from: f64, to: f64| {
        rows.get(row).is_none_or(|spans| spans.iter().all(|(s, e)| to <= *s + 1e-9 || from >= *e - 1e-9))
    };
    let mut order: Vec<usize> = (0..clips.len()).collect();
    let start = |i: &usize| clips.get(*i).map_or(0.0, |c| c.start);
    order.sort_by(|a, b| start(a).total_cmp(&start(b)));
    let mut placed = vec![false; clips.len()];
    // Where they were, first.
    for &i in &order {
        let Some(clip) = clips.get_mut(i) else { continue };
        let (from, to) = (clip.start, clip.start + clip.length);
        if let Some(&(row, _, _)) = before.get(&(track, clip.stack_key))
            && free(&rows, row, from, to)
        {
            if rows.len() <= row {
                rows.resize(row + 1, Vec::new());
            }
            rows[row].push((from, to));
            clip.row = row;
            placed[i] = true;
        }
    }
    // The rest in the first row free.
    for &i in &order {
        if placed[i] {
            continue;
        }
        let Some(clip) = clips.get_mut(i) else { continue };
        let (from, to) = (clip.start, clip.start + clip.length);
        // A new clip inside where one was on this track (a split's parts, #703) takes that
        // clip's row, when it is free; else the first row free.
        let inherited = before
            .iter()
            .filter(|((t, _), (_, start, end))| *t == track && *start <= from + 1e-9 && *end >= to - 1e-9)
            .map(|(_, (row, start, end))| (*row, end - start))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(row, _)| row)
            .filter(|&row| free(&rows, row, from, to));
        let row =
            inherited.unwrap_or_else(|| (0..=rows.len()).find(|&r| free(&rows, r, from, to)).unwrap_or(rows.len()));
        if rows.len() <= row {
            rows.resize(row + 1, Vec::new());
        }
        rows[row].push((from, to));
        clip.row = row;
    }
    // Rows only where clips overlap (#697): the clips that overlap one another, directly or
    // through others, share the lane in as many rows as they use (a row between them left empty
    // stays); a clip that overlaps none fills the lane.
    let mut order: Vec<usize> = (0..clips.len()).collect();
    let starts: Vec<f64> = clips.iter().map(|c| c.start).collect();
    let at = |i: &usize| starts.get(*i).copied().unwrap_or(0.0);
    order.sort_by(|a, b| at(a).total_cmp(&at(b)));
    let mut group: Vec<usize> = Vec::new();
    let mut group_end = f64::NEG_INFINITY;
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for &i in &order {
        let Some(clip) = clips.get(i) else { continue };
        if !group.is_empty() && clip.start >= group_end - 1e-9 {
            groups.push(std::mem::take(&mut group));
            group_end = f64::NEG_INFINITY;
        }
        group_end = group_end.max(clip.start + clip.length);
        group.push(i);
    }
    if !group.is_empty() {
        groups.push(group);
    }
    for members in &groups {
        if let [only] = members.as_slice() {
            if let Some(clip) = clips.get_mut(*only) {
                clip.row = 0;
                clip.rows = 1;
            }
            continue;
        }
        let count = members.iter().filter_map(|i| clips.get(*i)).map(|c| c.row + 1).max().unwrap_or(1);
        for i in members {
            if let Some(clip) = clips.get_mut(*i) {
                clip.rows = count;
            }
        }
    }
    for clip in &clips {
        after.insert((track, clip.stack_key), (clip.row, clip.start, clip.start + clip.length));
    }
    clips
}

/// The notes a clip plays, from its start: the content from `offset`, then its loop again and
/// again until the clip ends.
/// Where `clip` starts another pass through its loop, in beats from its start, as the engine
/// plays it: the first pass runs from its offset (or the loop's start, for an offset past the
/// loop) to the loop's end, each after it through the whole loop. None when it does not loop.
pub fn loop_seams(clip: &Clip) -> Vec<f64> {
    loop_seams_for_span(clip.loop_range, clip.offset, clip.length)
}

/// Loop marks for a visible span, including a resize that has not been committed yet.
pub fn loop_seams_for_span(range: Option<LoopRange>, offset: f64, length: f64) -> Vec<f64> {
    if !offset.is_finite() || !length.is_finite() || length <= 0.0 {
        return Vec::new();
    }
    let Some(range) = range.filter(|r| r.start.is_finite() && r.end.is_finite() && r.end > r.start) else {
        return Vec::new();
    };
    let pass = range.end - range.start;
    let mut at = if offset >= range.end { pass } else { range.end - offset };
    let mut seams = Vec::new();
    while at < length - 1e-9 && seams.len() < MAX_MARKS {
        seams.push(at);
        at += pass;
    }
    seams
}

/// How far past a looping clip's end its note marks go, in beats: the passes a drag of its right
/// edge shows before the clip is built again at its new length.
const LOOP_DRAG_ROOM: f64 = 64.0;

pub fn note_marks(content: &ClipContent, clip: &Clip) -> Vec<NoteMark> {
    let notes: Vec<_> = content
        .lanes
        .iter()
        .filter_map(|l| match &l.data {
            LaneData::Notes(notes) => Some(notes),
            LaneData::Audio(_) => None,
        })
        .flatten()
        .collect();
    let mut marks = Vec::new();
    if notes.is_empty() || clip.length.is_nan() || clip.length <= 0.0 {
        return marks;
    }
    // Segments of content time, in the order the clip plays them.
    let (first_end, repeat) = match clip.loop_range {
        Some(r) if r.end > r.start => (r.end.max(clip.offset), Some((r.start, r.end))),
        // Keep the full source extent for a right-edge drag, including note tails.
        // paint_clip cuts these marks to the live edge without rebuilding the project.
        _ => (notes.iter().map(|n| n.time + n.duration).fold(clip.offset, f64::max), None),
    };
    let mut segment = (clip.offset, first_end);
    let mut at = 0.0;
    // A looping clip's marks go on past its end, so the passes its right edge is dragged out to
    // show their notes while it is dragged; the view draws the clip's own span only.
    let span = if repeat.is_some() { clip.length + LOOP_DRAG_ROOM } else { first_end - clip.offset };
    while at < span && marks.len() < MAX_MARKS {
        let (from, to) = segment;
        for note in notes.iter().filter(|n| n.time >= from && n.time < to) {
            let start = at + note.time - from;
            if start < span && marks.len() < MAX_MARKS {
                let length = note.duration.min(to - note.time).min(span - start).max(0.0);
                marks.push(NoteMark { start, length, key: note.key });
            }
        }
        at += to - from;
        match repeat {
            Some(r) => segment = r,
            None => break,
        }
    }
    // A looping clip's marks also go back before its start, as far as its left edge can be
    // dragged into earlier passes (to the song's start), so they show while it is dragged.
    if let Some((loop_start, loop_end)) = repeat {
        let room = LOOP_DRAG_ROOM.min(clip.start.max(0.0));
        marks.extend(marks_before(&notes, clip.offset, (loop_start, loop_end), room, MAX_MARKS - marks.len()));
    }
    marks
}

/// The marks of the passes before a looping clip's start, back `room` beats, at most `most` of
/// them, as `clip.trim` makes them when the left edge goes there: an intro before the loop (an
/// offset before the loop's start) plays straight back to the content's start, and before that,
/// or from inside the loop, the loop goes on backwards.
fn marks_before(
    notes: &[&suhina_engine::model::Note],
    offset: f64,
    (loop_start, loop_end): (f64, f64),
    room: f64,
    most: usize,
) -> Vec<NoteMark> {
    let mut marks = Vec::new();
    let pass = loop_end - loop_start;
    // Nothing to lay out: no loop to go back through, no room, or no marks left to give.
    if pass.is_nan() || pass <= 0.0 || room.is_nan() || room <= 0.0 || most == 0 {
        return marks;
    }
    // The engine starts a clip whose offset is past the loop's end at the loop's start.
    let offset = if offset >= loop_end { loop_start } else { offset };
    // An intro: the content before the offset, straight, back to the content's start.
    let wrap_end = if offset < loop_start {
        for note in notes.iter().filter(|n| n.time >= 0.0 && n.time < offset) {
            let start = note.time - offset;
            let length = note.duration.min(offset - note.time).max(0.0);
            if start + length > -room && marks.len() < most {
                marks.push(NoteMark { start, length, key: note.key });
            }
        }
        -offset
    } else {
        0.0
    };
    // The loop, backwards: a note of it at `time` plays at `time - offset` and every pass before.
    for note in notes.iter().filter(|n| n.time >= loop_start && n.time < loop_end) {
        let length = note.duration.min(loop_end - note.time).max(0.0);
        let first = note.time - offset;
        // The last pass before `wrap_end` it plays in, then each one before, while in the room.
        let mut start = first + ((wrap_end - first) / pass).floor() * pass;
        if start >= wrap_end {
            start -= pass;
        }
        while start + length > -room && marks.len() < most {
            if start < wrap_end {
                marks.push(NoteMark { start, length: length.min(wrap_end - start), key: note.key });
            }
            start -= pass;
        }
    }
    marks
}

/// Where a looping clip starts another pass before its start, in beats from it (0 or less), back
/// `room` beats, as [`marks_before`] lays its notes: the passes a drag of its left edge reaches.
pub fn loop_seams_before(range: Option<LoopRange>, offset: f64, room: f64) -> Vec<f64> {
    let Some(range) = range.filter(|r| r.start.is_finite() && r.end.is_finite() && r.end > r.start) else {
        return Vec::new();
    };
    if !offset.is_finite() || !room.is_finite() || room <= 0.0 {
        return Vec::new();
    }
    let pass = range.end - range.start;
    let offset = if offset >= range.end { range.start } else { offset };
    let mut seams = Vec::new();
    // An intro starts where the content does; the loop's passes before it, or before the clip's
    // start, each where the loop's start plays.
    let wrap_end = if offset < range.start {
        seams.push(-offset);
        -offset
    } else {
        0.0
    };
    let mut at = range.start - offset;
    while at > wrap_end + 1e-9 {
        at -= pass;
    }
    while at > -room && seams.len() < MAX_MARKS {
        seams.push(at);
        at -= pass;
    }
    seams.retain(|s| *s > -room);
    seams.dedup_by(|a, b| (*a - *b).abs() < 1e-9);
    seams
}

#[cfg(test)]
#[path = "timeline_tests.rs"]
mod tests;
