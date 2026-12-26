// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! A Live Set's arrangement automation: each track's envelopes become the lanes of its channel and
//! devices (`docs/spec/als-format.md` › Automation). An envelope that has no lane in Suhina is
//! named in one warning per track.

use std::collections::{HashMap, HashSet};

use roxmltree::Node;
use suhina_model::automation::{self, Curve, MAX_VOLUME, MUTE, PAN, VOLUME};
use suhina_model::{AutomationLane, AutomationPoint, Channel, Device, DeviceKind, DeviceParam, Extension, MACROS};
use suhina_plugins::protocol::MAX_PARAMS;

use crate::devices::{self, Stored};
use crate::{MAX_ENVELOPE_EVENTS, Reader, SEND_OFF, child, number, parse_number, path, value};

/// The time of an envelope's default event, before everything.
const BEFORE_EVERYTHING: f64 = -63_072_000.0;

/// Most points read from all of one track's envelopes together (each envelope also keeps to
/// [`MAX_ENVELOPE_EVENTS`]): a million is about 64 MB while they wait to become lanes, and far more
/// than a song holds.
pub(crate) const MAX_TRACK_EVENTS: usize = 1_000_000;

/// The extension that marks a plug-in device whose lanes name parameters by the ids the file
/// gave, with a line of id, tab, the plug-in's name, tab and the lane's
/// [`suhina_model::AutomationLane::fingerprint`] in hex for each: on another plug-in that stands
/// in for it the session plays such a lane, while it is still the one imported, only when the
/// plug-in has that parameter too.
const PARAMETER_IDS: &str = "ParameterIds";

/// One point of an envelope.
#[derive(Clone, Copy)]
pub(crate) struct Event {
    beat: f64,
    value: Stored,
    /// Holds until the next point: a switch (`BoolEvent`) or a choice (`EnumEvent`).
    stepped: bool,
    curve: Curve,
}

/// A track's envelopes that have points, by the id of the parameter each automates
/// (`EnvelopeTarget/PointeeId`), the points in time order.
pub(crate) type Envelopes = HashMap<String, Vec<Event>>;

/// The id an envelope names the parameter `element` by: its `AutomationTarget@Id`.
pub(crate) fn target_id<'a>(element: Node<'a, '_>) -> Option<&'a str> {
    child(element, "AutomationTarget")?.attribute("Id")
}

/// An event of an envelope, `None` when its time, value or kind cannot be read.
fn event(node: Node) -> Option<Event> {
    let beat = node.attribute("Time").and_then(parse_number)?;
    let text = node.attribute("Value")?;
    let (value, stepped) = match node.tag_name().name() {
        "FloatEvent" => (Stored::Number(parse_number(text)?), false),
        "EnumEvent" => (Stored::Number(parse_number(text)?), true),
        "BoolEvent" => (
            Stored::Flag(match text {
                "true" => true,
                "false" => false,
                _ => return None,
            }),
            true,
        ),
        _ => return None,
    };
    // A curve is on the event that starts the segment; one that cannot be read is straight.
    let control = |name: &str| node.attribute(name).and_then(parse_number);
    let curve = match (
        control("CurveControl1X"),
        control("CurveControl1Y"),
        control("CurveControl2X"),
        control("CurveControl2Y"),
    ) {
        (Some(x1), Some(y1), Some(x2), Some(y2)) if !stepped => Curve::new(x1, y1, x2, y2).unwrap_or_default(),
        _ => Curve::STRAIGHT,
    };
    Some(Event { beat, value, stepped, curve })
}

impl Reader {
    /// Reads `track`'s envelopes into [`Reader::envelopes`] for the channel and devices that are
    /// read next; `who` names the track in warnings.
    pub(crate) fn read_envelopes(&mut self, track: Node, who: &str) {
        self.envelopes.clear();
        let Some(list) = path(track, &["AutomationEnvelopes", "Envelopes"]) else { return };
        let mut unreadable = 0usize;
        let (mut staged, mut over) = (0usize, 0usize);
        for envelope in list.children().filter(|n| n.has_tag_name("AutomationEnvelope")) {
            let Some(id) = value(envelope, &["EnvelopeTarget", "PointeeId"]) else { continue };
            let Some(events) = path(envelope, &["Automation", "Events"]) else { continue };
            let mut points = Vec::new();
            for node in events.children().filter(Node::is_element).take(MAX_ENVELOPE_EVENTS) {
                // The default event holds the value before the first point, which a lane holds anyway.
                if node.attribute("Time").and_then(parse_number).is_some_and(|t| t <= BEFORE_EVERYTHING) {
                    continue;
                }
                // Many envelopes on one track must not add up past what an import holds in memory.
                if staged >= MAX_TRACK_EVENTS {
                    over += 1;
                    continue;
                }
                staged += 1;
                match event(node) {
                    Some(event) => points.push(event),
                    None => unreadable += 1,
                }
            }
            // Points on one time keep the file's order, the order a jump plays in.
            points.sort_by(|a, b| a.beat.total_cmp(&b.beat));
            if !points.is_empty() {
                self.envelopes.insert(id.to_string(), points);
            }
        }
        if unreadable > 0 {
            self.warn(format!("{who}: {unreadable} automation points could not be read; left out"));
        }
        if over > 0 {
            self.warn(format!(
                "{who}: more than {MAX_TRACK_EVENTS} automation points on one track; the last {over} are left out"
            ));
        }
    }

