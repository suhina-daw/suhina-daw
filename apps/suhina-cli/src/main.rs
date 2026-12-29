// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Headless Suhina CLI.

mod cmd;
mod play;
mod track_notes;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use cmd::audio::audio;
use cmd::mcp::mcp;
use cmd::plugin::{plugin, plugins};
use cmd::theme::theme;

use suhina_automation::{SuhinaMcp, Workspace, render_wavs, scene_as_arrangement};
use suhina_engine::AudioPool;
use suhina_engine::model::*;

const USAGE: &str = "\
usage: suhina-cli render (<project.als> | --demo) -o <out.wav> [--cue <cue.wav>] [--scene <n>] [--sample-rate <hz>]
                         [--source <track or group>] [<fm>]
       suhina-cli render (<project> | --demo) -o <folder> --matrix <matrix.json> [--overwrite]
       suhina-cli queue add (<project> | --demo) -o <folder> --matrix <matrix.json> [--overwrite]
       suhina-cli queue (presetSave | presetLoad) (<project> | --demo) params.json
       suhina-cli queue <operation> [params.json]
       suhina-cli save (<project.als> | --demo) -o (<out.suhina> | <out.dawproject>)
       suhina-cli play (<project.als> | --demo) [--scene <n> | --launcher] [<fm>] [<output>]
       suhina-cli fm-synth voices <file.syx>
       suhina-cli theme (pack <theme-folder> [-o <out.theme.suhina>] | validate (<file.theme.suhina> | <folder>))
       suhina-cli commands [--markdown]
       suhina-cli mcp [--read-root <dir>] [--write-root <dir>] [--audio]
       suhina-cli mcp --attach
       suhina-cli audio devices
       suhina-cli audio analyze (<project> | --demo | --sample <file> | --reference <file>)
                         [--track <id or name> | --clip <id or name>] [--start <seconds>] [--seconds <duration>]
       suhina-cli plugins (scan [--all] | scan-file <file> | list [--ignored] | folders
                             | add-folder <dir> [--format (any | vst3 | clap | vst2 | au)] | remove-folder <dir>
                             | (folder-on | folder-off) <dir> | (enable | disable) <plug-in>
                             | (own | disown) <plug-in>
                             | check <project.als> | set-hosting <plug-in> (binary | vendor | instance)
                             | preset-plugin <type> [<plug-in>])
       suhina-cli plugin run <plug-in> (<in-audio> | -) <out.wav> [--tail <seconds>] [--state <file>]
       suhina-cli plugin run-device <project.als> <device> (<in-audio> | -) <out.wav> [--tail <seconds>]
                                     [--from <bar>] [--seconds <seconds>]
       suhina-cli plugin (params <plug-in> | params-device <project.als> <device>)
       suhina-cli plugin (edit <plug-in> [--drop <file>] | edit-device <project.als> <device>) [--save <file>]

