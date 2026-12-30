// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Automation commands (#395, `docs/spec/automation.md`): points on the lanes of a track's
//! mixer (`volume`, `pan`, `mute`) and of its devices' parameters, a lane switched off and on,
//! and the lanes listed. A parameter is named by `track`, `device` (left out for the mixer) and
//! `param`; values are in the unit the matching set command takes (`track.setVolume`'s
//! decibels for the volume, `device.setParam`'s for a device). Each edit is one undo step.

use serde_json::{Value, json};
use suhina_engine::{MAX_START_BEAT, param_id};
use suhina_model::automation::{
    CONTROL_MAX, CONTROL_MIN, Curve, MAX_POINTS, MAX_VOLUME, MUTE, Taper, VOLUME, VolumeTaper, mixer_range,
};
use suhina_model::{AutomationLane, AutomationPoint, DeviceKind, Entry, IdList, PointId, TrackId};

use crate::commands::{Args, device_channel, to_db, track_or_main_id};
use crate::devices::{automation_refusal, device_index, is_plugin, plugin_param_id, plugin_value, sd_graph};
use crate::named::{Miss, Named, find_one};
use crate::{CommandError, Session};

/// Below this many decibels a volume point is silence, as for `track.setVolume`.
const SILENCE_DB: f64 = -150.0;
/// The bottom of a volume lane as the arrangement shows it: points moved together leave silence
/// from here, and a level moved down to it or below is silent.
const LANE_FLOOR_DB: f64 = -70.0;

/// The parameter a command names, checked.
pub(crate) struct Target {
    track: TrackId,
    /// The device's index on the track; `None` for the track's mixer.
    device: Option<usize>,
    /// The parameter's id as lanes store it.
    pub(crate) param: String,
    kind: Kind,
    /// Why this parameter cannot be automated, while writing or enabling it; `None` when it can.
    refusal: Option<&'static str>,
}

#[derive(Clone)]
enum Kind {
    /// The mixer's volume: decibels in commands, a linear gain in the lane.
    Volume,
    /// The mixer's pan (-1 to 1) or mute (0 or 1).
    Plain,
    /// A built-in device parameter, limited and rounded as the device takes it.
    Builtin(&'static suhina_device_api::ParamInfo),
    /// A data-only device parameter's range and discrete behavior.
    Sd(Box<suhina_device_sdk::Parameter>),
    /// A plug-in parameter by its id.
    Plugin(u32),
}

pub(crate) fn target(session: &Session, params: &Value) -> Result<Target, CommandError> {
    let param = Args::new(params).raw_str("param").ok_or("param must be a parameter id")?;
    let track = track_or_main_id(&session.project, params)?;
    let channel = channel_of(session, track)?;
    match Args::new(params).value("device") {
        None => {
            if mixer_range(param).is_none() {
                return Err(format!(
                    "{param:?} is not a mixer parameter: volume, pan or mute (give device for a device's parameter)"
                )
                .into());
            }
            let kind = if param == VOLUME { Kind::Volume } else { Kind::Plain };
            Ok(Target { track, device: None, param: param.into(), kind, refusal: None })
        }
        Some(_) => {
            let index = device_index(channel.devices.len(), params)?;
            let device = channel.devices.get(index).ok_or("the device is missing")?;
            if is_plugin(&device.kind) {
                let id = plugin_param_id(param)?;
                return Ok(Target {
                    track,
                    device: Some(index),
                    param: id.to_string(),
                    kind: Kind::Plugin(id),
                    refusal: None,
                });
            }
            let mut refusal = None;
            let kind = match &device.kind {
                DeviceKind::Builtin(id) => {
                    let info = suhina_device_registry::info(id)
                        .ok_or_else(|| format!("{id:?} is not a device this version knows"))?;
                    refusal = automation_refusal(id, param);
                    let spec = info
                        .param_index(param)
                        .and_then(|i| info.params.get(i))
                        .ok_or_else(|| format!("{} has no parameter {param:?}; device.list lists them", info.name))?;
                    Kind::Builtin(spec)
                }
                DeviceKind::Sd => {
                    let graph = sd_graph(device)?;
                    let spec = graph
                        .parameters
                        .into_iter()
                        .find(|p| p.id == param)
                        .ok_or_else(|| format!("{} has no parameter {param:?}", graph.name))?;
                    Kind::Sd(Box::new(spec))
                }
                _ => {
                    return Err("this device has no parameters Suhina can automate (it is from another program)".into());
                }
            };
            Ok(Target { track, device: Some(index), param: param.into(), kind, refusal })
        }
    }
}

fn channel_of(session: &Session, track: TrackId) -> Result<&suhina_model::Channel, CommandError> {
    session.project.channel_of_track(track).ok_or_else(|| "the track has no mixer channel".into())
}

impl Target {
    /// Refuses writing or enabling this parameter's automation when the parameter cannot be
    /// automated; deleting its points or lane, clearing it, and turning its lane off stay allowed.
    pub(crate) fn ensure_can_write(&self) -> Result<(), CommandError> {
        match self.refusal {
            Some(reason) => Err(reason.into()),
            None => Ok(()),
        }
    }

