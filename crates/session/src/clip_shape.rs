// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! A clip's loop, length and start marker: `clip.setLoop`, `clip.setLength` and `clip.setStart`,
//! which the piano roll's ruler runs when its handles and markers are dragged
//! (`docs/spec/ui-clip-editor.md` › Ruler, › Commands).
//!
//! A clip is named as the `note.*` commands name it: `track` and `index` (an arrangement clip)
//! or `scene` (the clip in a launcher slot). Beats are content beats (the loop, the start
//! marker) or beats of playing time (the length), from 0 to 120 000.

use serde_json::{Map, Value, json};
use suhina_model::{Clip, LoopRange, Note, Project};

use crate::commands::{Args, scene_id};
use crate::notes::{ClipAt, MAX_BEAT, MAX_NOTES_PER_CLIP, clip_at, clip_mut, copy_on_write, locate, notes_mut};
use crate::{CommandError, Session};

/// How far past the next clip's start a clip may end: the piano roll rounds beats to a millionth.
const EPSILON: f64 = 1e-6;

/// An optional beat in `params`: a finite number from 0 to [`MAX_BEAT`], or `None` when left out.
fn beat(params: &Value, key: &str) -> Result<Option<f64>, CommandError> {
    match Args::new(params).value(key) {
        None => Ok(None),
        Some(v) => {
            let beat = v.as_f64().filter(|b| b.is_finite()).ok_or_else(|| format!("{key} must be a number"))?;
            if !(0.0..=MAX_BEAT).contains(&beat) {
                return Err(format!("{key} must be between 0 and {MAX_BEAT}, got {beat}").into());
            }
            Ok(Some(beat))
        }
    }
}

/// A length in beats: finite, above 0 and at most [`MAX_BEAT`].
fn length(value: Option<&Value>, key: &str) -> Result<f64, CommandError> {
    let length = value
        .and_then(Value::as_f64)
        .filter(|l| l.is_finite())
        .ok_or_else(|| format!("{key} must be a number of beats"))?;
    if !(length > 0.0 && length <= MAX_BEAT) {
        return Err(format!("{key} must be above 0 and at most {MAX_BEAT} beats, got {length}").into());
    }
    Ok(length)
}

/// `out` with the `scene_id` of the scene its `scene` names, beside it (#1156).
fn with_scene_id(p: &Project, mut out: Map<String, Value>) -> Map<String, Value> {
    if let Some(scene) = out.get("scene").and_then(Value::as_u64).and_then(|n| usize::try_from(n).ok()) {
        out.insert("scene_id".into(), scene_id(p, scene));
    }
    out
}

/// What names the clip `id` at `at` in a result: its `clip` id, and `index` or `scene` (from 0);
/// [`with_scene_id`] adds the scene's id.
fn address(at: ClipAt, id: suhina_model::ClipId) -> Map<String, Value> {
    let mut out = Map::new();
    out.insert("clip".into(), json!(id.0));
    match at {
        ClipAt::Arrangement(_, index) => out.insert("index".into(), json!(index)),
        ClipAt::Slot(_, slot) => out.insert("scene".into(), json!(slot)),
    };
    out
}

/// Fails when an arrangement clip at `at`, `length` beats long, would run into the next clip on
/// its lane (the nearest one that starts after it). A slot's clip has no neighbours.
fn check_room(p: &Project, at: ClipAt, length: f64) -> Result<(), CommandError> {
    let ClipAt::Arrangement(lane, index) = at else { return Ok(()) };
    let Some(lane) = p.arrangement.lanes.get(lane) else { return Err("the clip is missing".into()) };
    let start = lane.clips.get(index).ok_or("the clip is missing")?.start;
    let next = lane
        .clips
        .iter()
        .enumerate()
        .filter(|(i, c)| *i != index && c.start > start)
        .map(|(_, c)| c.start)
        .fold(f64::INFINITY, f64::min);
    if start + length > next + EPSILON {
        return Err(format!(
            "the clip would run into the next clip on the lane, which starts at beat {next}; \
             it can be at most {} beats long",
            next - start
        )
        .into());
    }
    Ok(())
}

/// The clip `params` names, to change, and where it is.
fn named<'a>(session: &'a mut Session, params: &Value) -> Result<(ClipAt, &'a mut Clip), CommandError> {
    let (at, _, _) = locate(&session.project, params)?;
    let clip = clip_mut(&mut session.project, at).ok_or("the clip is missing")?;
    Ok((at, clip))
}

