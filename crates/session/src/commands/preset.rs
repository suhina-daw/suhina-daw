// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! `preset.*` on one project: trying a preset on a track (docs/spec/presets.md).

use super::*;

const TRY: CommandKind = CommandKind::on(Target::Project, Effect::Change);

pub(super) static COMMANDS: &[CommandSpec] = &[
    CommandSpec {
        id: "preset.try",
        label: "Play a preset on a track without changing the project, until preset.keep or preset.endTry; while one is tried, moves the trial to this preset",
        params: &[
            DEVICE_TRACK,
            optional(
                "device",
                ParamType::DevicePath,
                "the device to try it in when it is the preset's device; else the first such device on the track",
            ),
            optional(
                "append",
                ParamType::Bool,
                "try an audio effect at the end of the chain, even if it is already present",
            ),
            optional("preset", ParamType::Path(PathKind::File), "a .preset.suhina file"),
            optional("stock", ParamType::Text, "a preset that ships with Suhina, by its key"),
        ],
        kind: TRY,
        run: crate::preset_trial::begin,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "preset.keep",
        label: "Put the preset being tried on its track, as one undo step",
        params: &[],
        kind: TRY,
        run: crate::preset_trial::keep,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "preset.endTry",
        label: "Stop trying a preset; the track sounds as it did before",
        params: &[],
        kind: TRY,
        run: crate::preset_trial::end,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "preset.tryState",
        label: "Read which preset is being tried, on which track and device",
        params: &[],
        kind: CommandKind::READ,
        run: crate::preset_trial::state,
        policy: Policy::DEFAULT,
    },
];