    /// `value` from a command as the lane keeps it.
    fn store(&self, session: &Session, value: f64) -> Result<f64, CommandError> {
        match &self.kind {
            Kind::Volume => {
                if value > 6.0 {
                    return Err(format!("a volume must be at most +6 dB, got {value}").into());
                }
                Ok(if value < SILENCE_DB { 0.0 } else { 10f64.powf(value / 20.0).min(MAX_VOLUME) })
            }
            Kind::Plain => {
                let (min, max) = mixer_range(&self.param).unwrap_or((value, value));
                if !(min..=max).contains(&value) {
                    return Err(format!("{} must be from {min} to {max}, got {value}", self.param).into());
                }
                Ok(if self.param == MUTE { value.round() } else { value })
            }
            Kind::Builtin(spec) => Ok(spec.clamp(value)),
            Kind::Sd(parameter) if value.is_finite() => Ok(parameter.clamp(value)),
            Kind::Sd(_) => Err("value must be finite".into()),
            Kind::Plugin(id) => plugin_value(session, self.track, &[self.device.unwrap_or(0)], *id, value),
        }
    }

    /// Whether the lane holds each value up to the next point (on/off and choices), as the
    /// lanes draw it.
    pub(crate) fn stepped(&self) -> bool {
        match &self.kind {
            Kind::Plain => self.param == MUTE,
            Kind::Builtin(spec) => {
                matches!(spec.kind, suhina_device_api::ParamKind::Toggle | suhina_device_api::ParamKind::Choice(_))
            }
            Kind::Sd(parameter) => parameter.control.is_stepped(),
            Kind::Volume | Kind::Plugin(_) => false,
        }
    }

    /// A plug-in parameter's range, when its host has said it.
    fn plugin_range(&self, session: &Session, id: u32) -> Option<(f64, f64)> {
        let key = crate::plugin_key_at_path(&session.project, self.track, &[self.device?])?;
        session.plugins.param_range(key, id).flatten().filter(|(min, max)| max > min)
    }

    /// Where a lane's `value` sits on the lane, 0 at the bottom to 1 at the top, as the lanes
    /// draw it.
    pub(crate) fn position(&self, session: &Session, value: f64) -> f64 {
        let position = match &self.kind {
            Kind::Volume => suhina_model::automation::Taper::position(&suhina_model::automation::VolumeTaper, value),
            Kind::Plain => match mixer_range(&self.param) {
                Some((min, max)) if max > min => (value - min) / (max - min),
                _ => value,
            },
            Kind::Builtin(spec) => spec.to_normalized(value),
            Kind::Sd(parameter) => parameter.lane_position(value),
            Kind::Plugin(id) => match self.plugin_range(session, *id) {
                Some((min, max)) => (value - min) / (max - min),
                None => value,
            },
        };
        if position.is_finite() { position.clamp(0.0, 1.0) } else { 0.0 }
    }