/// `clip.setLoop`: a clip's loop on (over its whole length, or the loop it already has) or off,
/// or its loop set to `start` … `end` (which turns it on). An arrangement clip or a slot's clip
/// (`docs/spec/clip-launching.md` › Loop switch).
pub(crate) fn set_loop(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let on = match Args::new(params).value("loop") {
        None => None,
        Some(v) => Some(v.as_bool().ok_or("loop must be true or false")?),
    };
    let (start, end) = (beat(params, "start")?, beat(params, "end")?);
    if on.is_none() && start.is_none() && end.is_none() {
        return Err("give loop (true or false), or the loop's start and end".into());
    }
    let (at, clip) = named(session, params)?;
    let range = if start.is_some() || end.is_some() {
        if on == Some(false) {
            return Err("a loop that is off has no start or end; leave out loop or make it true".into());
        }
        let missing = "the clip does not loop yet: give both start and end";
        let start = start.or(clip.loop_range.map(|r| r.start)).ok_or(missing)?;
        let end = end.or(clip.loop_range.map(|r| r.end)).ok_or(missing)?;
        if end <= start {
            return Err(format!("the loop's end ({end}) must be after its start ({start})").into());
        }
        Some(LoopRange { start, end })
    } else {
        match (on, clip.loop_range) {
            (Some(false), _) | (None, None) => None,
            (_, Some(range)) => Some(range),
            (Some(true), None) => Some(LoopRange { start: 0.0, end: clip.length }),
        }
    };
    clip.loop_range = range;
    let mut out = address(at, clip.id);
    out.insert("loop".into(), json!(range.is_some()));
    if let Some(range) = range {
        out.insert("start".into(), json!(range.start));
        out.insert("end".into(), json!(range.end));
    }
    Ok(Value::Object(with_scene_id(&session.project, out)))
}

/// `clip.setLength`: how long a clip plays, in beats. An arrangement clip keeps its start and
/// may not run into the next clip on its lane; fades are shortened to fit.
pub(crate) fn set_length(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let length = length(Args::new(params).value("length"), "length")?;
    let (at, _, _) = locate(&session.project, params)?;
    check_room(&session.project, at, length)?;
    let clip = clip_mut(&mut session.project, at).ok_or("the clip is missing")?;
    clip.length = length;
    clip.fit_fades();
    let mut out = address(at, clip.id);
    out.insert("length".into(), json!(length));
    Ok(Value::Object(with_scene_id(&session.project, out)))
}

/// `clip.double`: a MIDI clip plays twice as long, a whole-clip loop is extended to the new
/// length (its start stays), and every note plays again in the second half. A partial loop is
/// refused: the copied half would not play. One edit, so a rejected batch leaves the clip as it
/// was.
pub(crate) fn double(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    copy_on_write(&mut session.project, params, |p| {
        let (at, _, _) = locate(p, params)?;
        let (id, length, loop_range) = {
            let clip = clip_at(p, at).ok_or("the clip is missing")?;
            (clip.id, clip.length, clip.loop_range)
        };
        let new_length = length * 2.0;
        if !(new_length > 0.0 && new_length <= MAX_BEAT) {
            return Err(format!(
                "the clip cannot be doubled: its length would be {new_length}, above {MAX_BEAT} beats"
            )
            .into());
        }
        check_room(p, at, new_length)?;
        let new_loop = match loop_range {
            Some(range) if !range.end.is_finite() || (range.end - length).abs() > 1e-9 => {
                return Err(
                    "the clip cannot be doubled: its loop does not end at the clip's content end, so the copied half would not play"
                        .into(),
                );
            }
            Some(range) => Some(LoopRange { start: range.start, end: new_length }),
            None => None,
        };
        // The notes first, so a clip that cannot hold the copies is refused before the length
        // changes. A shared content is copied for this clip by `copy_on_write`.
        let copies = {
            let notes = notes_mut(p, params)?;
            let total = notes.len().saturating_add(notes.len());
            if total > MAX_NOTES_PER_CLIP {
                return Err(
                    format!("a clip holds at most {MAX_NOTES_PER_CLIP} notes; doubling would make {total}").into()
                );
            }
            notes
                .iter()
                .map(|note| {
                    let time = note.time + length;
                    if time > MAX_BEAT {
                        return Err(
                            format!("a note would start at beat {time} after doubling, above {MAX_BEAT}").into()
                        );
                    }
                    Ok(Note { time, ..note.clone() })
                })
                .collect::<Result<Vec<_>, CommandError>>()?
        };
        let copied = copies.len();
        let total = {
            let notes = notes_mut(p, params)?;
            notes.extend(copies);
            notes.len()
        };
        let clip = clip_mut(p, at).ok_or("the clip is missing")?;
        clip.length = new_length;
        clip.loop_range = new_loop;
        clip.fit_fades();
        let mut out = address(at, id);
        out.insert("length".into(), json!(new_length));
        out.insert("copied".into(), json!(copied));
        out.insert("notes".into(), json!(total));
        out.insert("loop".into(), json!(new_loop.is_some()));
        if let Some(range) = new_loop {
            out.insert("start".into(), json!(range.start));
            out.insert("end".into(), json!(range.end));
        }
        Ok(Value::Object(with_scene_id(p, out)))
    })
}

