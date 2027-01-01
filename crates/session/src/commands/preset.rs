// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! `preset.*` on one project: trying a preset on a track (docs/spec/presets.md).

use super::*;

const TRY: CommandKind = CommandKind::on(Target::Project, Effect::Change);

pub(super) static COMMANDS: &[CommandSpec] = &[
    CommandSpec {
        id: "preset.try",
        label: "Try a sound without changing the project. Browse the last sound or append another effect until preset.keep or preset.endTry",
        params: &[
            DEVICE_TRACK,
            optional(
                "device",
                ParamType::DevicePath,
                "explicitly target this device. Without a target, effects play at the end of the chain",
            ),
            optional("append", ParamType::Bool, "extend the current trial with another audio effect on this track"),
            optional("effect", ParamType::Text, "a built-in audio effect id to try with its default settings"),
            optional("preset", ParamType::Path(PathKind::File), "a .preset.suhina file"),
            optional("stock", ParamType::Text, "a preset that ships with Suhina, by its key"),
        ],
        kind: TRY,
        run: crate::preset_trial::begin,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "preset.keep",
        label: "Keep the entire trial chain as one undo step",
        params: &[],
        kind: TRY,
        run: crate::preset_trial::keep,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "preset.endTry",
        label: "Discard the entire trial chain and restore the original sound",
        params: &[],
        kind: TRY,
        run: crate::preset_trial::end,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "preset.tryState",
        label: "Read the last sound, its track and device, and the number of sounds in the trial",
        params: &[],
        kind: CommandKind::READ,
        run: crate::preset_trial::state,
        policy: Policy::DEFAULT,
    },
];