    /// The lane's value at `position` (0 … 1): the inverse of [`Target::position`], as the
    /// parameter takes it.
    pub(crate) fn value_at_position(&self, session: &Session, position: f64) -> f64 {
        let position = if position.is_finite() { position.clamp(0.0, 1.0) } else { 0.0 };
        match &self.kind {
            Kind::Volume => suhina_model::automation::Taper::value(&suhina_model::automation::VolumeTaper, position),
            Kind::Plain => {
                let (min, max) = mixer_range(&self.param).unwrap_or((0.0, 1.0));
                let value = min + position * (max - min);
                if self.param == MUTE { value.round() } else { value }
            }
            // A whole-number parameter moves along the line and the device rounds, as the
            // engine plays it.
            Kind::Builtin(spec) if matches!(spec.kind, suhina_device_api::ParamKind::Integer) => {
                spec.min + position * (spec.max - spec.min)
            }
            Kind::Builtin(spec) => spec.clamp(spec.from_normalized(position)),
            Kind::Sd(parameter) => parameter.lane_value(position),
            Kind::Plugin(id) => match self.plugin_range(session, *id) {
                Some((min, max)) => min + position * (max - min),
                None => position,
            },
        }
    }

    /// A lane's value as commands show it.
    fn show(&self, value: f64) -> Value {
        match &self.kind {
            Kind::Volume => to_db(value).map_or(json!("-inf"), |db| json!(db)),
            _ => json!(value),
        }
    }

    /// The lanes the parameter's lane is among.
    pub(crate) fn lanes<'a>(&self, session: &'a mut Session) -> Result<&'a mut Vec<AutomationLane>, CommandError> {
        let channel = device_channel(session, &json!({ "track": self.track.0 }))?;
        match self.device {
            None => Ok(&mut channel.automation),
            Some(index) => Ok(&mut channel.devices.get_mut(index).ok_or("the device is missing")?.automation),
        }
    }

    pub(crate) fn matches(&self, lane: &AutomationLane) -> bool {
        match &self.kind {
            Kind::Plugin(id) => param_id(&lane.param) == Some(*id),
            _ => lane.param == self.param,
        }
    }

    fn lane<'a>(&self, session: &'a mut Session) -> Result<&'a mut AutomationLane, CommandError> {
        let name = self.param.clone();
        self.lanes(session)?
            .iter_mut()
            .find(|l| self.matches(l))
            .ok_or_else(|| format!("{name} has no automation; automation.addPoint makes it").into())
    }
}

fn beat(params: &Value) -> Result<f64, CommandError> {
    let beat = Args::new(params).f64("beat")?;
    if !(0.0..=MAX_START_BEAT).contains(&beat) {
        return Err(format!("beat must be from 0 to {MAX_START_BEAT}, got {beat}").into());
    }
    Ok(beat)
}

/// `params["curve"]`: four numbers (the two control points), each from -0.5 to 1.5 as a split can
/// give ([`CONTROL_MIN`], [`CONTROL_MAX`]), or one bend from -1 to 1 for the mirrored curve.
pub(crate) fn curve(params: &Value) -> Result<Option<Curve>, CommandError> {
    let bad = || {
        format!("curve must be [x1, y1, x2, y2], each from {CONTROL_MIN} to {CONTROL_MAX}, or a bend from -1 to 1")
            .into()
    };
    match Args::new(params).value("curve") {
        None => Ok(None),
        Some(Value::Array(list)) => {
            let values: Option<Vec<f64>> = list.iter().map(Value::as_f64).collect();
            let values: [f64; 4] = values.and_then(|v| v.try_into().ok()).ok_or_else(bad)?;
            Curve::from_array(values).map(Some).ok_or_else(bad)
        }
        Some(_) => {
            let bend = Args::new(params).f64("curve")?;
            if !(-1.0..=1.0).contains(&bend) {
                return Err(bad());
            }
            Ok(Some(Curve::bend(bend)))
        }
    }
}

/// A segment moves evenly along the parameter's control, as the engine plays it
/// (`docs/spec/automation.md` › Lanes and points).
impl Taper for Kind {
    fn position(&self, value: f64) -> f64 {
        match self {
            Kind::Volume => VolumeTaper.position(value),
            Kind::Builtin(info) => info.to_normalized(value),
            Kind::Sd(p) if log_control(p) => (value.clamp(p.min, p.max) / p.min).ln() / (p.max / p.min).ln(),
            _ => value,
        }
    }
    fn value(&self, position: f64) -> f64 {
        match self {
            Kind::Volume => VolumeTaper.value(position),
            // A whole-number parameter moves along the line, through values between its numbers;
            // the engine cuts the fraction off as it plays (`ParamInfo::played`).
            Kind::Builtin(info) if matches!(info.kind, suhina_device_api::ParamKind::Integer) => {
                info.min + position.clamp(0.0, 1.0) * (info.max - info.min)
            }
            Kind::Builtin(info) => info.from_normalized(position),
            Kind::Sd(p) if log_control(p) => p.min * (p.max / p.min).powf(position.clamp(0.0, 1.0)),
            _ => position,
        }
    }
}