/// `clip.setStart`: a clip's start marker, where in its content it starts playing. A clip that
/// does not loop keeps its end marker where it is, so it gets longer or shorter by as much as
/// the marker moves (an arrangement clip keeps its start on the arrangement and may not run into
/// the next clip); a looping clip keeps its length, and the marker must be before the loop's end.
pub(crate) fn set_start(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let offset = beat(params, "offset")?.ok_or("offset must be a number of beats")?;
    let (at, _, _) = locate(&session.project, params)?;
    let (loops, end) = {
        let clip = clip_mut(&mut session.project, at).ok_or("the clip is missing")?;
        (clip.loop_range, clip.offset + clip.length)
    };
    let length = match loops {
        Some(range) => {
            if offset >= range.end {
                return Err(format!("the start marker ({offset}) must be before the loop's end ({})", range.end).into());
            }
            None
        }
        None => {
            if offset >= end - EPSILON {
                return Err(format!("the start marker ({offset}) must be before the clip's end ({end})").into());
            }
            let length = self::length(Some(&json!(end - offset)), "the new length")?;
            check_room(&session.project, at, length)?;
            Some(length)
        }
    };
    let clip = clip_mut(&mut session.project, at).ok_or("the clip is missing")?;
    clip.offset = offset;
    if let Some(length) = length {
        clip.length = length;
        clip.fit_fades();
    }
    let mut out = address(at, clip.id);
    out.insert("offset".into(), json!(offset));
    out.insert("length".into(), json!(clip.length));
    Ok(Value::Object(with_scene_id(&session.project, out)))
}

/// The names `clip.setAudio` takes and returns for each warp mode.
const MODES: [(&str, suhina_model::StretchMode); 6] = [
    ("repitch", suhina_model::StretchMode::Repitch),
    ("rhythmic", suhina_model::StretchMode::Rhythmic),
    ("tonal", suhina_model::StretchMode::Tonal),
    ("texture", suhina_model::StretchMode::Texture),
    ("smooth", suhina_model::StretchMode::Smooth),
    ("high-quality", suhina_model::StretchMode::HighQuality),
];

/// The name of warp mode `mode`, as `clip.setAudio` takes it.
pub(crate) fn mode_name(mode: suhina_model::StretchMode) -> &'static str {
    MODES.iter().find(|(_, m)| *m == mode).map_or("smooth", |(name, _)| name)
}

