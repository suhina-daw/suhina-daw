// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The `scene.*` commands, and what runs them here.

use super::*;

pub(super) static COMMANDS: &[CommandSpec] = &[
    CommandSpec {
        id: "scene.launch",
        label: "Launch a scene: every track launches its slot in that row at the next quantisation boundary",
        params: &[SCENE],
        kind: CommandKind::TRANSPORT,
        run: launch_scene,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "scene.stop",
        label: "Stop a scene's row: every track whose slot in that row has a clip stops at the next quantisation boundary",
        params: &[SCENE],
        kind: CommandKind::TRANSPORT,
        run: stop_scene,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "scene.insert",
        label: "Insert an empty scene (a row of empty slots with stop buttons) at a position, or after the last scene",
        params: &[
            optional(
                "scene",
                ParamType::Item,
                "number the new scene gets, from 0 to one past the last scene, or {\"id\": n} with a scene_id to insert before that scene; after the last scene if left out",
            ),
            optional("name", ParamType::Text, "the new scene's name; empty if left out"),
        ],
        kind: CommandKind::EDIT,
        run: insert_scene,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "scene.duplicate",
        label: "Copy a scene, with its name, tempo, time signature and the clips in its row, to a new scene right below it",
        params: &[SCENE],
        kind: CommandKind::EDIT,
        run: duplicate_scene,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "scene.delete",
        label: "Delete a scene, or several, and the clips in their rows; at least one scene stays",
        params: &[
            optional(
                "scene",
                ParamType::Item,
                "the scene: its number, from 0, or {\"id\": n} with its scene_id; or scenes",
            ),
            optional("scenes", ParamType::Items, "several scenes, by number from 0 or {\"id\": n}, as one undo step"),
        ],
        kind: CommandKind::EDIT,
        run: delete_scene,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "scene.rename",
        label: "Rename a scene",
        params: &[SCENE, param("name", ParamType::Text, "the new name; empty clears it")],
        kind: CommandKind::EDIT,
        run: rename_scene,
        policy: Policy::UNHEARD,
    },
    CommandSpec {
        id: "scene.setTempo",
        label: "Set the tempo a scene switches the project to when it launches, or clear it",
        params: &[
            SCENE,
            optional("bpm", ParamType::Number, "20 … 999; left out or null, the scene keeps the tempo playing"),
        ],
        kind: CommandKind::EDIT,
        run: set_scene_tempo,
        policy: Policy::DEFAULT,
    },
    CommandSpec {
        id: "scene.setTimeSignature",
        label: "Set the time signature a scene switches to when it launches, or clear it",
        params: &[
            SCENE,
            optional(
                "numerator",
                ParamType::Integer,
                "beats in a bar, 1 … 99; left out with the denominator, the scene keeps the time signature playing",
            ),
            optional("denominator", ParamType::Integer, "the note value of a beat: 1, 2, 4, 8 or 16"),
        ],
        kind: CommandKind::EDIT,
        run: set_scene_time_signature,
        policy: Policy::DEFAULT,
    },
];

fn launch_scene(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let scene = scene_index(session.project(), params)?;
    send(session, LaunchCommand::LaunchScene { scene })?;
    Ok(json!({ "scene": scene, "scene_id": scene_id(session.project(), scene), "queued": "launch" }))
}

fn stop_scene(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let scene = scene_index(session.project(), params)?;
    send(session, LaunchCommand::StopScene { scene })?;
    Ok(json!({ "scene": scene, "scene_id": scene_id(session.project(), scene), "queued": "stop" }))
}

/// Scenes a project can have; inserting stops there.
const MAX_SCENES: usize = 1000;

/// Gives every launcher column one slot per scene, so a row can be inserted or removed in all of
/// them at the same index.
fn even_slots(p: &mut Project) {
    let scenes = p.launcher.scenes.len();
    for column in &mut p.launcher.columns {
        column.slots.resize_with(scenes, || Slot { clip: None, has_stop: true });
    }
}

/// An optional scene name: trimmed text, empty when left out.
fn scene_name(params: &Value) -> Result<String, CommandError> {
    match Args::new(params).value("name") {
        None => Ok(String::new()),
        Some(Value::String(name)) => Ok(name.trim().to_string()),
        Some(_) => Err("name must be a text".into()),
    }
}

fn insert_scene(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let p = &mut session.project;
    let count = p.launcher.scenes.len();
    if count >= MAX_SCENES {
        return Err(format!("the project has {count} scenes, as many as it can have").into());
    }
    let at = match opt_scene_at(p, params, "scene")? {
        None => count,
        Some(at) if at <= count => at,
        Some(_) => return Err(format!("scene must be a whole number from 0 to {count}, or {{\"id\": n}}").into()),
    };
    let name = scene_name(params)?;
    // Every track gets a slot in it, one an imported project left without a column too.
    crate::blank::columns_for_every_track(p);
    let id = p.new_scene_id()?;
    p.launcher.scenes.insert(at, Scene { id, name, ..Scene::default() });
    crate::mapping::scenes_inserted(p, at);
    for column in &mut p.launcher.columns {
        column.slots.insert(at, Slot { clip: None, has_stop: true });
    }
    Ok(json!({ "scene": at, "scene_id": id.0 }))
}