commands:
  render    render a project offline to a 32-bit float stereo WAV file; --source renders one
            track or group (its id or name) through project.export instead — the sum at that
            node, with the file's extension choosing the format there (wav, flac, ogg or mp3)
  save      open a project and save it whole to -o: a Suhina project, or a DAWproject copy
            when the path ends in .dawproject; writes what the format cannot keep
  play      play a project once on the default audio output, or with --launcher launch its
            clips and scenes by typing commands
  commands  list every command the MCP server and the UI run, with what it does; --markdown
            prints the table in docs/commands.md
  mcp       serve the Model Context Protocol on stdin/stdout for agents; files can be read only
            below --read-root and written only below --write-root (no root, no access); with
            --audio, opened projects play on the default output so agents can launch clips,
            and audio.setOutput chooses another; with --attach, the agent works on the
            projects open in the running suhina app of this build instead, once the app
            lets agents in (Settings › Agents and updates) and the person allows the connection
  audio     audio devices: list the audio hosts (WASAPI, ASIO, ALSA...) and each one's output
            devices with their sample rates and buffer sizes. audio analyze prints local measurements as JSON
  plugins   find installed plug-ins: scan looks in the standard folders and the added ones
            (new and changed files and failed ones again, or every file with --all; scan-file
            reads one file again), list shows what was found, what failed and what is built for
            another processor (--ignored: also the files that hold no plug-ins), folders shows
            where scans look, add-folder, remove-folder, folder-on and folder-off change that;
            enable and disable switch a plug-in on or off (off: not offered, not loaded); own and
            disown mark a plug-in as the user's own or take the mark away; check
            lists a project's plug-ins and the installed plug-in found for each, or none;
            set-hosting chooses whether a plug-in's instances share a process per file (the
            default), per vendor, or each run in one of their own; preset-plugin chooses the
            plug-in a type of preset opens in (list gives the types and the choices), or without
            one the default again
  fm-synth  fm-synth voices: list the voices in a DX7 voice or bank file (.syx)
  theme     theme pack: pack a theme's folder (its theme.css and files) into a theme package
            with a manifest of each file's SHA-256 sum, after checking it as an import does;
            the package is <folder name>.theme.suhina beside the folder unless -o names it;
            theme validate: check a package or a folder and list what the checks found;
            theme render: draw a theme folder (or a built-in theme) in a fixed set of scenes as PNGs, through
            suhina-theme-render beside this program (suhina-theme-render --help)
  plugin    plugin run: put an audio file through a plug-in (a name or id from plugins list)
            in its own process, offline, and write a 32-bit float stereo WAV; --tail adds
            that many seconds of silence for reverbs and delays to ring out (default 2);
            plugin run-device does the same with a project's plug-in device (by its name),
            started as the project's export starts it: the installed plug-in plugins check
            finds (one switched off in Settings counts as not installed), the settings the
            project saved, its process group and clips; an instrument plays its track's
            arrangement notes from --from (a bar, default the first clip) for --seconds
            (default 16), and `-` as input means silence; it gets no song position, tempo or
            automation; --state gives the plug-in a saved state from a file in place of the
            project's (its own, a VST2 .fxb, or a VST2 .fxp, whose chunk only a VST2 plug-in
            reads: a VST3 one warns and runs with its defaults);
            plugin params lists a plug-in's parameters with their values; plugin edit opens a
            plug-in's editor and waits until its window is closed, then --save writes the state
            it has to a file; params-device and edit-device do the same with a project's
            plug-in device on the project's own plug-in host, as the app runs it, through the
            device.pluginParams (no hidden parameters), device.openEditor and
            device.closeEditor commands