/// Whether a data-only parameter moves on a logarithmic control.
fn log_control(p: &suhina_device_sdk::Parameter) -> bool {
    use suhina_device_sdk::ParameterControl::{LogKnob, LogSlider};
    matches!(p.control, LogKnob | LogSlider) && p.min > 0.0 && p.max > p.min
}

impl Kind {
    /// Whether each point's value holds until the next (on/off and choices, the mute).
    fn stepped(&self, param: &str) -> bool {
        match self {
            Kind::Plain => param == MUTE,
            Kind::Builtin(info) => {
                matches!(info.kind, suhina_device_api::ParamKind::Toggle | suhina_device_api::ParamKind::Choice(_))
            }
            Kind::Sd(p) => p.control.is_stepped(),
            Kind::Volume | Kind::Plugin(_) => false,
        }
    }
}

/// A value from `params[name]`: a number, or for the volume also "-inf"; for the mute also
/// true or false.
fn value(params: &Value, name: &str) -> Result<f64, CommandError> {
    match Args::new(params).value(name) {
        Some(Value::String(s)) if s == "-inf" => Ok(f64::NEG_INFINITY),
        Some(Value::Bool(b)) => Ok(if *b { 1.0 } else { 0.0 }),
        _ => Args::new(params).f64(name),
    }
}

/// A lane's points, each with its id (#763 › 1).
pub(crate) type Points = IdList<PointId, AutomationPoint>;

/// The point `item` names on a lane of `points`: its index (from 0, in beat order), or
/// `{"id": n}` with its id, found where it is now (#763 › 1).
pub(crate) fn point_at(item: &Value, points: &Points) -> Result<usize, CommandError> {
    find_one(points, PointId, item).map_err(point_miss)
}

/// What a point that was not found says.
fn point_miss(miss: Miss) -> CommandError {
    match miss {
        Miss::Id(id) => format!("the lane has no point with id {id}").into(),
        Miss::NotANumber => "a point is its index, from 0, as in automation.list, or {\"id\": n}".into(),
        Miss::Range { index, count } => format!("the lane has no point {index}; it has {count}").into(),
    }
}

fn point_index(params: &Value, points: &Points) -> Result<usize, CommandError> {
    point_at(params.get("point").ok_or("point must name a point, as in automation.list")?, points)
}

pub(crate) fn add_point(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let target = target(session, params)?;
    target.ensure_can_write()?;
    let beat = beat(params)?;
    let given = match Args::new(params).value("value") {
        None => None,
        Some(_) => Some(target.store(session, value(params, "value")?)?),
    };
    let curve = curve(params)?;
    let lanes = target.lanes(session)?;
    let lane = match lanes.iter().position(|l| target.matches(l)) {
        Some(index) => lanes.get_mut(index).ok_or("the lane is missing")?,
        None if given.is_none() => return Err("the lane has no envelope yet; give a value".into()),
        None => {
            lanes.push(AutomationLane::new(target.param.clone()));
            lanes.last_mut().ok_or("the lane is missing")?
        }
    };
    if lane.points.len() >= MAX_POINTS {
        return Err(format!("a lane holds at most {MAX_POINTS} points").into());
    }
    let point = match given {
        Some(value) => AutomationPoint { beat, value, curve: curve.unwrap_or_default() },
        None => {
            let mut point = on_envelope(lane, beat, &target)?;
            point.curve = curve.unwrap_or(point.curve);
            point
        }
    };
    let index = lane.insert(point);
    let enabled = lane.enabled;
    if let Some(shape) = Args::new(params).raw_str("shape") {
        if crate::automation_range::shape_points(shape).is_none() {
            return Err(format!("no shape {shape:?}; automation.insertShape lists them").into());
        }
        crate::automation_range::shape_new_segment(session, &target, index, shape)?;
    }
    // The new point's id, for the commands that name it next (#763 › 1).
    let lane = target.lanes(session)?.iter().find(|l| target.matches(l));
    let (points, id) = lane.map_or((0, None), |l| (l.points.len(), l.points.id(index).map(|p| p.0)));
    Ok(json!({ "param": target.param, "point": index, "id": id, "points": points, "enabled": enabled }))
}

