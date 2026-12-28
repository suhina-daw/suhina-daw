// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The `lfo.*` commands (`docs/spec/lfo.md`): mapping an LFO device's slots to parameters of
//! another built-in, `.sd` or hosted plug-in device on the same track, unmapping them and setting
//! their ranges and polarities. Each edit is one undo step and the playing engine hears it at
//! once.

use super::*;
use crate::modulation;

const SLOT: Param = param("slot", ParamType::Integer, "the LFO's mapping slot, from 1 to 8");
const TARGET: Param = param(
    "target",
    ParamType::DevicePath,
    "the built-in, .sd or hosted plug-in device on the same track whose parameter the LFO drives: its top-level index (a device inside a group cannot be mapped)",
);

pub(super) static COMMANDS: &[CommandSpec] = &[
    CommandSpec {
        id: "lfo.map",
        label: "Map one slot of an LFO device to a parameter of another built-in, .sd or hosted plug-in device on the same track; the mapping adds modulation on top of the base or automated value, bipolar around it by default or unipolar over its min..max span; mapping a mapped parameter again moves it here (leaving slot out keeps its slot on this LFO)",
        params: &[
            DEVICE_TRACK,
            DEVICE,
            optional(
                "slot",
                ParamType::Integer,
                "the mapping slot, from 1 to 8 (default: the existing slot when this LFO already maps the parameter, else the first empty slot)",
            ),
            TARGET,
            param("param", ParamType::Text, "the target parameter's id, from device.list"),
            optional(
                "min",
                ParamType::Number,
                "where on the parameter's 0..1 travel the LFO's 0 sits (default: what the slot already has, else 0)",
            ),
            optional(
                "max",
                ParamType::Number,
                "where on the parameter's 0..1 travel the LFO's 1 sits (default: what the slot already has, else 1; min > max inverts)",
            ),
            optional(
                "bipolar",
                ParamType::Bool,
                "swing symmetrically around the base value across max - min (default: what the slot already has, else true); false adds the min..max span directly",
            ),
        ],
        kind: CommandKind::EDIT,
        run: modulation::map,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "lfo.unmap",
        label: "Remove the mapping in one slot of an LFO device",
        params: &[DEVICE_TRACK, DEVICE, SLOT],
        kind: CommandKind::EDIT,
        run: modulation::unmap,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "lfo.setRange",
        label: "Set the part of a mapped parameter's 0..1 travel that an LFO mapping drives (min > max inverts it) and its bipolar or unipolar rule",
        params: &[
            DEVICE_TRACK,
            DEVICE,
            SLOT,
            param("min", ParamType::Number, "where on the parameter's 0..1 travel the LFO's 0 sits"),
            param("max", ParamType::Number, "where on the parameter's 0..1 travel the LFO's 1 sits"),
            optional(
                "bipolar",
                ParamType::Bool,
                "swing symmetrically around the base value across max - min, or add min..max directly when false",
            ),
            GESTURE,
        ],
        kind: CommandKind::EDIT,
        run: modulation::set_range,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "lfo.list",
        label: "List an LFO device's modulation mappings: slot, target device and parameter, and range",
        params: &[DEVICE_TRACK, DEVICE],
        kind: CommandKind::READ,
        run: modulation::list,
        policy: Policy::DEFAULT,
    },
];