options:
  <project.als>      a project to import (.als, .flp or .dawproject), or a Suhina project (.suhina) to open;
                     a zip holding one is unpacked first into --extract-to <folder>
  --extract-to <dir> where a zipped project is unpacked (made if missing; nothing is written over)
  --demo             use the built-in demo project instead
  -o, --output       output WAV path (render only)
  --cue <cue.wav>    render only: also write the cue (the tracks whose cue is on, after their
                     own volume and pan) to this WAV file, as long as the main one
  --scene <n>        use scene n (from 0, as project.launcher numbers them) instead of the arrangement
  --launcher         play only: start stopped and read launcher commands (scene 2, clip Bass 1,
                     stop Bass, quit, help) from standard input
  --sample-rate      sample rate in Hz (render: default 48000; play: the device's when left out)
  <output>           play only: --host <name> --device <name> --buffer <frames> --exclusive: the
                     audio output to play on (from audio devices; the default output when left
                     out); the engine renders in blocks of the buffer size (64 to 4096)
  <fm>               --fm [--voices <file.syx>] [--voice <n>]: play every track's notes on the
                     built-in FM synth, with voice n (from 1, default 1) of a DX7 voice or bank
                     file, or its initial voice";

#[derive(Debug)]
enum Source {
    Demo,
    Als(PathBuf),
}

#[derive(Debug)]
struct Args {
    source: Source,
    output: Option<PathBuf>,
    /// `render --cue`: where the cue bus goes.
    cue: Option<PathBuf>,
    /// `render --source`: one node of the track tree instead of the whole mix.
    node: Option<String>,
    matrix: Option<PathBuf>,
    overwrite: bool,
    scene: Option<usize>,
    launcher: bool,
    sample_rate: u32,
    fm: Option<FmChoice>,
    /// The audio output `play` uses.
    audio_output: suhina_session::OutputChoice,
    /// `--extract-to`: where a zipped project is unpacked before it opens.
    extract_to: Option<PathBuf>,
}

/// `--fm`, with the voice to load.
#[derive(Debug, Default)]
struct FmChoice {
    voices: Option<PathBuf>,
    /// From 0.
    voice: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Command {
    Render,
    Save,
    Play,
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // Settings kept under the program's old name are copied to the new one on the first start.
    let old = suhina_plugins::library::old_settings_folder();
    if let Some(warning) =
        suhina_plugins::library::adopt_old_folder(old, suhina_plugins::library::new_settings_folder())
    {
        eprintln!("warning: {warning}");
    }
    match args.first().map(String::as_str) {
        Some(name @ ("render" | "save" | "play")) => {
            let command = match name {
                "render" => Command::Render,
                "save" => Command::Save,
                _ => Command::Play,
            };
            let result = parse_args(args.get(1..).unwrap_or_default(), command).and_then(|a| match command {
                Command::Render => render(&a),
                Command::Save => save(&a),
                Command::Play => {
                    let (project, audio, assets, access, _) = load_project(&a)?;
                    if a.launcher {
                        play::launcher(project, &audio, &assets, access, &a.audio_output)
                    } else {
                        play::play(&project, &audio, &assets, &a.audio_output)
                    }
                }
            });
            match result {
                Ok(()) => ExitCode::SUCCESS,
                Err(message) => {
                    eprintln!("error: {message}");
                    ExitCode::FAILURE
                }
            }
        }
        Some(name) if let Some(run) = subcommand(name) => match run(args.get(1..).unwrap_or_default()) {
            Ok(()) => ExitCode::SUCCESS,
            Err(message) => {
                eprintln!("error: {message}");
                ExitCode::FAILURE
            }
        },
        Some("--version" | "-V") => {
            println!("suhina-cli {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Some("--help" | "-h") => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}

/// A subcommand run with the arguments after its name.
type Subcommand = fn(&[String]) -> Result<(), String>;

/// The subcommands that take their arguments as given, by name.
fn subcommand(name: &str) -> Option<Subcommand> {
    Some(match name {
        "fm-synth" => fm_synth,
        "theme" => theme,
        "plugin" => plugin,
        "audio" => audio,
        "plugins" => plugins,
        "commands" => list_commands,
        "mcp" => mcp,
        "queue" => queue,
        _ => return None,
    })
}

/// `suhina-cli commands [--markdown]`.
fn list_commands(args: &[String]) -> Result<(), String> {
    match args {
        [] => {
            for command in suhina_session::all_commands().as_array().into_iter().flatten() {
                let id = command["id"].as_str().unwrap_or_default();
                let label = command["label"].as_str().unwrap_or_default();
                println!("{id:<24} {label}");
            }
            Ok(())
        }
        [flag] if flag == "--markdown" => {
            print!("{}", suhina_session::commands_markdown());
            Ok(())
        }
        _ => Err("usage: suhina-cli commands [--markdown]".into()),
    }
}

fn parse_args(args: &[String], command: Command) -> Result<Args, String> {
    let mut output = None;
    let mut cue = None;
    let mut node = None;
    let mut matrix = None;
    let mut overwrite = false;
    let mut sample_rate = 48_000;
    let mut scene = None;
    let mut launcher = false;
    let mut source = None;
    let mut fm: Option<FmChoice> = None;
    let mut audio_output = suhina_session::OutputChoice::default();
    let mut extract_to = None;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let next = match arg.as_str() {
            "--demo" => Some(Source::Demo),
            "-o" | "--output" => {
                output = Some(PathBuf::from(it.next().ok_or("--output needs a path")?));
                None
            }
            "--extract-to" => {
                extract_to = Some(PathBuf::from(it.next().ok_or("--extract-to needs a folder")?));
                None
            }
            "--cue" => {
                cue = Some(PathBuf::from(it.next().ok_or("--cue needs a path")?));
                None
            }
            "--matrix" => {
                matrix = Some(PathBuf::from(it.next().ok_or("--matrix needs a JSON file")?));
                None
            }
            "--overwrite" => {
                overwrite = true;
                None
            }
            "--source" => {
                node = Some(it.next().ok_or("--source needs a track or group name")?.clone());
                None
            }
            "--sample-rate" => {
                let value = it.next().ok_or("--sample-rate needs a value")?;
                sample_rate = value.parse().map_err(|_| format!("invalid sample rate: {value}"))?;
                audio_output.sample_rate = Some(sample_rate);
                None
            }
            "--host" => {
                audio_output.host = Some(it.next().ok_or("--host needs a name, from audio devices")?.clone());
                None
            }
            "--device" => {
                audio_output.device = Some(it.next().ok_or("--device needs a name, from audio devices")?.clone());
                None
            }
            "--buffer" => {
                let value = it.next().ok_or("--buffer needs a number of frames")?;
                let frames: u32 = value.parse().map_err(|_| format!("invalid buffer size: {value}"))?;
                audio_output = audio_output
                    .with_params(&serde_json::json!({ "bufferFrames": frames }))
                    .map_err(|e| e.message().to_owned())?;
                None
            }
            "--exclusive" => {
                audio_output.exclusive = true;
                None
            }
            "--scene" => {
                let value = it.next().ok_or("--scene needs a number")?;
                let n: usize = value.parse().map_err(|_| format!("invalid scene number: {value}"))?;
                scene = Some(n);
                None
            }
            "--launcher" => {
                launcher = true;
                None
            }
            "--fm" => {
                fm.get_or_insert_with(FmChoice::default);
                None
            }
            "--voices" => {
                fm.get_or_insert_with(FmChoice::default).voices =
                    Some(PathBuf::from(it.next().ok_or("--voices needs a .syx file")?));
                None
            }
            "--voice" => {
                let value = it.next().ok_or("--voice needs a number")?;
                let n: usize = value.parse().map_err(|_| format!("invalid voice number: {value}"))?;
                fm.get_or_insert_with(FmChoice::default).voice =
                    n.checked_sub(1).ok_or("voices are numbered from 1")?;
                None
            }
            other if other.starts_with('-') => return Err(format!("unknown argument: {other}\n\n{USAGE}")),
            path => Some(Source::Als(PathBuf::from(path))),
        };
        if let Some(next) = next {
            if source.is_some() {
                return Err(format!("give one project, either a file or --demo\n\n{USAGE}"));
            }
            source = Some(next);
        }
    }
    match (command, &output) {
        (Command::Render | Command::Save, None) => return Err(format!("missing --output\n\n{USAGE}")),
        (Command::Play, Some(_)) => return Err(format!("play does not write a file; use render\n\n{USAGE}")),
        _ => {}
    }
    if command == Command::Save && (scene.is_some() || fm.is_some()) {
        return Err(format!("save writes the project whole; --scene and --fm are for render or play\n\n{USAGE}"));
    }
    if cue.is_some() && command != Command::Render {
        return Err(format!("--cue works with render\n\n{USAGE}"));
    }
    if matrix.is_some()
        && (command != Command::Render
            || node.is_some()
            || cue.is_some()
            || scene.is_some()
            || fm.is_some()
            || audio_output.sample_rate.is_some())
    {
        return Err("use --matrix with render and set sources, ranges and sample rates inside the JSON file".into());
    }
    if overwrite && matrix.is_none() {
        return Err("--overwrite requires --matrix".into());
    }
    if node.is_some() && command != Command::Render {
        return Err(format!("--source works with render\n\n{USAGE}"));
    }
    if node.is_some() && cue.is_some() {
        return Err(format!("a cue goes with the whole mix; --source renders one node of the track tree\n\n{USAGE}"));
    }
    if launcher && (command != Command::Play || scene.is_some()) {
        return Err(format!("--launcher works with play, without --scene\n\n{USAGE}"));
    }
    Ok(Args {
        source: source
            .ok_or(format!("missing project: give a .suhina, .als, .flp or .dawproject file, or --demo\n\n{USAGE}"))?,
        output,
        cue,
        node,
        matrix,
        overwrite,
        scene,
        launcher,
        sample_rate,
        fm,
        audio_output,
        extract_to,
    })
}

/// A project opened to play or render: the project, its decoded audio and devices' files, and
/// where its files are read from, and its frozen tracks' files.
type Loaded =
    (Project, AudioPool, suhina_engine::DeviceAssets, suhina_session::FileAccess, suhina_session::FrozenFiles);

/// The projects a project the person names on the command line opens in (`render`, `play`,
/// `save`, `plugin run-device`), as the window opens one (`docs/spec/missing-files.md` › Project file
/// boundaries, #1531): the person's library from the app's data folder `data` (its
/// `browser.json`: the files they saved projects with, their library folders, the folders a
/// project's audio came from), and a file the project names anywhere on a local disk read; a
/// network share or a device path still is not. The MCP server, whose projects and paths can come
/// from an agent, keeps the stricter rule.
pub(crate) fn person_projects(data: Option<PathBuf>) -> suhina_session::Projects {
    let mut projects = suhina_session::Projects::new();
    projects.set_file_library(suhina_library::Library::new(data));
    projects.read_local_audio(true);
    // The library's base is the session's before its loads: a device's file state may say a
    // library-relative path ([ADR 0036]), which resolves against it — the open takes it, so the
    // files load once, from the library and not the working folder.
    projects.set_library_base(suhina_session::documents_base());
    projects
}

/// Opens the project named by the arguments and the audio files it uses, printing warnings, and
/// applies `--scene`.
/// Opens the project named by the arguments, with its audio decoded or not, printing the
/// importer's warnings. The window, the CLI and the MCP server open projects the same way.
fn open_session(args: &Args, audio: bool) -> Result<suhina_session::Session, String> {
    match &args.source {
        Source::Demo => Ok(suhina_session::Session::new(suhina_session::demo_project())),
        Source::Als(given) => {
            // A zipped project is unpacked first, into the folder --extract-to names; it then
            // opens from there with its samples beside it.
            let unpacked;
            let path = if given.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip")) {
                let into = args.extract_to.as_deref().ok_or_else(|| {
                    format!("{}: a zipped project; give --extract-to <folder> to unpack it", given.display())
                })?;
                unpacked = suhina_session::extract_zipped_project(given, into)?;
                eprintln!("unpacked into {}", into.display());
                &unpacked
            } else {
                given
            };
            // A Suhina project (.suhina) or a Live Set to import, its audio read as the window
            // reads it (`person_projects`).
            let mut projects = person_projects(suhina_plugins::library::data_folder());
            let (session, warnings) =
                projects.open_path(path, suhina_session::OpenOptions { audio }).map_err(|e| e.message().to_owned())?;
            for warning in &warnings {
                eprintln!("warning: {warning}");
            }
            Ok(session)
        }
    }
}

fn load_project(args: &Args) -> Result<Loaded, String> {
    let started = std::time::Instant::now();
    let mut session = open_session(args, true)?;
    let audio = session.audio().clone();
    if !audio.files.is_empty() {
        eprintln!("audio: {} files decoded in {:.1} s", audio.files.len(), started.elapsed().as_secs_f64());
    }
    let frozen = session.frozen_files();
    let mut project = session.project().clone();
    let assets = session.device_assets().clone();
    let access = session.file_access();
    project = match args.scene {
        Some(scene) => scene_as_arrangement(&project, scene)?,
        None => project,
    };
    if let Some(choice) = &args.fm {
        let patch = load_voice(choice)?;
        eprintln!("FM synth: {}", if patch.name().is_empty() { "(no name)".to_string() } else { patch.name() });
        put_fm_synth_on_note_tracks(&mut project, &patch);
    }
    Ok((project, audio, assets, access, frozen))
}

/// `suhina-cli save`: open a project and write it whole, choosing the format by the path's
/// extension (`.dawproject` or the Suhina project).
fn save(args: &Args) -> Result<(), String> {
    let path = args.output.as_ref().ok_or("missing --output")?;
    let mut session = open_session(args, false)?;
    let mut params = serde_json::json!({ "path": path.display().to_string() });
    if path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("dawproject")) {
        params["format"] = "dawproject".into();
    }
    let saved = session.execute("project.save", &params).map_err(|e| e.message().to_owned())?;
    if let Some(warnings) = saved["warnings"].as_array() {
        for warning in warnings {
            if let Some(warning) = warning.as_str() {
                eprintln!("warning: {warning}");
            }
        }
    }
    eprintln!("saved {}", saved["path"].as_str().unwrap_or_default());
    Ok(())
}

/// The voice `--fm` asks for: from a DX7 voice or bank file, or the initial voice.
fn load_voice(choice: &FmChoice) -> Result<suhina_device_fm_synth::Patch, String> {
    let Some(path) = &choice.voices else { return Ok(suhina_device_fm_synth::Patch::default()) };
    let voices = read_voices(path)?;
    let count = voices.patches.len();
    voices
        .patches
        .get(choice.voice)
        .copied()
        .ok_or_else(|| format!("{} has {count} voices; --voice must be from 1 to {count}", path.display()))
}

fn read_voices(path: &std::path::Path) -> Result<suhina_device_fm_synth::patch::Voices, String> {
    const MAX_FILE: u64 = 1 << 20;
    let size = std::fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?.len();
    if size > MAX_FILE {
        return Err(format!("{} is too large for DX7 voice data", path.display()));
    }
    let data = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let voices = suhina_device_fm_synth::patch::read(&data).map_err(|e| format!("{}: {e}", path.display()))?;
    if !voices.checksum_ok {
        eprintln!("warning: {}: the checksum does not match; the voices are read anyway", path.display());
    }
    Ok(voices)
}

/// Puts the FM synth with `patch` on the channel of every track that plays notes, first after
/// its MIDI effects, in place of an instrument already there.
fn put_fm_synth_on_note_tracks(project: &mut Project, patch: &suhina_device_fm_synth::Patch) {
    use suhina_device_api::{Device as _, Role};
    let mut synth = suhina_device_fm_synth::FmSynth::new();
    synth.load_patch(patch);
    let params: Vec<DeviceParam> = suhina_device_fm_synth::INFO
        .params
        .iter()
        .enumerate()
        .filter_map(|(i, p)| synth.param(i).map(|v| DeviceParam::new(&*p.id, v)))
        .collect();
    let device = Device {
        instrument: false,
        inputs: Vec::new(),
        id: Default::default(),
        name: suhina_device_fm_synth::INFO.name.to_string(),
        kind: DeviceKind::Builtin(suhina_device_fm_synth::INFO.id.to_string()),
        enabled: true,
        state: None,
        params,
        hidden_params: Vec::new(),
        knob_params: Vec::new(),
        automation: Vec::new(),
        clip_host: false,
        extensions: Extensions::default(),
    };
    let channels: Vec<ChannelId> =
        project.tracks.iter().filter(|t| t.content.notes).filter_map(|t| t.channel).collect();
    let role = |d: &Device| match &d.kind {
        DeviceKind::Builtin(id) => suhina_device_registry::info(id).map(|info| info.role),
        _ => None,
    };
    for channel in project.channels.iter_mut().filter(|c| channels.contains(&c.id)) {
        // The synth goes after the MIDI effects that lead the chain, in place of a built-in
        // instrument there.
        let at = channel.devices.iter().take_while(|d| role(d) == Some(Role::MidiEffect)).count();
        if channel.devices.get(at).is_some_and(|d| role(d) == Some(Role::Instrument)) {
            channel.devices.remove(at);
        }
        channel.devices.insert(at, device.clone());
    }
}

fn fm_synth(args: &[String]) -> Result<(), String> {
    let (Some("voices"), Some(path)) = (args.first().map(String::as_str), args.get(1)) else {
        return Err(format!("usage: suhina-cli fm-synth voices <file.syx>\n\n{USAGE}"));
    };
    let voices = read_voices(std::path::Path::new(path))?;
    for (i, patch) in voices.patches.iter().enumerate() {
        println!("{:>2}  {}", i + 1, patch.name());
    }
    Ok(())
}

fn read_job(path: &std::path::Path) -> Result<serde_json::Value, String> {
    use std::io::Read;
    const MAX: u64 = 4 * 1024 * 1024;
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .and_then(|f| f.take(MAX + 1).read_to_end(&mut bytes))
        .map_err(|e| format!("{}: {e}", path.display()))?;
    if bytes.len() as u64 > MAX {
        return Err("export settings exceed 4 MiB".into());
    }
    serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", path.display()))
}

fn dispatch_export(
    mut session: suhina_session::Session,
    id: &str,
    params: &serde_json::Value,
    demo: bool,
) -> Result<(), String> {
    let mut library = suhina_plugins::library::Library::default();
    let env = suhina_session::PluginEnv::from_library(&mut library);
    let mut data = if matches!(id, "project.export" | "queue.add") {
        session.export_data()
    } else {
        session.queue_command_context(id)
    };
    data.plugins = Some(std::sync::Arc::new(env));
    data.implicit_tones = demo;
    let result = if id == "project.export" {
        suhina_session::export_from(&data, params)
    } else {
        suhina_session::export_queue::execute(&data, id, params, &suhina_session::ExportProgress::default())
    }
    .map_err(String::from)?;
    println!("{result}");
    Ok(())
}

fn render_matrix(args: &Args, id: &str) -> Result<(), String> {
    let matrix = read_job(args.matrix.as_deref().ok_or("missing --matrix")?)?;
    let path = args.output.as_deref().ok_or("missing --output")?;
    let params = serde_json::json!({"path":path,"matrix":matrix,"overwrite":args.overwrite});
    dispatch_export(open_session(args, true)?, id, &params, matches!(args.source, Source::Demo))
}

fn queue(args: &[String]) -> Result<(), String> {
    match args {
        [op, project, params] if matches!(op.as_str(), "presetSave" | "presetLoad") => {
            let args = parse_args(std::slice::from_ref(project), Command::Play)?;
            let session = open_session(&args, false)?;
            dispatch_export(session, &format!("queue.{op}"), &read_job(std::path::Path::new(params))?, false)
        }
        [op, rest @ ..] if op == "add" => render_matrix(&parse_args(rest, Command::Render)?, "queue.add"),
        [op, rest @ ..] if rest.len() <= 1 => {
            let params = rest
                .first()
                .map(|p| read_job(std::path::Path::new(p)))
                .transpose()?
                .unwrap_or_else(|| serde_json::json!({}));
            dispatch_export(suhina_session::Session::new(Default::default()), &format!("queue.{op}"), &params, false)
        }
        _ => Err("usage: suhina-cli queue <operation> [params.json]".into()),
    }
}

fn render(args: &Args) -> Result<(), String> {
    if args.matrix.is_some() {
        return render_matrix(args, "project.export");
    }
    let path = args.output.as_ref().ok_or("missing --output")?;
    let (project, audio, assets, _, frozen) = load_project(args)?;
    let mut library = suhina_plugins::library::Library::default();
    let env = suhina_session::PluginEnv::from_library(&mut library);
    if let Some(node) = &args.node {
        // The node render `project.export` runs: the export's own writer and rules, the file
        // name's extension choosing the format (wav, flac, ogg or mp3). An mp3's title is the
        // project file's stem, as the app writes it.
        let title = match &args.source {
            Source::Als(path) => path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default(),
            Source::Demo => String::new(),
        };
        let data = suhina_session::ExportData {
            origins: Default::default(),
            imported_media: Vec::new(),
            warnings: Vec::new(),
            project,
            audio,
            assets,
            plugins: Some(std::sync::Arc::new(env)),
            folder: None,
            trusted: suhina_media::Trusted::default(),
            title,
            // A track with no instrument is silent, as in the app by default (#1384); the
            // built-in demo is made of such tracks and plays their sine tones.
            implicit_tones: matches!(args.source, Source::Demo),
            frozen,
        };
        let params = serde_json::json!({
            "path": path.display().to_string(),
            "source": node,
            "sampleRate": args.sample_rate,
            // An explicit -o is replaced like the mix render's is (its WriteMode::Replace):
            // the same caller's render of the same command writes over what it wrote before.
            "overwrite": true,
        });
        let summary = suhina_session::export_from(&data, &params).map_err(|e| e.message().to_owned())?;
        println!(
            "wrote {} ({:.2} s, {:.0} Hz, {})",
            summary["path"].as_str().unwrap_or_default(),
            summary["seconds"].as_f64().unwrap_or_default(),
            summary["sample_rate"].as_f64().unwrap_or_default(),
            summary["format"].as_str().unwrap_or_default()
        );
        for warning in summary["warnings"].as_array().into_iter().flatten() {
            if let Some(text) = warning.as_str() {
                eprintln!("warning: {text}");
            }
        }
        return Ok(());
    }
    let summary =
        render_wavs(&project, &audio, &assets, path, args.cue.as_deref(), args.sample_rate, Some(&env), &frozen)?;
    for notice in &summary.plugins {
        eprintln!("plug-ins: {notice}");
    }
    println!("wrote {} ({:.2} s, {} Hz)", path.display(), summary.seconds, summary.sample_rate);
    if let Some(cue) = &args.cue {
        println!("wrote the cue to {}", cue.display());
    }
    Ok(())
}

#[cfg(test)]
#[path = "main_tests.rs"]
mod tests;
