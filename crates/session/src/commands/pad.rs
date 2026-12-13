// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The `pad.*` commands; what runs them is in the modules they name.

use super::*;

pub(super) static COMMANDS: &[CommandSpec] = &[
    CommandSpec {
        id: "pad.setNote",
        label: "Set the note a drum kit's pad plays; a Sampler on the pad follows when its root was the old note",
        params: &[TRACK, GROUP, PAD, param("key", ParamType::Integer, "the MIDI note, from 0 to 127")],
        kind: CommandKind::EDIT,
        run: device_groups::pad_set_note,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "pad.setChoke",
        label: "Put a drum kit's pad in a choke group, or take it out with 0: a note on a pad in a group cuts the other pads in it",
        params: &[TRACK, GROUP, PAD, param("choke", ParamType::Integer, "the choke group, from 0 (off) to 16")],
        kind: CommandKind::EDIT,
        run: device_groups::pad_set_choke,
        policy: Policy::DEFAULT,
    },
];