/// A point at `beat` on `lane`'s envelope, so it plays as before: the envelope's value there, and
/// on a bent segment the curve's second half, the segment's first point taking the first half
/// (`docs/spec/automation.md` › Splitting a segment).
fn on_envelope(lane: &mut AutomationLane, beat: f64, target: &Target) -> Result<AutomationPoint, CommandError> {
    let stepped = target.kind.stepped(&target.param);
    let value = lane.value_at(beat, stepped, &target.kind).ok_or("the lane has no envelope yet; give a value")?;
    let index = lane.points.partition_point(|p| p.beat <= beat).checked_sub(1);
    let segment = index.and_then(|i| Some((i, *lane.points.get(i)?, *lane.points.get(i + 1)?)));
    let Some((i, a, b)) = segment.filter(|(_, a, b)| !stepped && b.beat > a.beat && a.value != b.value) else {
        return Ok(AutomationPoint::new(beat, value));
    };
    // At the segment's first point's beat the new point starts the segment, so it takes its curve.
    let fraction = (beat - a.beat) / (b.beat - a.beat);
    let Some(cut) = a.curve.split(fraction) else {
        if fraction > 0.0 && fraction < 1.0 {
            return Err("the segment's curve overshoots its points, so a point cannot be added on it without changing it; give a value".into());
        }
        return Ok(AutomationPoint { beat, value, curve: a.curve });
    };
    let (from, to) = (target.kind.position(a.value), target.kind.position(b.value));
    if let Some(first) = lane.points.get_mut(i) {
        first.curve = cut.before;
    }
    Ok(AutomationPoint { beat, value: target.kind.value(from + (to - from) * cut.share), curve: cut.after })
}

pub(crate) fn move_point(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let target = target(session, params)?;
    target.ensure_can_write()?;
    let new_beat = if Args::new(params).has("beat") { Some(beat(params)?) } else { None };
    let new_value = match Args::new(params).value("value") {
        None => None,
        Some(_) => Some(target.store(session, value(params, "value")?)?),
    };
    let new_curve = curve(params)?;
    if new_beat.is_none() && new_value.is_none() && new_curve.is_none() {
        return Err("give a new beat, value or curve".into());
    }
    let lane = target.lane(session)?;
    let index = point_index(params, &lane.points)?;
    // Taken out and put back with its id: a moved point stays the same point.
    let mut taken = lane.points.take(index);
    let point = &mut taken.value;
    point.beat = new_beat.unwrap_or(point.beat);
    point.value = new_value.unwrap_or(point.value);
    point.curve = new_curve.unwrap_or(point.curve);
    let point = *point;
    let index = lane.put_near(taken, index);
    Ok(
        json!({ "param": target.param, "point": index, "beat": point.beat, "value": target.show(point.value), "curve": point.curve.to_array() }),
    )
}

pub(crate) fn delete_point(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let target = target(session, params)?;
    let lane = target.lane(session)?;
    let index = point_index(params, &lane.points)?;
    lane.points.remove(index);
    let left = lane.points.len();
    // A lane without points is gone.
    if left == 0 {
        target.lanes(session)?.retain(|l| !target.matches(l));
    }
    Ok(json!({ "param": target.param, "points": left }))
}

/// The point indices `params["points"]` names, by index or id: each once, each on the lane.
fn point_list(params: &Value, points: &Points) -> Result<Vec<usize>, CommandError> {
    let list = Args::new(params).value("points").and_then(Value::as_array).ok_or("points must be a list of points")?;
    if list.is_empty() {
        return Err("points must name at least one point".into());
    }
    let mut indices = Vec::with_capacity(list.len().min(points.len()));
    let mut named = Named::new(points, PointId);
    for item in list {
        let index = named.at(item).map_err(point_miss)?;
        if indices.contains(&index) {
            return Err(format!("point {index} is named twice").into());
        }
        indices.push(index);
    }
    Ok(indices)
}

