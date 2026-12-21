// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The temporary pad sample replacement commands (#1900).

use super::*;

pub(super) static COMMANDS: &[CommandSpec] = &[
    CommandSpec {
        id: "pad.beginSampleReplace",
        label: "Enter temporary sample replacement on a drum kit pad: preview candidates through the pad's chain, then accept once or cancel back to the original",
        params: &[TRACK, GROUP, PAD],
        kind: CommandKind::on(Target::Project, Effect::Change),
        run: crate::sample_audition::begin,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "pad.previewSample",
        label: "Preview a sample as a temporary replacement on the pad without an undo step (token refuses a stale decode)",
        params: &[
            TRACK,
            GROUP,
            PAD,
            param("path", ParamType::Path(PathKind::File), "the audio file to preview"),
            optional("token", ParamType::Integer, "the token from pad.beginSampleReplace or pad.sampleReplaceState"),
        ],
        kind: CommandKind::on(Target::Project, Effect::Change),
        run: crate::sample_audition::preview,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "pad.acceptSampleReplace",
        label: "Accept the previewed sample replacement as one undoable change, keeping the pad's effects, routing, note, choke and siblings",
        params: &[
            TRACK,
            GROUP,
            PAD,
            optional("token", ParamType::Integer, "the token from pad.beginSampleReplace or pad.sampleReplaceState"),
        ],
        kind: CommandKind::on(Target::Project, Effect::Change),
        run: crate::sample_audition::accept,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "pad.cancelSampleReplace",
        label: "Cancel the sample replacement and restore the pad's original sound without an undo entry",
        params: &[
            optional("track", ParamType::Track, "the track of the audition (left out cancels any)"),
            optional("device", ParamType::DevicePath, "the drum kit's path"),
            optional("pad", ParamType::Integer, "the pad index"),
            optional("token", ParamType::Integer, "the token to cancel"),
        ],
        kind: CommandKind::on(Target::Project, Effect::Change),
        run: crate::sample_audition::cancel,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "pad.sampleReplaceState",
        label: "Read the active temporary sample replacement on a drum kit pad, if any",
        params: &[],
        kind: CommandKind::READ,
        run: crate::sample_audition::state,
        policy: Policy::DEFAULT,
    },
];