    /// A lane of `param` from `events`, with `values` the lane's value for each event (`None`
    /// where it has none). `None` when no point is left.
    fn lane(&mut self, who: &str, param: &str, events: &[Event], values: &[Option<f64>]) -> Option<AutomationLane> {
        let mut lane = AutomationLane::new(param);
        let mut missing = 0usize;
        for (event, value) in events.iter().zip(values) {
            let Some(value) = value.filter(|v| v.is_finite()) else {
                missing += 1;
                continue;
            };
            if lane.points.len() >= automation::MAX_POINTS {
                self.warn(format!("{who}: the {param} lane keeps its first {} points", automation::MAX_POINTS));
                break;
            }
            let curve = if event.stepped { Curve::STRAIGHT } else { event.curve };
            lane.points.push(AutomationPoint { beat: event.beat, value, curve });
        }
        if missing > 0 {
            self.warn(format!("{who}: {missing} points of the {param} lane could not be read; left out"));
        }
        (!lane.points.is_empty()).then_some(lane)
    }

    /// The channel's volume, pan and mute lanes, from the envelopes on its mixer's `Volume`, `Pan`
    /// and `Speaker`.
    pub(crate) fn mixer_lanes(&mut self, mixer: Node, channel: &mut Channel, who: &str) {
        for (element, param) in [("Volume", VOLUME), ("Pan", PAN), ("Speaker", MUTE)] {
            let Some(events) = child(mixer, element).and_then(target_id).and_then(|id| self.envelopes.remove(id))
            else {
                continue;
            };
            let values: Vec<Option<f64>> = events
                .iter()
                .map(|e| match (param, e.value) {
                    // The fader's bottom, stored as -70 dB, plays as silence (file 302).
                    (VOLUME, Stored::Number(gain)) if gain >= 0.0 => {
                        Some(if gain <= SEND_OFF { 0.0 } else { gain.min(MAX_VOLUME) })
                    }
                    (PAN, Stored::Number(pan)) => Some(pan.clamp(-1.0, 1.0)),
                    // The track's switch says it plays; the lane says it is muted.
                    (MUTE, Stored::Flag(on)) => Some(if on { 0.0 } else { 1.0 }),
                    _ => None,
                })
                .collect();
            if let Some(lane) = self.lane(who, param, &events, &values) {
                channel.automation.push(lane);
            }
        }
    }

    /// Whether the current track has an envelope on the parameter `element`.
    pub(crate) fn is_automated(&self, element: Node) -> bool {
        target_id(element).is_some_and(|id| self.envelopes.contains_key(id))
    }