/// `clip.setAudio`: an audio clip's warp switch, warp mode and transpose, the clip properties'
/// controls (#699). Only this clip changes: every clip has its own audio state (#742). Warp turned
/// on for audio whose tempo is known (metadata, name or detection) sets it to that tempo, unless
/// more than two warp markers were placed; without a known tempo, audio that has no warp markers
/// gets two, its start and its end, so it plays as it did and then follows the tempo.
pub(crate) fn set_audio(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let warp = match Args::new(params).value("warp") {
        None => None,
        Some(v) => Some(v.as_bool().ok_or("warp must be true or false")?),
    };
    let mode = match Args::new(params).value("mode") {
        None => None,
        Some(v) => {
            let text = v.as_str().ok_or("mode must be a warp mode's name")?;
            let names = MODES.iter().map(|(n, _)| *n).collect::<Vec<_>>().join(", ");
            Some(
                MODES
                    .iter()
                    .find(|(n, _)| *n == text)
                    .map(|(_, m)| *m)
                    .ok_or_else(|| format!("mode must be one of {names}, got {text:?}"))?,
            )
        }
    };
    let transpose = match Args::new(params).value("transpose") {
        None => None,
        Some(v) => {
            let t = v.as_f64().filter(|t| t.is_finite()).ok_or("transpose must be a number of semitones")?;
            if !(-48.0..=48.0).contains(&t) {
                return Err(format!("transpose must be from -48 to 48 semitones, got {t}").into());
            }
            Some(t)
        }
    };
    let settings = warp_settings(params)?;
    if warp.is_none() && mode.is_none() && transpose.is_none() && settings.is_none() {
        return Err("give warp, mode, transpose or a warp mode setting (slice, tail, envelope, grain, scatter)".into());
    }
    let (at, clip) = named(session, params)?;
    let clip = clip.clone();
    let id = clip.id;
    // The clip as it was, for the end of its audio below.
    let original = clip.clone();
    // Turning warp on keeps the audio at its own speed at the tempo it plays at now, not at the
    // one it was imported at. An arrangement clip plays by the song's tempo map from where its
    // content's beat 0 falls, ramps and changes included; a slot's clip has no place on that map
    // and plays at the song's tempo (a scene's tempo is the launch's, not the clip's).
    let place = Place::of(&clip, matches!(at, ClipAt::Slot(..)));
    let (_, _, track) = crate::notes::locate(&session.project, params)?;
    let region = crate::audio_timing::region_on(&session.project, clip.content, track)
        .cloned()
        .ok_or("only an audio clip can be warped or transposed")?;
    let transport = session.project.transport.clone();
    // The file's own tempo (its metadata, name or detection, as a drop reads it): warp turned on
    // sets the audio to it, so a loop of known tempo plays in time again however it was
    // stretched before, unless its markers were placed by hand (more than its two ends).
    let file_tempo = warp.filter(|on| *on).and_then(|_| {
        let seconds = region.duration_seconds.filter(|s| s.is_finite() && *s > 0.0)?;
        let data = session.audio().files.get(region.pool_key().as_ref())?.clone();
        // The file that was decoded, never another path the clip names (#617).
        let path = session.loaded_path(&region.file, region.absolute_file.as_deref())?;
        let tempo = crate::files::file_tempo(&path, &data)?;
        let beats = seconds * tempo.bpm / 60.0;
        (beats.is_finite() && beats > 0.0).then_some((beats, seconds, tempo.source))
    });
    // What the content's beats mean in the file before the change, so the clip stays on the same
    // audio after (#830).
    let before = crate::audio_timing::mapping(&session.project, &clip);
    let clip = clip_mut(&mut session.project, at).ok_or("the clip is missing")?;
    let audio = &mut clip.audio;
    if let Some(on) = warp {
        if on
            && audio.warp_markers.len() <= 2
            && let Some((beats, seconds, source)) = file_tempo
        {
            audio.warp_markers = vec![
                suhina_model::WarpMarker { time: 0.0, audio_time: 0.0 },
                suhina_model::WarpMarker { time: beats, audio_time: seconds },
            ];
            audio.tempo_source = Some(crate::files::clip_tempo_source(source));
        } else if on && audio.warp_markers.is_empty() {
            let seconds = region.duration_seconds.ok_or("the audio's length is not known, so it cannot warp")?;
            let beats = place.beats_for(&transport, seconds);
            if !(beats.is_finite() && beats > 0.0) {
                return Err("the audio's length in beats is not known, so it cannot warp".into());
            }
            audio.warp_markers = vec![
                suhina_model::WarpMarker { time: 0.0, audio_time: 0.0 },
                suhina_model::WarpMarker { time: beats, audio_time: seconds },
            ];
        }
        audio.warped = on;
    }
    if let Some(mode) = mode {
        audio.stretch = mode;
    }
    if let Some(t) = transpose {
        audio.transpose = t;
    }
    if let Some(change) = settings {
        audio.warp = change(audio.warp);
    }
    let (warped, stretch, transpose, settings) = (audio.warped, audio.stretch, audio.transpose, audio.warp);
    if let Some(before) = before {
        crate::audio_timing::follow(clip, &before, transport.tempo_bpm);
    }
    // Warp turned on or off reads the file at another rate, so the audio ends at another beat:
    // the end the clip can be drawn out to follows it, as after a warp marker's move
    // (`docs/spec/ui-audio-editor.md` › Warp markers).
    if warp.is_some() {
        crate::clip_audio::follow_audio_end(session, at, &original.audio, &region)?;
    }
    let mut out = address(at, id);
    out.insert("warp".into(), json!(warped));
    out.insert("mode".into(), json!(mode_name(stretch)));
    out.insert("transpose".into(), json!(transpose));
    out.insert(
        "settings".into(),
        json!({
            "slice": settings.slice.name(),
            "tail": settings.tail.name(),
            "envelope": settings.envelope,
            "grain": settings.grain,
            "scatter": settings.scatter,
            "formants": settings.formants,
        }),
    );
    Ok(Value::Object(with_scene_id(&session.project, out)))
}