impl Target {
    /// A lane value moved by `delta` in the unit of the parameter's set command, kept in range.
    fn shift(&self, session: &Session, value: f64, delta: f64) -> Result<f64, CommandError> {
        match &self.kind {
            // Silence moves from the lane's bottom, so points picked at the bottom rise with the
            // rest; a level moved down to the bottom is silent, and none goes past the fader's top.
            Kind::Volume => {
                let db = to_db(value).unwrap_or(LANE_FLOOR_DB).max(LANE_FLOOR_DB) + delta;
                if db <= LANE_FLOOR_DB { Ok(0.0) } else { self.store(session, db.min(6.0)) }
            }
            Kind::Plain => {
                let (min, max) = mixer_range(&self.param).unwrap_or((value, value));
                self.store(session, (value + delta).clamp(min, max))
            }
            Kind::Builtin(_) | Kind::Sd(_) | Kind::Plugin(_) => self.store(session, value + delta),
        }
    }
}

/// Moves several points of one lane together, by `beats` and by `value` (in the unit of the
/// parameter's set command), in one undo step. Values are kept in the parameter's range; beats
/// must stay inside the arrangement.
pub(crate) fn move_points(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let target = target(session, params)?;
    target.ensure_can_write()?;
    let beats = Args::new(params).opt_f64("beats")?.unwrap_or(0.0);
    let delta = Args::new(params).opt_f64("value")?.unwrap_or(0.0);
    let curve = curve(params)?;
    if beats == 0.0 && delta == 0.0 && curve.is_none() {
        return Err("give beats or value to move the points by, or a curve".into());
    }
    let mut points = target.lane(session)?.points.clone();
    let indices = point_list(params, &points)?;
    let mut moved = Vec::with_capacity(indices.len());
    for &index in &indices {
        let mut point = *points.get(index).ok_or("the point is missing")?;
        point.beat += beats;
        if !(0.0..=MAX_START_BEAT).contains(&point.beat) {
            return Err(
                format!("point {index} would move to beat {}, outside 0 to {MAX_START_BEAT}", point.beat).into()
            );
        }
        if delta != 0.0 {
            point.value = target.shift(session, point.value, delta)?;
        }
        point.curve = curve.unwrap_or(point.curve);
        moved.push(point);
    }
    // The points left in place, then the moved ones in their order in the lane, so points that
    // shared a beat keep their order (the jump between them). Moved later, they go before the
    // points that stayed at their beat (they come from before them); moved earlier, after them;
    // moved only in value, each stays where it was. A tag is the point's place in the request,
    // `None` a point that stayed.
    if beats == 0.0 {
        let lane = target.lane(session)?;
        for (&index, point) in indices.iter().zip(moved) {
            if let Some(slot) = lane.points.get_mut(index) {
                *slot = point;
            }
        }
        return Ok(json!({ "param": target.param, "points": indices }));
    }
    // The moved points are taken out with their ids, given their new values and put back, so
    // each stays the same point (#763 › 1).
    let mut sorted: Vec<(usize, usize)> = indices.iter().copied().enumerate().map(|(order, i)| (i, order)).collect();
    sorted.sort_unstable();
    let mut taken: Vec<Option<Entry<PointId, AutomationPoint>>> = (0..indices.len()).map(|_| None).collect();
    for (index, order) in sorted.into_iter().rev() {
        let mut entry = points.take(index);
        if let Some(point) = moved.get(order) {
            entry.value = *point;
        }
        if let Some(slot) = taken.get_mut(order) {
            *slot = Some(entry);
        }
    }
    let mut tagged: Vec<(Entry<PointId, AutomationPoint>, Option<usize>)> =
        points.take_range(0..points.len()).into_iter().map(|p| (p, None)).collect();
    let mut in_lane: Vec<(usize, Entry<PointId, AutomationPoint>)> =
        taken.into_iter().enumerate().filter_map(|(order, e)| e.map(|e| (order, e))).collect();
    in_lane.sort_by_key(|(order, _)| indices.get(*order).copied().unwrap_or(usize::MAX));
    for (order, entry) in in_lane {
        let point = entry.value;
        let at = if beats > 0.0 {
            tagged
                .partition_point(|(p, tag)| p.value.beat < point.beat || (p.value.beat == point.beat && tag.is_some()))
        } else {
            tagged.partition_point(|(p, _)| p.value.beat <= point.beat)
        };
        tagged.insert(at, (entry, Some(order)));
    }
    let mut now = vec![0; indices.len()];
    for (index, (_, tag)) in tagged.iter().enumerate() {
        if let Some(slot) = tag.and_then(|order| now.get_mut(order)) {
            *slot = index;
        }
    }
    target.lane(session)?.points = IdList::from_entries(tagged.into_iter().map(|(p, _)| p).collect());
    Ok(json!({ "param": target.param, "points": now }))
}