    /// The lanes of a built-in device's parameters, from the envelopes on the Live device `node`
    /// it was read from, each point converted as the device's value is. An envelope that drives
    /// none of the device's parameters (its on/off switch, one that is not mapped) is left for
    /// the track's warning.
    pub(crate) fn device_lanes(&mut self, node: Node, device: &mut Device, who: &str) {
        let targets: Vec<(String, Node)> = node
            .descendants()
            .filter(|n| n.has_tag_name("AutomationTarget"))
            .filter_map(|t| Some((t.attribute("Id")?.to_string(), t.parent_element()?)))
            .filter(|(id, _)| self.envelopes.contains_key(id))
            .filter(|(_, element)| !(element.parent() == Some(node) && element.has_tag_name("On")))
            .collect();
        // A sampler's lanes that act on each other stay in the warning.
        let interacting = if devices::plays_in_sampler(node) {
            let automated: Vec<(Node, Stored)> = targets
                .iter()
                .filter_map(|(id, element)| Some((child(*element, "Manual")?, self.envelopes.get(id)?.first()?.value)))
                .collect();
            devices::interacting(node, &automated)
        } else {
            HashSet::new()
        };
        // Before the loop takes the envelopes away one by one.
        let moves = devices::SamplerMoves::of(node, |element| self.is_automated(element));
        for (id, element) in targets {
            let Some(manual) = child(element, "Manual") else { continue };
            if interacting.contains(&manual.id()) {
                continue;
            }
            let Some(events) = self.envelopes.remove(&id) else { continue };
            let stored: Vec<Stored> = events.iter().map(|e| e.value).collect();
            match devices::automated(node, manual, &stored, moves) {
                Some((driven, warnings)) => {
                    // Every point is converted with the device's other values as stored, so what
                    // those warn about is already in the track's warnings once.
                    if !warnings.is_empty() {
                        let given: HashSet<String> = self.warnings.iter().cloned().collect();
                        for warning in warnings {
                            let warning = format!("{who}: {warning}");
                            if !given.contains(&warning) {
                                self.warn(warning);
                            }
                        }
                    }
                    let mut driven = driven.into_iter();
                    if let Some((param, values)) = driven.next()
                        && let Some(lane) = self.lane(who, &param, &events, &values)
                    {
                        device.automation.push(lane);
                    }
                    for (param, values) in driven {
                        self.second_lane(who, device, &param, &events, &values);
                    }
                }
                None => {
                    self.envelopes.insert(id, events);
                }
            }
        }
    }

    /// What `events` make of `param`, a parameter they drive beside their first one (a cut's Slope
    /// beside the filter's Type). A point without a value for it needs none, as the first one says
    /// nothing of it there, so it is left out in silence. One value the whole time needs no lane:
    /// it is the device's already, or becomes it when the device has none of its own (a band that
    /// is no cut by itself), as for a saved EQ (`docs/spec/eq.md` › Projects saved before the cut
    /// slopes).
    fn second_lane(&mut self, who: &str, device: &mut Device, param: &str, events: &[Event], values: &[Option<f64>]) {
        let mut given = values.iter().flatten();
        let Some(first) = given.next().copied() else { return };
        if given.all(|v| *v == first) {
            match device.params.iter().find(|p| p.id == param) {
                Some(own) if own.value == first => return,
                Some(_) => {}
                None => {
                    device.params.push(DeviceParam::new(param, first));
                    return;
                }
            }
        }
        let (events, values): (Vec<Event>, Vec<Option<f64>>) =
            events.iter().zip(values).filter(|(_, v)| v.is_some()).map(|(e, v)| (*e, *v)).unzip();
        if let Some(lane) = self.lane(who, param, &events, &values) {
            device.automation.push(lane);
        }
    }

    /// The lanes of a hosted plug-in's parameters, by the plug-in's own parameter ids, from the
    /// envelopes on the `PluginDevice` `node`'s `ParameterList` (`docs/spec/als-format.md` ›
    /// Automation › Plug-in parameters). A lane holds the normalized value, 0 to 1. A VST2
    /// parameter's points are that; a VST3 parameter's are its plain value, which is the same
    /// only when its range is 0 to 1: only the plug-in can convert another range, so such an
    /// envelope is left for the track's warning, as is one of a parameter without an id or past
    /// the [`MAX_PARAMS`] the session reads the marks of: without its mark it would play unchecked
    /// on another plug-in (#1810).
    pub(crate) fn plugin_lanes(&mut self, node: Node, device: &mut Device, who: &str) {
        let Some(list) = child(node, "ParameterList") else { return };
        let mut ids = String::new();
        let mut taken: HashSet<u32> = HashSet::new();
        for slot in list.children().filter(|n| n.has_tag_name("PluginFloatParameter")) {
            let Some(parameter) = child(slot, "ParameterValue") else { continue };
            let Some(target) = target_id(parameter).filter(|id| self.envelopes.contains_key(*id)) else { continue };
            let Some(id) = value(slot, &["ParameterId"]).and_then(|v| v.trim().parse::<u32>().ok()) else { continue };
            let normalized = match device.kind {
                DeviceKind::Vst2 { .. } => true,
                _ => range(parameter) == Some((0.0, 1.0)),
            };
            if !normalized || taken.len() >= MAX_PARAMS || taken.contains(&id) {
                continue;
            }
            let param = id.to_string();
            let Some(events) = self.envelopes.remove(target) else { continue };
            let values: Vec<Option<f64>> = events
                .iter()
                .map(|e| match e.value {
                    Stored::Number(value) => Some(value.clamp(0.0, 1.0)),
                    Stored::Flag(_) => None,
                })
                .collect();
            if let Some(lane) = self.lane(who, &param, &events, &values) {
                let name = value(slot, &["ParameterName"]).unwrap_or_default().replace(char::is_control, " ");
                ids.push_str(&format!("{param}\t{name}\t{:016x}\n", lane.fingerprint()));
                taken.insert(id);
                device.automation.push(lane);
            }
        }
        if !ids.is_empty() {
            device.extensions.0.push(Extension {
                format: "als".into(),
                key: PARAMETER_IDS.into(),
                data: ids.into_bytes(),
            });
        }
    }