/// A change to the stretch modes' settings `clip.setAudio` was given (`slice`, `tail`,
/// `envelope`, `grain`, `scatter`, `formants`), as a function of the settings the clip has;
/// `None` when none of them was given. Every value is checked before anything changes.
#[allow(clippy::type_complexity)]
fn warp_settings(
    params: &Value,
) -> Result<Option<Box<dyn Fn(suhina_model::WarpSettings) -> suhina_model::WarpSettings>>, CommandError> {
    use suhina_model::{ENVELOPE_RANGE, FORMANTS_RANGE, GRAIN_RANGE, SCATTER_RANGE, SliceAt, SliceTail};
    let args = Args::new(params);
    // Read as every command reads a text (trimmed, null as left out), then matched to a name.
    let named = |key: &str, names: &[&str]| -> Result<Option<String>, CommandError> {
        match args.opt_text(key) {
            Ok(None) => Ok(None),
            Ok(Some(name)) if names.contains(&name) => Ok(Some(name.to_string())),
            _ => Err(format!("{key} must be one of {}", names.join(", ")).into()),
        }
    };
    let slice_names: Vec<&str> = SliceAt::ALL.iter().map(|s| s.name()).collect();
    let tail_names: Vec<&str> = SliceTail::ALL.iter().map(|t| t.name()).collect();
    let slice = named("slice", &slice_names)?.and_then(|n| SliceAt::from_name(&n));
    let tail = named("tail", &tail_names)?.and_then(|n| SliceTail::from_name(&n));
    let number = |key: &str, range: std::ops::RangeInclusive<f64>, unit: &str| -> Result<Option<f64>, CommandError> {
        match args.opt_f64(key)? {
            None => Ok(None),
            Some(v) if v.is_finite() && range.contains(&v) => Ok(Some(v)),
            Some(v) => Err(format!("{key} must be from {} to {} {unit}, got {v}", range.start(), range.end()).into()),
        }
    };
    let envelope = number("envelope", ENVELOPE_RANGE, "percent")?;
    let grain = number("grain", GRAIN_RANGE, "milliseconds")?;
    let scatter = number("scatter", SCATTER_RANGE, "percent")?;
    let formants = number("formants", FORMANTS_RANGE, "percent")?;
    if slice.is_none()
        && tail.is_none()
        && envelope.is_none()
        && grain.is_none()
        && scatter.is_none()
        && formants.is_none()
    {
        return Ok(None);
    }
    Ok(Some(Box::new(move |w: suhina_model::WarpSettings| suhina_model::WarpSettings {
        slice: slice.unwrap_or(w.slice),
        tail: tail.unwrap_or(w.tail),
        envelope: envelope.unwrap_or(w.envelope),
        grain: grain.unwrap_or(w.grain),
        scatter: scatter.unwrap_or(w.scatter),
        formants: formants.unwrap_or(w.formants),
    })))
}

/// Where a clip plays, as the tempo it plays its content at depends on it: an arrangement clip
/// from where its content's beat 0 falls on the song's tempo map, a slot's clip at the song's tempo.
#[derive(Clone, Copy)]
pub(crate) enum Place {
    Arranged { origin: f64 },
    Slot,
}

impl Place {
    pub(crate) fn of(clip: &Clip, in_slot: bool) -> Self {
        if in_slot { Self::Slot } else { Self::Arranged { origin: clip.start - clip.offset } }
    }

    /// How many content beats `seconds` of audio take where the clip plays.
    pub(crate) fn beats_for(self, transport: &suhina_model::Transport, seconds: f64) -> f64 {
        match self {
            Self::Slot => seconds * transport.tempo_bpm / 60.0,
            Self::Arranged { origin } => {
                let map = transport.tempo_map(1.0);
                map.beat_at(map.time_at(origin) + seconds) - origin
            }
        }
    }
}
