// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The `pad.*Return` and `pad.setSend` commands: a drum kit's shared effect returns and the pads' sends to them.

use super::*;

pub(super) static COMMANDS: &[CommandSpec] = &[
    CommandSpec {
        id: "pad.addReturn",
        label: "Add an empty shared effect return to a drum kit; every pad gains a send to it at 0 (dry)",
        params: &[TRACK, GROUP, optional("name", ParamType::Text, "the return's name (default Return N)")],
        kind: CommandKind::EDIT,
        run: device_groups::return_add,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "pad.removeReturn",
        label: "Remove a shared effect return from a drum kit and drop its send from every pad",
        params: &[TRACK, GROUP, param("return", ParamType::Integer, "return index, from 0")],
        kind: CommandKind::EDIT,
        run: device_groups::return_remove,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "pad.renameReturn",
        label: "Rename a shared effect return of a drum kit",
        params: &[
            TRACK,
            GROUP,
            param("return", ParamType::Integer, "return index, from 0"),
            param("name", ParamType::Text, "the new name"),
        ],
        kind: CommandKind::EDIT,
        run: device_groups::return_rename,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "pad.setReturnVolume",
        label: "Set a shared effect return's output gain in decibels, as branch.setVolume",
        params: &[
            TRACK,
            GROUP,
            param("return", ParamType::Integer, "return index, from 0"),
            param("db", ParamType::Decibels, "level in dB, at most +6; \"-inf\" or below -150 is silence"),
            GESTURE,
        ],
        kind: CommandKind::EDIT,
        run: device_groups::return_set_volume,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "pad.setReturnMute",
        label: "Mute or unmute a shared effect return; a muted return keeps its effects running",
        params: &[
            TRACK,
            GROUP,
            param("return", ParamType::Integer, "return index, from 0"),
            param("mute", ParamType::Bool, "true mutes the return"),
        ],
        kind: CommandKind::EDIT,
        run: device_groups::return_set_mute,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "pad.setSend",
        label: "Set a drum kit pad's post-fader send to a shared return, 0 (dry) to 1",
        params: &[
            TRACK,
            GROUP,
            PAD,
            param("return", ParamType::Integer, "return index, from 0"),
            param("amount", ParamType::Number, "send level from 0 to 1"),
            GESTURE,
        ],
        kind: CommandKind::EDIT,
        run: device_groups::pad_set_send,
        policy: Policy::DEFAULT,
    },
];