/// Deletes several points of one lane in one undo step; the lane goes with its last point.
pub(crate) fn delete_points(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let target = target(session, params)?;
    let lane = target.lane(session)?;
    let mut indices = point_list(params, &lane.points)?;
    indices.sort_unstable();
    for index in indices.into_iter().rev() {
        lane.points.remove(index);
    }
    let left = lane.points.len();
    if left == 0 {
        target.lanes(session)?.retain(|l| !target.matches(l));
    }
    Ok(json!({ "param": target.param, "points": left }))
}

pub(crate) fn clear(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let has_param = Args::new(params).has("param");
    if has_param {
        let target = target(session, params)?;
        let lanes = target.lanes(session)?;
        let before = lanes.len();
        lanes.retain(|l| !target.matches(l));
        return Ok(json!({ "cleared": before - lanes.len() }));
    }
    // Every lane of the mixer, or of the device.
    let track = track_or_main_id(&session.project, params)?;
    let device = match Args::new(params).value("device") {
        None => None,
        Some(_) => Some(device_index(channel_of(session, track)?.devices.len(), params)?),
    };
    let channel = device_channel(session, params)?;
    let lanes = match device {
        None => &mut channel.automation,
        Some(index) => &mut channel.devices.get_mut(index).ok_or("the device is missing")?.automation,
    };
    let cleared = lanes.len();
    lanes.clear();
    Ok(json!({ "cleared": cleared }))
}

pub(crate) fn set_enabled(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let enabled = Args::new(params).bool("enabled")?;
    let target = target(session, params)?;
    if enabled {
        target.ensure_can_write()?;
    }
    let lane = target.lane(session)?;
    lane.enabled = enabled;
    Ok(json!({ "param": target.param, "enabled": enabled }))
}

/// Every lane of a track: its mixer's, then each device's.
pub(crate) fn list(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let track = track_or_main_id(&session.project, params)?;
    let channel = channel_of(session, track)?;
    let lanes = |lanes: &[AutomationLane], volume_db: bool| -> Vec<Value> {
        lanes
            .iter()
            .map(|lane| {
                let show = |v: f64| {
                    if volume_db && lane.param == VOLUME { to_db(v).map_or(json!("-inf"), |db| json!(db)) } else { json!(v) }
                };
                json!({
                    "param": lane.param,
                    "enabled": lane.enabled,
                    "points": lane.points.entries().map(|(id, p)| json!({ "id": id.0, "beat": p.beat, "value": show(p.value), "curve": p.curve.to_array() })).collect::<Vec<_>>(),
                })
            })
            .collect()
    };
    let devices: Vec<Value> = channel
        .devices
        .iter()
        .enumerate()
        .filter(|(_, d)| !d.automation.is_empty())
        .map(|(index, d)| json!({ "device": index, "name": d.name, "lanes": lanes(&d.automation, false) }))
        .collect();
    Ok(json!({ "mixer": lanes(&channel.automation, true), "devices": devices }))
}

/// A manual change to a parameter that follows a lane turns the lane off, so the value set by
/// hand holds until `automation.setEnabled` turns it on again. Returns whether it did.
pub(crate) fn override_lane(lanes: &mut [AutomationLane], matches: impl Fn(&AutomationLane) -> bool) -> bool {
    match lanes.iter_mut().find(|l| matches(l) && l.enabled && !l.points.is_empty()) {
        Some(lane) => {
            lane.enabled = false;
            true
        }
        None => false,
    }
}
