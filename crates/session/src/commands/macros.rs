// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The `macro.*` commands of device groups; what runs them is in `crate::macros`.

use super::*;

const MACRO: Param = param("macro", ParamType::Integer, "the macro, from 1 to 8");
const TARGET: Param = param(
    "target",
    ParamType::DevicePath,
    "a device inside the group: its path relative to the group, such as \"0/1\" (branch 0, device 1; \"0/1/1/0\" goes on into a nested group), or {\"id\": its device_id}",
);
const MAPPED_PARAM: Param = param(
    "param",
    ParamType::Text,
    "the target's parameter id, as device.setParam takes it: a built-in or .sd device's, a nested group's (macro.1 to macro.8, mix, gain), or a running plug-in's number",
);

pub(super) static COMMANDS: &[CommandSpec] = &[
    CommandSpec {
        id: "macro.rename",
        label: "Rename a macro of a device group",
        params: &[TRACK, GROUP, MACRO, param("name", ParamType::Text, "the new name")],
        kind: CommandKind::EDIT,
        run: crate::macros::rename,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "macro.map",
        label: "Map a parameter of a device inside a device group to one of its macros: the parameter follows the macro from then on, over the part of its travel from min to max, and device.setParam on it is refused; one macro per parameter",
        params: &[
            TRACK,
            GROUP,
            MACRO,
            TARGET,
            MAPPED_PARAM,
            optional(
                "min",
                ParamType::Number,
                "where on the parameter's 0..1 travel the macro at 0 puts it (default 0)",
            ),
            optional(
                "max",
                ParamType::Number,
                "where on the parameter's 0..1 travel the macro at 1 puts it (default 1); below min inverts the mapping",
            ),
        ],
        kind: CommandKind::EDIT,
        run: crate::macros::map,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "macro.unmap",
        label: "Remove one mapping of a device group's macro; the parameter keeps its current value",
        params: &[TRACK, GROUP, MACRO, TARGET, MAPPED_PARAM],
        kind: CommandKind::EDIT,
        run: crate::macros::unmap,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "macro.list",
        label: "List a device group's eight macros: each one's name, value and mappings, with the targets' names and current values",
        params: &[TRACK, GROUP],
        kind: CommandKind::READ,
        run: crate::macros::list,
        policy: Policy::DEFAULT,
    },
];