fn duplicate_scene(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let scene = scene_index(&session.project, params)?;
    let p = &mut session.project;
    if p.launcher.scenes.len() >= MAX_SCENES {
        return Err(format!("the project has {} scenes, as many as it can have", p.launcher.scenes.len()).into());
    }
    even_slots(p);
    let mut copy = p.launcher.scenes.get(scene).cloned().unwrap_or_default();
    copy.id = p.new_scene_id()?;
    p.launcher.scenes.insert(scene + 1, copy);
    crate::mapping::scenes_inserted(p, scene + 1);
    let mut next_content = p.contents.iter().map(|c| c.id.0).max().unwrap_or(0);
    for column in &mut p.launcher.columns {
        let mut slot = column.slots.get(scene).cloned().unwrap_or(Slot { clip: None, has_stop: true });
        // Each copied clip plays its own content, so editing one does not change the other.
        if let Some(clip) = slot.clip.as_mut()
            && let Some(content) = p.contents.iter().find(|c| c.id == clip.content).cloned()
        {
            next_content = next_content.checked_add(1).ok_or("the project has too many clip contents")?;
            let id = suhina_model::ContentId(next_content);
            p.contents.push(suhina_model::ClipContent { id, linked: false, ..content });
            clip.content = id;
        }
        // The copy is a new clip: it gets its own id when the command is done.
        if let Some(clip) = slot.clip.as_mut() {
            clip.id = suhina_model::ClipId::NONE;
        }
        column.slots.insert(scene + 1, slot);
    }
    Ok(json!({ "scene": scene + 1, "scene_id": scene_id(&session.project, scene + 1) }))
}

/// The scenes `params.scenes` names, by number or by id, each once, as indices in rising order;
/// every one must exist.
fn scene_indices(p: &Project, params: &Value) -> Result<Vec<usize>, CommandError> {
    let list = Args::new(params).value("scenes").and_then(Value::as_array).filter(|list| !list.is_empty());
    let list = list.ok_or("scenes must be a list of scene numbers, from 0, or {\"id\": n}")?;
    let mut scenes =
        list.iter().map(|item| scene_index(p, &json!({ "scene": item }))).collect::<Result<Vec<_>, _>>()?;
    scenes.sort_unstable();
    scenes.dedup();
    Ok(scenes)
}

fn delete_scene(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let several = Args::new(params).has("scenes");
    let scenes = match (several, Args::new(params).has("scene")) {
        (true, true) => return Err("give scene or scenes, not both".into()),
        (true, false) => scene_indices(&session.project, params)?,
        (false, _) => vec![scene_index(&session.project, params)?],
    };
    let p = &mut session.project;
    if p.launcher.scenes.len() <= scenes.len() {
        return Err(if several {
            "at least one scene stays: these are all the scenes there are".into()
        } else {
            "the last scene cannot be deleted".into()
        });
    }
    even_slots(p);
    let mut ids = Vec::with_capacity(scenes.len());
    // From the last up, so the numbers of those still to go hold.
    for &scene in scenes.iter().rev() {
        ids.push(p.launcher.scenes.remove(scene).id.0);
        crate::mapping::scene_deleted(p, scene);
        for column in &mut p.launcher.columns {
            column.slots.remove(scene);
        }
    }
    ids.reverse();
    if several {
        return Ok(json!({ "deleted": scenes, "scene_ids": ids }));
    }
    Ok(json!({ "deleted": scenes.first(), "scene_id": ids.first() }))
}

fn rename_scene(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let scene = scene_index(&session.project, params)?;
    let name = match Args::new(params).value("name") {
        Some(Value::String(name)) => name.trim().to_string(),
        _ => return Err("name must be a text (empty clears it)".into()),
    };
    if let Some(s) = session.project.launcher.scenes.get_mut(scene) {
        s.name.clone_from(&name);
    }
    Ok(json!({ "scene": scene, "scene_id": scene_id(&session.project, scene), "name": name }))
}

fn set_scene_tempo(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let scene = scene_index(&session.project, params)?;
    let bpm = Args::new(params).opt_f64("bpm")?;
    if let Some(bpm) = bpm
        && !(20.0..=999.0).contains(&bpm)
    {
        return Err(format!("bpm must be between 20 and 999, got {bpm}").into());
    }
    if let Some(s) = session.project.launcher.scenes.get_mut(scene) {
        s.tempo_bpm = bpm;
    }
    Ok(json!({ "scene": scene, "scene_id": scene_id(&session.project, scene), "tempo_bpm": bpm }))
}

fn set_scene_time_signature(session: &mut Session, params: &Value) -> Result<Value, CommandError> {
    let scene = scene_index(&session.project, params)?;
    let part = |key: &str| match Args::new(params).value(key) {
        None => Ok(None),
        Some(value) => value
            .as_u64()
            .and_then(|n| u8::try_from(n).ok())
            .map(Some)
            .ok_or_else(|| CommandError::from(format!("{key} must be a whole number"))),
    };
    let signature = match (part("numerator")?, part("denominator")?) {
        (None, None) => None,
        (Some(numerator), Some(denominator)) => {
            if !(1..=99).contains(&numerator) {
                return Err(format!("numerator must be between 1 and 99, got {numerator}").into());
            }
            if ![1, 2, 4, 8, 16].contains(&denominator) {
                return Err(format!("denominator must be 1, 2, 4, 8 or 16, got {denominator}").into());
            }
            Some(TimeSignature { numerator, denominator })
        }
        _ => return Err("give both numerator and denominator, or neither to clear the time signature".into()),
    };
    if let Some(s) = session.project.launcher.scenes.get_mut(scene) {
        s.time_signature = signature;
    }
    Ok(
        json!({ "scene": scene, "scene_id": scene_id(&session.project, scene), "time_signature": signature.map(signature_text) }),
    )
}
