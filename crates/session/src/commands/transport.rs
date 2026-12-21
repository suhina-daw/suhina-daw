// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The `record.*`, `transport.*` commands, and what runs them here.

use super::*;

pub(super) static COMMANDS: &[CommandSpec] = &[
    CommandSpec {
        id: "transport.setSwing",
        label: "Set the project's swing: every MIDI clip that has no swing of its own delays every second sixteenth of each eighth by it when it plays; the notes do not move",
        params: &[
            param(
                "amount",
                ParamType::Number,
                "percent, 0 to 100: 0 is straight, 100 delays the second sixteenth of each eighth by half a sixteenth (about 67 is the triplet)",
            ),
            GESTURE,
        ],
        kind: CommandKind::EDIT,
        run: crate::swing::set_project_swing,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "transport.setTempo",
        label: "Set the project tempo",
        params: &[param("bpm", ParamType::Number, "beats per minute, 20 to 999"), GESTURE],
        kind: CommandKind::EDIT,
        run: set_tempo,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "transport.setTimeSignature",
        label: "Set the time signature the song starts in (bar 1); later changes stay at their bars",
        params: &[
            param("numerator", ParamType::Integer, "beats in a bar, 1 to 99"),
            param("denominator", ParamType::Integer, "the note value of a beat: 1, 2, 4, 8 or 16"),
            GESTURE,
        ],
        kind: CommandKind::EDIT,
        run: crate::tempo::set_start_signature,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "transport.setLoop",
        label: "Set the arrangement's loop region, the span playback repeats while looping is on",
        params: &[
            param("start", ParamType::Number, "where the loop starts, in beats from the beginning, 0 … 120000"),
            param("end", ParamType::Number, "where it ends, in beats, after start and at most 120000"),
            optional("enabled", ParamType::Bool, "true turns looping on, false off (default: as it is)"),
            GESTURE,
        ],
        kind: CommandKind::EDIT,
        run: set_loop,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "transport.setLoopEnabled",
        label: "Turn looping on or off; on without a loop region first makes one over the first 4 bars",
        params: &[optional("enabled", ParamType::Bool, "true turns looping on, false off (default: the other way)")],
        kind: CommandKind::EDIT,
        run: set_loop_enabled,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "transport.play",
        label: "Start the transport from the play start marker (beat 0 unless moved), or from an arrangement clip's start: the arrangement plays, launches follow the beat",
        params: &[
            optional(
                "from",
                ParamType::Text,
                "marker (default): from the play start marker; clip: the marker moves to the start of the clip track and index name, and playback starts there",
            ),
            optional(
                "clip",
                ParamType::Clip,
                "with from: clip, the clip's id from project.clips, or a name only one clip has",
            ),
            optional("track", ParamType::Track, "with from: clip and index, the clip's track (id or name)"),
            optional(
                "index",
                ParamType::Integer,
                "with from: clip and track, the clip's index on the track, from project.clips (deprecated, use clip; to be removed, ADR 0025 › 4)",
            ),
        ],
        kind: CommandKind::TRANSPORT,
        run: play,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "transport.stop",
        label: "Stop the transport, the arrangement and every launched clip at once; stopping while stopped moves the play start marker to beat 0",
        params: &[optional(
            "return",
            ParamType::Text,
            "marker (default): the playhead goes back to the play start marker; here: the marker moves to where the playhead stopped",
        )],
        kind: CommandKind::TRANSPORT,
        run: stop,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "transport.setPosition",
        label: "Move the play start marker, where the transport starts; while playing, playback jumps there at once",
        params: &[param("beats", ParamType::Number, "beats from the beginning, 0 … 120000")],
        kind: CommandKind::TRANSPORT,
        run: set_position,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "transport.setStart",
        label: "Move the play start marker, where the next start begins; while playing, playback goes on where it is",
        params: &[param("beats", ParamType::Number, "beats from the beginning, 0 … 120000")],
        kind: CommandKind::TRANSPORT,
        run: set_start,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "transport.jump",
        label: "Seek: while playing, playback jumps to a beat at the next boundary of the global launch quantization (at once with none), the play start marker with it; stopped, the marker moves there",
        params: &[param("beats", ParamType::Number, "beats from the beginning, 0 … 120000")],
        kind: CommandKind::TRANSPORT,
        run: jump,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "transport.followTempoMap",
        label: "Play the arrangement's tempo and time signature again after a launched scene's tempo or time signature took over; starting the transport does the same",
        params: &[],
        kind: CommandKind::TRANSPORT,
        run: follow_tempo_map,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "transport.setMetronome",
        label: "Turn the metronome on or off (toggles when on is left out): a click on every beat while playing, higher on the bar",
        params: &[
            optional("on", ParamType::Bool, "true turns the click on, false off (default: the other way)"),
            optional(
                "db",
                ParamType::Decibels,
                "click level in dB, at most +6; keeps the current level (-6 at first) if left out",
            ),
            optional(
                "sound",
                ParamType::Text,
                "the id of the sound every beat plays (transport.metronomeSounds lists them): beep (the first), wood, soft, muted, deep, tick, knock or a library sound, library/<folder>/<file>; keeps it if left out",
            ),
            optional(
                "accent",
                ParamType::Text,
                "the id of the sound a bar's first beat plays, or higher (the first) for the beat's sound higher; keeps it if left out",
            ),
            optional(
                "route",
                ParamType::Text,
                "where the click joins the output: pre-fader (the first: past the main channel, which leaves it alone), post-fader (past the main channel's devices, at its fader and mute), cue (only the cue output, when it has outputs of its own) or through-main (into the main channel, its devices too); keeps it if left out",
            ),
        ],
        kind: CommandKind::TRANSPORT,
        run: set_metronome,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "transport.metronomeSounds",
        label: "List the metronome's sounds by family: the built-in ones, then each folder of the library's Sounds/Metronome, its sound files the family's sounds",
        params: &[],
        kind: CommandKind::READ,
        run: metronome_sounds,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "transport.record",
        label: "Record every armed track into the arrangement from the playhead (from the play start marker after the count-in when stopped), or end every take; each take is one undo step",
        params: &[param("on", ParamType::Bool, "true starts recording, false ends every take")],
        kind: CommandKind::TRANSPORT,
        run: crate::recording::record_arrangement,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "transport.setCountIn",
        label: "Set the count-in recording waits for when it starts the transport: 0 (none), 1, 2 or 4 bars of clicks",
        params: &[param("bars", ParamType::Integer, "0, 1, 2 or 4")],
        kind: CommandKind::TRANSPORT,
        run: crate::recording::set_count_in,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "record.state",
        label: "What is being recorded: whether the arrangement records, each take (track, slot or arrangement, start and end beat, notes, frames, file), the count-in setting and the beats it has left",
        params: &[],
        // A reading: a surface program's record light follows it (#1677).
        kind: CommandKind::READ,
        run: crate::recording::record_state,
        policy: Policy::DEFAULT,
    },
];

