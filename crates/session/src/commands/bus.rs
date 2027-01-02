// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The `bus.*` commands; what runs them is in [`crate::buses`]. A bus is a track, so the
//! `track.*` commands rename, color, move, copy and delete it.

use super::*;

pub(super) static COMMANDS: &[CommandSpec] = &[CommandSpec {
    id: "bus.add",
    label: "Add a bus, a track that plays the sum of what other tracks play into it, after the last bus; and route tracks to it, as one undo step",
    params: &[
        optional("name", ParamType::Text, "its name (default: Bus, Bus 2 and so on)"),
        optional(
            "tracks",
            ParamType::Tracks,
            "the tracks to route to it; it plays into the group or bus they all played into, or else into Main",
        ),
    ],
    kind: CommandKind::EDIT,
    run: crate::buses::add_bus,
    policy: Policy::DEFAULT,
}];
