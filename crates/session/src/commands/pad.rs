// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The `pad.*` commands; what runs them is in the modules they name.

use super::*;

pub(super) static COMMANDS: &[CommandSpec] = &[
    CommandSpec {
        id: "pad.setNote",
        label: "Set the note a drum kit's pad plays; a Sampler on the pad follows when its root was the old note",
        params: &[TRACK, GROUP, PAD, param("key", ParamType::Integer, "the MIDI note, from 0 to 127"), GESTURE],
        kind: CommandKind::EDIT,
        run: device_groups::pad_set_note,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "pad.setVelocityRange",
        label: "Set the MIDI velocities a drum kit pad plays, from 1 to 127",
        params: &[
            TRACK,
            GROUP,
            PAD,
            param("low", ParamType::Integer, "the lowest velocity, from 1 to 127"),
            param("high", ParamType::Integer, "the highest velocity, from low to 127"),
            GESTURE,
        ],
        kind: CommandKind::EDIT,
        run: device_groups::pad_set_velocity_range,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "pad.setChoke",
        label: "Set a drum kit pad's own choke group, 1 to 16, or clear it with 0: a note on a pad in a group cuts the other pads in it; with 0 the pad still joins the group its instrument declares",
        params: &[
            TRACK,
            GROUP,
            PAD,
            param("choke", ParamType::Integer, "the pad's own choke group, from 0 (none) to 16"),
        ],
        kind: CommandKind::EDIT,
        run: device_groups::pad_set_choke,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "pad.setOutNote",
        label: "Set the MIDI note a drum kit's pad sends to its instrument, or leave the trigger key as the outgoing note",
        params: &[
            TRACK,
            GROUP,
            PAD,
            optional("note", ParamType::Integer, "the outgoing MIDI note, 0 to 127; leave out for pass-through"),
            GESTURE,
        ],
        kind: CommandKind::EDIT,
        run: device_groups::pad_set_out_note,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "pad.loadSample",
        label: "Load a sample into a drum kit pad's Sampler in one undo step; an empty pad gets a Sampler at the pad's note with one-shot playback",

        params: &[TRACK, GROUP, PAD, param("path", ParamType::Path(PathKind::File), "the audio file to load")],
        kind: CommandKind::EDIT,
        run: device_groups::pad_load_sample,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "pad.clear",
        label: "Remove every device from a drum kit pad in one undo step, keeping its note, ranges, choke group and level",
        params: &[TRACK, GROUP, PAD],
        kind: CommandKind::EDIT,
        run: device_groups::pad_clear,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "pad.move",
        label: "Move a drum kit pad's chain and settings to an empty or untouched pad in one undo step; the source becomes an empty pad at its own index",
        params: &[
            TRACK,
            GROUP,
            PAD,
            param("to", ParamType::Integer, "the pad to move to, from 0, as in track.devices"),
            optional(
                "destinationKey",
                ParamType::Bool,
                "true: give the pad the destination slot's key even when the destination is a cleared pad",
            ),
        ],
        kind: CommandKind::EDIT,
        run: device_groups::pad_move,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "pad.copy",
        label: "Copy a drum kit pad's chain and settings to an empty or untouched pad in one undo step, with new device ids; the source stays",
        params: &[
            TRACK,
            GROUP,
            PAD,
            param("to", ParamType::Integer, "the pad to copy to, from 0, as in track.devices"),
            optional(
                "destinationKey",
                ParamType::Bool,
                "true: give the copy the destination slot's key even when the destination is a cleared pad",
            ),
        ],
        kind: CommandKind::EDIT,
        run: device_groups::pad_copy,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "pad.layer",
        label: "Layer a drum kit pad's chain onto another pad in a nested instrument group in one undo step; the source becomes empty",
        params: &[
            TRACK,
            GROUP,
            PAD,
            param("to", ParamType::Integer, "the pad to layer onto, from 0, as in track.devices"),
        ],
        kind: CommandKind::EDIT,
        run: device_groups::pad_layer,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "pad.swap",
        label: "Swap two drum kit pads' chains and settings in one undo step, each keeping its slot's key range",
        params: &[
            TRACK,
            GROUP,
            PAD,
            param("to", ParamType::Integer, "the pad to swap with, from 0, as in track.devices"),
        ],
        kind: CommandKind::EDIT,
        run: device_groups::pad_swap,
        policy: Policy::DEFAULT,
    },
];
