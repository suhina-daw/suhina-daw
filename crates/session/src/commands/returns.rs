// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The `return.*` commands; what runs them is in the modules they name.

use super::*;

pub(super) static COMMANDS: &[CommandSpec] = &[
    CommandSpec {
        id: "return.add",
        label: "Add an FX track (a return), after every other track, playing into the main channel; tracks reach it through sends",
        params: &[
            optional("name", ParamType::Text, "its name (default: A FX, B FX and so on)"),
            optional("tracks", ParamType::Tracks, "tracks to give a send to it, at -12 dB"),
        ],
        kind: CommandKind::EDIT,
        run: crate::sends::add_return,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "return.remove",
        label: "Remove an FX track and every send to it",
        params: &[RETURN],
        kind: CommandKind::EDIT,
        run: crate::sends::remove_return,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "return.rename",
        label: "Rename an FX track",
        params: &[RETURN, param("name", ParamType::Text, "the new name, not empty")],
        kind: CommandKind::EDIT,
        run: crate::sends::rename_return,
        policy: Policy::DEFAULT,
    },
];