fn set_tempo(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let bpm = Args::new(params).f64("bpm")?;
    if !(20.0..=999.0).contains(&bpm) {
        return Err(format!("bpm must be between 20 and 999, got {bpm}").into());
    }
    // Unwarped audio plays at its file's speed: its clips keep their seconds, so they span
    // more or fewer beats at the new tempo (#830).
    let before = crate::audio_timing::mappings(&session.project);
    session.project.transport.tempo_bpm = bpm;
    crate::audio_timing::follow_all(&mut session.project, &before);
    Ok(json!({ "tempo_bpm": bpm }))
}

fn set_loop_enabled(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let transport = &mut session.project.transport;
    let enabled = optional_enabled(params)?.unwrap_or(!transport.loop_enabled);
    if enabled && transport.loop_range.is_none() {
        let signature = transport.time_signature;
        let bar = f64::from(signature.numerator) * 4.0 / f64::from(signature.denominator.max(1));
        let end = if bar.is_finite() && bar > 0.0 { (4.0 * bar).min(MAX_START_BEAT) } else { 16.0 };
        transport.loop_range = Some(LoopRange { start: 0.0, end });
    }
    transport.loop_enabled = enabled;
    Ok(loop_value(&session.project))
}

fn set_metronome(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let on = Args::new(params).opt_bool("on")?.unwrap_or(!session.live.metronome.0);
    // Without a level the metronome keeps the one it has (-6 dB to begin with).
    let gain = match Args::new(params).value("db") {
        None => None,
        Some(_) => {
            let db = Args::new(params).f64_or_neg_infinity("db")?;
            if db > 6.0 {
                return Err(format!("db must be at most +6, got {db}").into());
            }
            Some(if db < -150.0 { 0.0 } else { 10f64.powf(db / 20.0) })
        }
    };
    let sound = match Args::new(params).value("sound") {
        None => None,
        Some(Value::String(id)) => Some(id.clone()),
        Some(other) => return Err(format!("sound must be a sound's id, got {other}").into()),
    };
    // `None` keeps the accent; `Some(None)` is the beat's sound, higher.
    let accent = match Args::new(params).value("accent") {
        None => None,
        Some(Value::String(id)) if id == "higher" => Some(None),
        Some(Value::String(id)) => Some(Some(id.clone())),
        Some(other) => return Err(format!("accent must be higher or a sound's id, got {other}").into()),
    };
    // The new clicks are read before anything changes, so a sound that cannot be read leaves
    // the metronome as it was.
    let clicks = if sound.is_some() || accent.is_some() {
        let sound = sound.clone().unwrap_or_else(|| session.live.metronome.2.clone());
        let accent = accent.clone().unwrap_or_else(|| session.live.accent.clone());
        let beat = if sound == session.live.metronome.2 {
            session.live.clicks.click(false).clone()
        } else {
            crate::metronome_sounds::click(session.library_base(), &sound).map_err(CommandError::new)?
        };
        let bar = accent
            .as_deref()
            .map(|id| {
                if accent == session.live.accent {
                    Ok(session.live.clicks.click(true).clone())
                } else {
                    crate::metronome_sounds::click(session.library_base(), id).map_err(CommandError::new)
                }
            })
            .transpose()?;
        let set = suhina_engine::ClickSet::new(beat, bar);
        Some((sound, accent, std::sync::Arc::new(set)))
    } else {
        None
    };
    let routes = || suhina_engine::ClickRoute::ALL.map(|r| r.name()).join(", ");
    let route = match Args::new(params).value("route") {
        None => None,
        Some(Value::String(name)) => Some(
            suhina_engine::ClickRoute::from_name(name)
                .ok_or_else(|| CommandError::new(format!("route must be one of {}, got {name}", routes())))?,
        ),
        Some(other) => return Err(format!("route must be one of {}, got {other}", routes()).into()),
    };
    send(session, LaunchCommand::SetMetronome { on, gain: gain.map(|g| g as f32) })?;
    // A later queue can be full. Mirror each accepted update before attempting the next one.
    session.live.metronome.0 = on;
    if let Some(gain) = gain {
        session.live.metronome.1 = to_db(gain).unwrap_or(f64::NEG_INFINITY);
    }
    if let Some((sound, accent, set)) = clicks {
        session.player_mut()?.set_clicks(std::sync::Arc::clone(&set))?;
        session.live.metronome.2 = sound;
        session.live.accent = accent;
        session.live.clicks = set;
    }
    if let Some(route) = route {
        send(session, LaunchCommand::SetClickRoute(route))?;
        session.live.click_route = route;
    }
    let (_, db, ref sound) = session.live.metronome;
    Ok(json!({
        "metronome": on,
        "db": if db.is_finite() { json!(db) } else { json!("-inf") },
        "sound": sound,
        "accent": session.live.accent.as_deref().unwrap_or("higher"),
        "route": session.live.click_route.name(),
    }))
}