    /// The device group's `macro.1` … `macro.8` lanes, from the envelopes on the rack's first
    /// eight `MacroControls`, as their values: position / 127.
    pub(crate) fn macro_lanes(&mut self, rack: Node, device: &mut Device, who: &str) {
        for index in 0..MACROS {
            let Some(events) = child(rack, &format!("MacroControls.{index}"))
                .and_then(target_id)
                .and_then(|id| self.envelopes.remove(id))
            else {
                continue;
            };
            let values: Vec<Option<f64>> = events
                .iter()
                .map(|e| match e.value {
                    Stored::Number(position) => Some((position / 127.0).clamp(0.0, 1.0)),
                    Stored::Flag(_) => None,
                })
                .collect();
            if let Some(lane) = self.lane(who, &format!("macro.{}", index + 1), &events, &values) {
                device.automation.push(lane);
            }
        }
    }

    /// Names, in one warning, what `track`'s envelopes that became no lane automate.
    pub(crate) fn unread_envelopes(&mut self, track: Node, who: &str) {
        if self.envelopes.is_empty() {
            return;
        }
        let mut names: Vec<String> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        let targets: HashMap<&str, Node> = track
            .descendants()
            .filter(|n| n.has_tag_name("AutomationTarget"))
            .filter_map(|t| Some((t.attribute("Id")?, t.parent_element()?)))
            .collect();
        let mut ids: Vec<&String> = self.envelopes.keys().collect();
        ids.sort();
        for id in ids {
            let name = targets.get(id.as_str()).map_or_else(|| "an unknown parameter".to_string(), |e| describe(*e));
            if seen.insert(name.clone()) {
                names.push(name);
            }
        }
        self.envelopes.clear();
        self.warn(format!("{who}: automation of {} is not imported yet", names.join(", ")));
    }
}

/// The range a plug-in's parameter (`ParameterValue`) is stored in.
fn range(parameter: Node) -> Option<(f64, f64)> {
    let limit = |name| number(parameter, &["MidiControllerRange", name]);
    Some((limit("Min")?, limit("Max")?))
}

/// What the parameter `element` of the `PluginDevice` `device` is, for a warning: by the names
/// the file has, and with its range when that is why it has no lane.
fn describe_plugin(device: Node, element: Node) -> String {
    let info = path(device, &["PluginDesc"]).and_then(|d| d.children().find(Node::is_element));
    let plugin = info
        .and_then(|i| value(i, &["Name"]).or_else(|| value(i, &["PlugName"])))
        .filter(|n| !n.is_empty())
        .unwrap_or("a plug-in");
    if element.has_tag_name("On") {
        return format!("{plugin}'s on/off switch");
    }
    let name = element
        .parent()
        .and_then(|slot| value(slot, &["ParameterName"]))
        .filter(|n| !n.is_empty())
        .unwrap_or("parameter");
    match range(element) {
        Some((min, max)) if (min, max) != (0.0, 1.0) => {
            format!("{plugin}'s {name} (in the plug-in's own range, {min} to {max})")
        }
        _ => format!("{plugin}'s {name}"),
    }
}

/// What the parameter `element` is, for a warning.
fn describe(element: Node) -> String {
    let device = element.ancestors().skip(1).find(|n| n.parent().is_some_and(|p| p.has_tag_name("Devices")));
    match (element.tag_name().name(), device) {
        ("Send", _) => "a send".to_string(),
        (_, Some(d)) if d.has_tag_name("PluginDevice") => describe_plugin(d, element),
        ("On", Some(d)) => format!("{}'s on/off switch", d.tag_name().name()),
        (name, Some(d)) => format!("{} {name}", d.tag_name().name()),
        (name, None) => name.to_string(),
    }
}