fn metronome_sounds(session: &mut Session, _: &Value) -> Result<Value, CommandError> {
    let folder = session.library_base().map(|base| crate::metronome_folder(base).display().to_string());
    let families: Vec<Value> = session
        .find_metronome_sounds()
        .iter()
        .map(|family| {
            json!({
                "name": family.name,
                "folder": family.folder,
                "sounds": family.sounds.iter().map(|(id, name)| json!({ "id": id, "name": name })).collect::<Vec<_>>(),
            })
        })
        .collect();
    Ok(json!({ "families": families, "library": folder }))
}

fn set_position(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let beats = Args::new(params).f64("beats")?;
    if !(0.0..=MAX_START_BEAT).contains(&beats) {
        return Err(format!("beats must be between 0 and {MAX_START_BEAT}, got {beats}").into());
    }
    send(session, LaunchCommand::SetPosition { beat: beats })?;
    Ok(json!({ "start_beat": beats }))
}

fn set_start(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let beats = Args::new(params).f64("beats")?;
    if !(0.0..=MAX_START_BEAT).contains(&beats) {
        return Err(format!("beats must be between 0 and {MAX_START_BEAT}, got {beats}").into());
    }
    send(session, LaunchCommand::SetStart { beat: beats })?;
    Ok(json!({ "start_beat": beats }))
}

fn jump(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let beats = Args::new(params).f64("beats")?;
    if !(0.0..=MAX_START_BEAT).contains(&beats) {
        return Err(format!("beats must be between 0 and {MAX_START_BEAT}, got {beats}").into());
    }
    send(session, LaunchCommand::JumpOnGrid { beat: beats })?;
    Ok(json!({ "beats": beats }))
}

fn follow_tempo_map(session: &mut Session, _: &Value) -> Result<Value, CommandError> {
    send(session, LaunchCommand::FollowTempoMap)?;
    Ok(json!({ "follows_tempo_map": true }))
}
