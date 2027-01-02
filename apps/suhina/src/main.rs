// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Suhina, the desktop app: opens a project, plays it on the default audio output and shows it
//! in the main window (`suhina-ui`).
//!
//! In detail: The desktop app: opens a project (argument, a dropped `.suhina`, `.als` or `.flp`, or the
//! project dialog), makes new ones (blank or from a template), keeps the recent projects, decodes
//! its audio into the session, plays it stopped through `output` and runs `ui` in an eframe window;
//! starts the browser's library (`browser.json` and its indexes in the app-data folder) and records
//! opened projects among its recent ones; folders dropped on the window join the browser, and
//! samples and MIDI files dropped on it land like a drag from the browser; shows the system's file
//! and folder dialogs (`rfd`) that the window's **Browse…** buttons ask for and hands back the path
//! chosen, and forgets a recent project the start panel takes off the list; loads and saves the
//! settings, keymap and theme files (a theme file saved elsewhere is read again; theme backups and
//! exported themes are written to `exports/`, and theme files or zips dropped on the window are
//! added); opens the MIDI inputs the settings leave on. On macOS `mac_menu.rs` builds the system's
//! menu bar from the window's menus (`ui::app::menus`) and keeps it in step every frame; a pick
//! runs the same item as the window's bar. With the GPU renderer the window is asked to be
//! transparent; on the first frame `suhina_ui_gpu::surface` asks the GPU whether the swapchain hands alpha to
//! the compositor (macOS always, DX12 through a DirectComposition visual on Windows, a probe
//! surface for Vulkan and OpenGL). Where it does, the window clears to nothing, every background
//! blends over it, `kit::surface`'s clears (under a menu's backdrop) are drawn with a wgpu
//! pipeline that writes their alpha unblended, and the system blurs what is
//! behind while the theme has a see-through background (winit's blur on macOS and Wayland, DWM
//! acrylic through `window-vibrancy` on Windows); on macOS the content runs under the title bar.
//! Starting, it reads the settings, keymap and themes, opens the window and shows the splash
//! (`docs/design/components.md` › Splash); only once the splash is on screen does it start the
//! library and the sample map and open the project asked for, so nothing slow runs before the
//! window. Once the window is up it checks for updates (Settings › Agents and updates › Updates),
//! and after *Restart now* starts the updated build as it closes.

// Release builds on Windows start without a console window.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod crash_log;
mod data_folder;
mod gpu_watch;
#[cfg(target_os = "macos")]
mod mac_menu;
#[cfg(target_os = "macos")]
mod mac_windows;
mod pack_materialize;
mod recent;
mod save_error;
mod theme_files;
mod theme_io;

use suhina_ui_gpu::{liquid, surface};

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use suhina_session::{OutputChoice, Session};
use suhina_ui::app::splash::Splash;
use suhina_ui::settings::keymap::Keymap;
use suhina_ui::settings::settings_view::About;
use suhina_ui::settings::{Graphics, Settings};
use suhina_ui::{App, NewProject, OpenAs, Status};

const USAGE: &str = "\
usage: suhina [<project.suhina> | <project.als> | --demo] [--renderer wgpu|glow] [--no-animations]
              [--new-instance] [--trace <file>] [--data-dir <folder>]

  <project.suhina>   a Suhina project to open, or an .als or .flp project to import
  --demo             open a small built-in project
  --renderer         how the window is drawn this time: wgpu or glow (OpenGL); the
                     default is the one chosen in Options > Settings
  --no-animations    turn the interface's animations off this time
  --new-instance     start another window even though this build is running (for
                     development); it serves no agents
  --data-dir <folder>  keep the settings, keys, themes and recent projects in <folder> this
                     time, for a portable or test install; SUHINA_DATA=<folder> does the same
  --trace <file>     append a diagnostic log to <file>, the plug-in hosts' too (for
                     development, docs/debugging.md); SUHINA_TRACE=<file> does the same
While this build of Suhina is running, starting it again opens the project in the running
window as a tab instead. Agents reach the running window with suhina-cli mcp --attach once
Options > Settings > Agents and updates > AI agents edit projects is on.
Without a project the window opens what Options > Settings > Projects and backups > Startup project says (the
New or open dialog unless changed); Ctrl+T makes a new one or opens one, and a .suhina
or .als or .flp file dropped on it opens.
Settings are kept in settings.txt, the keys in keymap.json and themes in themes/<name>/,
in Suhina's folder of the user's app data (or --data-dir). Themes can be kept elsewhere:
Options > Settings > Theme > Themes folder, or SUHINA_THEMES=<folder>, which wins over it.";

/// The folder eframe keeps Suhina's window state in; the settings file lives beside it.
const APP_ID: &str = "Suhina";
/// The app id before the program was renamed: where its settings were kept.
const OLD_APP_ID: &str = "Loopwerk"; // rename_suhina: keep
/// The window's app id on Linux: the name of the desktop entry and the Flatpak's id
/// (`packaging/linux/`, ADR 0042 › 5).
const LINUX_APP_ID: &str = "io.github.suhina_daw.Suhina";
/// How long the process may take to end once quitting has let go of the projects (#823): what
/// still runs then (plug-ins unloading in their hosts, one after another) is left to the hosts,
/// which end on their own once this process is gone.
const EXIT_LIMIT: std::time::Duration = std::time::Duration::from_secs(3);
const SETTINGS_FILE: &str = "settings.txt";
const KEYMAP_FILE: &str = "keymap.json";
const THEMES_FOLDER: &str = "themes";
const RECENT_FILE: &str = "recent.txt";
/// Where a crash leaves its file (`crash_log`).
const CRASHES_FOLDER: &str = "crashes";
/// How long moving the settings folder waits for the backups being written.
const MOVE_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

#[derive(Debug, PartialEq)]
enum Source {
    Nothing,
    Demo,
    Als(PathBuf),
}

#[derive(Debug, PartialEq)]
struct Args {
    source: Source,
    /// Chosen on the command line for this run, over the saved setting.
    renderer: Option<eframe::Renderer>,
    animations: bool,
    /// Start even though this build is running (ADR 0028).
    new_instance: bool,
}

/// The build's endpoints (ADR 0028), or `None` when another app of this build is running and has
/// taken the project, so this one exits. A start with `--new-instance`, or one whose endpoints
/// cannot be made, runs without them.
fn endpoints(
    args: &Args,
    repaint: &std::sync::Arc<std::sync::OnceLock<eframe::egui::Context>>,
) -> Result<Option<suhina_automation::AppEndpoints>, ()> {
    if args.new_instance {
        return Ok(None);
    }
    let Ok(folder) = suhina_automation::endpoint::build_folder() else { return Ok(None) };
    let repaint = std::sync::Arc::clone(repaint);
    let wake: suhina_automation::Wake = std::sync::Arc::new(move || {
        if let Some(ctx) = repaint.get() {
            ctx.request_repaint();
        }
    });
    match suhina_automation::AppEndpoints::start(&folder, wake) {
        Ok(endpoints) => Ok(Some(endpoints)),
        Err(suhina_automation::StartError::Running(running)) => {
            let files: Vec<PathBuf> = match &args.source {
                Source::Als(path) => vec![path.clone()],
                Source::Nothing | Source::Demo => Vec::new(),
            };
            match running.hand_over(&files) {
                Ok(()) => Err(()),
                Err(e) => {
                    eprintln!("warning: Suhina is running but did not take the project ({e}); starting another window");
                    Ok(None)
                }
            }
        }
        Err(suhina_automation::StartError::Io(e)) => {
            eprintln!("warning: agents cannot connect this time: {e}");
            Ok(None)
        }
    }
}

fn main() -> ExitCode {
    let args = match parse_args(&std::env::args().skip(1).collect::<Vec<_>>()) {
        Ok(Some(args)) => args,
        Ok(None) => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Err(message) => {
            eprintln!("error: {message}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    // A built-in device whose layout does not load shows its parameter list instead; say why.
    for (device, error) in suhina_device_registry::layout_errors() {
        eprintln!("warning: the {device} panel layout does not load, so it shows its parameter list: {error}");
        suhina_plugins::trace::line(format_args!("panel layout of {device} rejected: {error}"));
    }
    // A crash leaves a file in <data>/crashes/, which a start from the desktop otherwise loses.
    if let Some(folder) = data_dir() {
        crash_log::install(folder.join(CRASHES_FOLDER));
    }
    // One app per build: a second start hands its project to the first and exits.
    let repaint = std::sync::Arc::new(std::sync::OnceLock::new());
    let Ok(agents) = endpoints(&args, &repaint) else { return ExitCode::SUCCESS };
    // macOS sends the projects Finder opens as an Apple event, from launch on (ADR 0042 › 4).
    let finder_repaint = std::sync::Arc::clone(&repaint);
    suhina_mac_open::install(Box::new(move || {
        if let Some(ctx) = finder_repaint.get() {
            ctx.request_repaint();
        }
    }));
    // Settings kept under the program's old name are copied to the new one on the first start.
    let old_folders = [
        (suhina_plugins::library::old_settings_folder(), suhina_plugins::library::new_settings_folder()),
        (eframe::storage_dir(OLD_APP_ID), eframe::storage_dir(APP_ID)),
    ];
    let copied: Vec<String> =
        old_folders.into_iter().filter_map(|(old, new)| suhina_plugins::library::adopt_old_folder(old, new)).collect();
    let (mut settings, mut settings_warnings) = load_settings(data_dir().as_deref());
    // The settings folder is named outside the settings (`data_folder`).
    settings.data_folder =
        default_data_dir().and_then(|d| data_folder::pointed(&d)).map_or_else(String::new, |f| f.display().to_string());
    settings_warnings.extend(copied);
    let (keymap, keymap_warnings) = load_keymap(data_dir().as_deref());
    settings_warnings.extend(keymap_warnings);
    let renderer = args.renderer.unwrap_or(match settings.graphics {
        Graphics::Gpu => eframe::Renderer::Wgpu,
        Graphics::OpenGl => eframe::Renderer::Glow,
    });
    let graphics_now = match renderer {
        eframe::Renderer::Glow => Graphics::OpenGl,
        eframe::Renderer::Wgpu => Graphics::Gpu,
    };
    // The window shows the desktop through its backgrounds' alpha where the system composites the
    // window's alpha. It is asked for with the GPU renderer; whether the swapchain hands the alpha
    // on is known on the first frame (`surface::composites_alpha`), and until then, or without
    // it, the window clears opaque and its backgrounds blend over that. On macOS it always does, and the content runs under the title
    // bar, which has to be chosen before the window opens.
    let see_through_asked = renderer == eframe::Renderer::Wgpu;
    let under_title_bar = cfg!(target_os = "macos") && see_through_asked;
    let default_themes = data_dir().map(|d| d.join(THEMES_FOLDER));
    let themes_folder = themes_env().or_else(|| match settings.themes_folder.trim() {
        "" => default_themes.clone(),
        folder => Some(PathBuf::from(folder)),
    });
    let mut themes = theme_files::ThemeFiles::new(themes_folder.clone());
    let (theme_list, theme_warnings) = themes.read_all();
    settings_warnings.extend(theme_warnings);
    let recent = recent::Recent::load(data_dir().map(|d| d.join(RECENT_FILE)));
    let themes = match theme_io::ThemeIo::new(themes) {
        Ok(themes) => themes,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };
    let mut window = Window {
        app: App::new(),
        agents,
        graphics_now,
        editors_embeddable: false,
        see_through: if see_through_asked { None } else { Some(false) },
        blurred: false,
        themes,
        themes_folder,
        folder_moved: false,
        data_folder: settings.data_folder.clone(),
        theme_error: None,
        recent,
        #[cfg(target_os = "macos")]
        mac_menu: None,
        splash: Some(Splash::new(env!("CARGO_PKG_VERSION"))),
        start_up: Some(StartUp {
            source: args.source,
            output_choice: settings.output_choice(),
            warnings: settings_warnings,
        }),
    };
    // The audio devices, and the output the settings choose (Settings › Audio, `audio.*`).
    window.app.set_see_through_asked(see_through_asked);
    if under_title_bar {
        let (title_bar, corner) = mac_window_frame();
        window.app.set_window_frame(title_bar, corner);
    }
    window.app.projects_mut().set_audio_system(std::sync::Arc::new(suhina_output::DeviceOutput::new()));
    use_device_settings(&mut window.app, &settings);
    let midi_warnings = window.app.projects_mut().set_midi_system(std::sync::Arc::new(suhina_midi::Midi::new()));
    if let Some(start_up) = window.start_up.as_mut() {
        start_up.warnings.extend(midi_warnings);
    }
    let (projects, templates) = default_folders();
    window.app.set_default_folders(projects, templates);
    window.app.set_default_themes_folder(themes_env().or(default_themes).unwrap_or_default());
    window.app.set_default_data_folder(default_data_dir().unwrap_or_default());
    // The NAM devices' folders: the defaults exist from the start, so a user's first step is
    // only to drop files in ([docs/spec/nam-amp-and-cab.md]). The defaults are the library's
    // Sounds folders ([issue 1279]).
    let nam_base = documents_base();
    let nam_sounds = nam_base.join("Sounds").join("NAM");
    let nam_models = nam_sounds.join("Amp models");
    let irs = nam_sounds.join("Cabinets");
    let _ = std::fs::create_dir_all(&nam_models);
    let _ = std::fs::create_dir_all(&irs);
    window.app.set_nam_default_folders(nam_models, irs);
    // The shipped pack unpacks beside the user's own files in the library's Suhina folders —
    // only where a file is missing, never over one ([issue 1279]). The old defaults' contents
    // move into the library first, packs carried whole, and their move lands in the start-up
    // warnings.
    // The move leaves alone a folder the Settings name: the user's panels list from it, and
    // its files are where they are (the defaults are the library's folders, so only a setting
    // typed before the library's move, or typed to the old place by hand, names one).
    let keep = [window.app.nam_models_folder(), window.app.ir_folder()];
    let old_warnings = pack_materialize::migrate_old_folders(&nam_base, &nam_sounds, &keep);
    pack_materialize::unpack_pack(&nam_sounds);
    // The shipped surface programs unpack into the library's Scripts/MIDI folder beside the
    // pack's files: each file only when it is missing, and a script that could not be written
    // joins the start-up warnings (docs/spec/shipped-scripts.md, issue 1676).
    let (_, script_warnings) = suhina_session::shipped_scripts::unpack(&nam_base.join("Scripts").join("MIDI"));
    if let Some(start_up) = window.start_up.as_mut() {
        start_up.warnings.extend(old_warnings);
        start_up.warnings.extend(script_warnings);
    }
    // The user's own presets save into the library's Presets folders (`device.savePreset`,
    // docs/decisions/0036-library-and-shipped-content.md › 5), and the browser lists them
    // beside the stock ones.
    window.app.set_library_base(nam_base.clone());
    // Backups of projects never saved, and the journal of the newest backups, beside the
    // settings; what a crash left there is offered once the window starts (`docs/spec/backups.md`).
    let backups = data_dir().map(|d| d.join(suhina_session::backup::SETTINGS_SUBFOLDER));
    window.app.projects_mut().set_backup_folder(backups);

    let mut viewport = eframe::egui::ViewportBuilder::default()
        .with_title("Suhina")
        .with_decorations(!cfg!(target_os = "windows"))
        .with_inner_size([1280.0, 800.0])
        .with_min_inner_size([640.0, 400.0])
        .with_drag_and_drop(true)
        .with_transparent(see_through_asked)
        // A see-through window's title bar would show the desktop bare: the content goes under
        // it instead, and the app gives it the window's background.
        .with_fullsize_content_view(under_title_bar)
        .with_titlebar_shown(!under_title_bar);
    if let Some(icon) = app_icon() {
        viewport = viewport.with_icon(icon);
    }
    // On Linux the window's app id names the desktop entry the packages install, so the
    // desktop shows its icon and name (ADR 0042 › 5). eframe would keep its storage in a folder
    // named after it: the storage file stays where it was.
    let persistence_path = if cfg!(target_os = "linux") {
        viewport = viewport.with_app_id(LINUX_APP_ID);
        default_data_dir().map(|d| d.join("app.ron"))
    } else {
        None
    };
    let options = eframe::NativeOptions {
        viewport,
        renderer,
        wgpu_options: wgpu_options(),
        event_loop_builder: x11_first(),
        persistence_path,
        ..Default::default()
    };
    let animations = args.animations;
    let result = eframe::run_native(
        app_id(),
        options,
        Box::new(move |cc| {
            // Agents' work and later starts' projects ask the window for a frame through it.
            let _ = repaint.set(cc.egui_ctx.clone());
            suhina_ui::kit::theme::install(&cc.egui_ctx);
            // The graphics card's adapter, a lost device and its errors, and each frame's size, in
            // the trace; a lost device leaves the window blank instead of closing it.
            if let Some(gpu) = cc.wgpu_render_state.as_ref() {
                gpu_watch::watch(gpu);
            }
            gpu_watch::install(&cc.egui_ctx, cc.wgpu_render_state.as_ref().map(|gpu| gpu.device.clone()));
            let owner = native_window(cc);
            window.editors_embeddable = owner.is_some();
            window.app.set_editor_owner(owner);
            window.app.set_settings(&cc.egui_ctx, settings);
            // Strengths default to zero. The experimental Appearance controls apply live;
            // unsupported renderers and reduced effects keep solid surfaces.
            // Liquid shares encoded and linear views of its captures. Older GL
            // adapters may draw egui but cannot create these aliases safely.
            if animations
                && let Some(gpu) = cc.wgpu_render_state.clone()
                && gpu.adapter.get_downlevel_capabilities().flags.contains(eframe::wgpu::DownlevelFlags::VIEW_FORMATS)
            {
                suhina_ui::kit::liquid::install(&cc.egui_ctx, std::sync::Arc::new(liquid::Liquid::new(gpu)));
            }
            // A device panel's `Strands` on the GPU; without it the panel draws a lighter version.
            if let Some(gpu) = cc.wgpu_render_state.clone() {
                suhina_ui::kit::strands::install(
                    &cc.egui_ctx,
                    std::sync::Arc::new(suhina_ui_gpu::strands::Strands::new(gpu)),
                );
            }
            let folder = window.themes.folder_text();
            window.app.set_themes(&cc.egui_ctx, theme_list, folder);
            window.app.set_keymap(keymap);
            if !animations {
                App::set_animations(&cc.egui_ctx, false);
            }
            window.share_about();
            #[cfg(target_os = "macos")]
            {
                window.mac_menu = mac_menu::install(&window.app.menus(), cc.egui_ctx.clone());
                // The bar's Open recent shows without the File menu being opened first.
                window.app.want_project_lists();
            }
            Ok(Box::new(window))
        }),
    );
    suhina_plugins::trace!("quit: the window is gone");
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

/// `Ok(None)` asks for the usage text.
fn parse_args(args: &[String]) -> Result<Option<Args>, String> {
    let mut parsed = Args { source: Source::Nothing, renderer: None, animations: true, new_instance: false };
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let source = match arg.as_str() {
            "--help" | "-h" => return Ok(None),
            "--demo" => Source::Demo,
            "--new-instance" => {
                parsed.new_instance = true;
                continue;
            }
            "--no-animations" => {
                parsed.animations = false;
                continue;
            }
            "--data-dir" => {
                let folder = it.next().ok_or("--data-dir takes the folder to keep Suhina's data in")?;
                let _first = DATA_DIR.set(PathBuf::from(folder));
                continue;
            }
            "--trace" => {
                let file = it.next().ok_or("--trace takes the file to write the log to")?;
                suhina_plugins::trace::start(std::path::Path::new(file));
                continue;
            }
            "--renderer" => {
                parsed.renderer = match it.next().map(String::as_str) {
                    Some("wgpu") => Some(eframe::Renderer::Wgpu),
                    Some("glow") => Some(eframe::Renderer::Glow),
                    other => return Err(format!("--renderer takes wgpu or glow, not {other:?}")),
                };
                continue;
            }
            // The process serial number older macOS versions give an app Finder starts.
            flag if flag.starts_with("-psn_") => continue,
            flag if flag.starts_with('-') => return Err(format!("unknown argument: {flag}")),
            path => Source::Als(PathBuf::from(path)),
        };
        if parsed.source != Source::Nothing {
            return Err("give one project".into());
        }
        parsed.source = source;
    }
    Ok(Some(parsed))
}

struct Window {
    app: App,
    /// The build's endpoints: later starts' projects, and agents working on the open projects
    /// (ADR 0028); `None` with `--new-instance`.
    agents: Option<suhina_automation::AppEndpoints>,
    /// Shown over the first frames while Suhina starts; gone once it has faded out.
    splash: Option<Splash>,
    /// What starting does once the splash is on screen.
    start_up: Option<StartUp>,
    graphics_now: Graphics,
    /// The main window is a Win32 or X11 one, which plug-in editors can be embedded in.
    editors_embeddable: bool,
    /// The window shows the desktop through its backgrounds' alpha; `None` until the first frame
    /// has asked the GPU whether it can.
    see_through: Option<bool>,
    /// The system blurs what shows through: on while the theme has a see-through background.
    blurred: bool,
    themes: theme_io::ThemeIo,
    /// The folder `themes` reads, to start reading another when the setting changes; `None` when
    /// it reads none, so it starts again.
    themes_folder: Option<PathBuf>,
    /// A folder was just moved, and the status bar says how: reading the themes again after it
    /// says nothing unless it fails.
    folder_moved: bool,
    /// Settings › Projects and backups › Settings folder as last applied: empty for the default.
    data_folder: String,
    /// The theme files' last error in the status bar, cleared once they read without one.
    theme_error: Option<String>,
    /// The projects opened and saved lately, for the project dialog.
    recent: recent::Recent,
    /// The macOS menu bar, once installed (#650).
    #[cfg(target_os = "macos")]
    mac_menu: Option<mac_menu::MacMenu>,
}

/// The slow part of starting, done in the window once the splash shows rather than before the
/// window opens: the browser's library (its saved indexes), the sample map and the project
/// asked for.
struct StartUp {
    source: Source,
    output_choice: OutputChoice,
    /// Warnings from reading the settings, keymap and themes.
    warnings: Vec<String>,
}

impl eframe::App for Window {
    /// Nothing behind the backgrounds while the theme asks for a see-through window: where none
    /// is painted, the desktop shows. An opaque theme clears to its color, so no alpha in it
    /// ever reaches the desktop.
    fn clear_color(&self, visuals: &eframe::egui::Visuals) -> [f32; 4] {
        if self.see_through == Some(true) && suhina_ui::kit::theme::window_fill().a() < u8::MAX {
            [0.0; 4]
        } else {
            // A window that cannot show the desktop clears to the panel color over black, opaque:
            // a theme's see-through colors then read dark, never as the white behind the window.
            let [r, g, b, _] = visuals.panel_fill.to_array();
            eframe::egui::Color32::from_rgba_premultiplied(r, g, b, 255).to_normalized_gamma_f32()
        }
    }

    fn ui(&mut self, ui: &mut eframe::egui::Ui, frame: &mut eframe::Frame) {
        crash_log::set_theme(&self.app.settings().theme);
        // Asked once the GPU and the window are both there, which can be a frame or two in.
        if self.see_through.is_none()
            && let (Some(gpu), Some(window)) = (frame.wgpu_render_state(), frame.winit_window())
        {
            let see_through = surface::composites_alpha(gpu, window.clone());
            if see_through {
                suhina_ui::kit::surface::install(ui.ctx(), surface::provider(gpu));
            }
            if suhina_plugins::trace::on() {
                suhina_plugins::trace::state("see-through window", see_through.to_string());
            }
            self.see_through = Some(see_through);
        }
        self.draw(ui, frame);
        // What the windows of their own show while the system resizes them.
        #[cfg(target_os = "macos")]
        if let Some(window) = frame.winit_window() {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            if let Ok(handle) = window.window_handle()
                && let RawWindowHandle::AppKit(main) = handle.as_raw()
            {
                mac_windows::pin_frames_top_left(main.ns_view.as_ptr().cast_const());
            }
        }
        suhina_ui::kit::liquid::finish_backdrops(ui.ctx());
        self.blur(frame);
    }

    /// Quitting: backups that quitting calls for are written, and the journal says nothing is
    /// left to offer next time.
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        let started = std::time::Instant::now();
        // Each step of the end, with its time, so a trace says which one a slow quit waits on
        // (#823).
        suhina_plugins::trace!("quit: on_exit");
        let finished_in_time = self.app.finish_backups();
        suhina_plugins::trace!("quit: backups written ({finished_in_time}) at {:?}", started.elapsed());
        let let_go_in_time = self.app.let_go_of_projects();
        suhina_plugins::trace!("quit: projects let go ({let_go_in_time}) at {:?}", started.elapsed());
        // The limit runs from here, so it also covers the theme worker: a theme file that stalls on
        // disk must not keep the process running past it.
        end_by(EXIT_LIMIT, || std::process::exit(0));
        self.themes.finish();
        suhina_plugins::trace!("quit: theme files written at {:?}", started.elapsed());
        // Restart now, after an update: the new build starts as this one closes.
        if self.app.restart_wanted()
            && let Err(e) = suhina_update::relaunch()
        {
            eprintln!("error: {e}");
        }
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        // Its parts drop after this: the trace's next line says how long they took (#823).
        suhina_plugins::trace!("quit: dropping the window's parts");
    }
}

/// Calls `end` once `limit` has passed, unless the process has ended before (#823): quitting
/// ends the process then even when something left over (a plug-in unloading, a thread joined
/// on the way out) would keep it running with no window.
fn end_by(limit: std::time::Duration, end: impl FnOnce() + Send + 'static) {
    let started = std::thread::Builder::new().name("ending".into()).spawn(move || {
        std::thread::sleep(limit);
        suhina_plugins::trace!("quit: still running {limit:?} after the projects were let go; ending");
        end();
    });
    if let Err(e) = started {
        eprintln!("error: could not watch the end of the process: {e}");
    }
}

impl Window {
    /// One frame of the window: the splash while starting, then the app and what it asked for.
    fn draw(&mut self, ui: &mut eframe::egui::Ui, frame: &mut eframe::Frame) {
        if let Some(splash) = self.splash.as_mut()
            && splash.take_start(ui.ctx())
            && let Some(start_up) = self.start_up.take()
        {
            self.start(start_up);
            self.app.check_updates_at_start(ui.ctx());
        }
        if let Some(splash) = self.splash.as_mut()
            && !splash.started()
        {
            // The window is not ready yet: only the splash.
            let _shown = splash.show(ui);
            return;
        }
        self.serve_agents(ui.ctx());
        self.open_finder_files(ui.ctx());
        #[cfg(target_os = "macos")]
        if let Some(menu) = &self.mac_menu {
            for id in menu.take() {
                self.app.queue_menu_item(&id);
            }
        }
        suhina_plugins::trace::timed("desktop UI", || self.app.ui(ui));
        if let Some(files) = self.app.take_drag_out() {
            let result = drag_out(frame, files);
            self.app.drag_out_ended(result);
        }
        #[cfg(target_os = "macos")]
        if let Some(menu) = &mut self.mac_menu {
            menu.sync(&self.app.menus());
            menu.follow_theme(suhina_ui::kit::theme::is_light());
        }
        if let Some((path, how)) = self.app.take_open_request() {
            self.open(&path, how);
        }
        if let Some(new) = self.app.take_new_request() {
            self.new_project(new);
        }
        if let Some(offer) = self.app.take_recovery_request() {
            match Session::recover(&offer.backup, offer.file.as_deref(), Some(&documents_base())) {
                Ok((session, warnings)) => {
                    self.show_session(session, warnings, OpenAs::NewTab);
                }
                Err(e) => self.app.set_status(Status::Error(e.message().to_owned())),
            }
        }
        self.answer_agents();
        if let Some(backup) = self.app.take_reveal_request()
            && let Err(e) = theme_files::reveal(&backup, true)
        {
            self.app.set_status(Status::Error(e));
        }
        // A file manager that could not be started on the thread that showed a file (Linux).
        if let Some(e) = theme_files::take_reveal_error() {
            self.app.set_status(Status::Error(e));
        }
        if let Some(path) = self.app.take_saved_path() {
            self.remember(&path);
        }
        if let Some(request) = self.app.take_pick_request()
            && let Some(path) = pick(&request, frame)
        {
            self.app.set_picked(request.field, path);
        }
        if let Some(path) = self.app.take_forget_request()
            && let Err(e) = self.recent.remove(&path)
        {
            self.app.set_status(Status::Error(e));
        }
        if let Some(folder) = self.app.take_lists_wanted() {
            self.app.set_project_lists(self.recent.existing(), recent::templates(&folder));
        }
        // Each project keeps its decoded audio in its session (ADR 0011).
        let _closed = self.app.take_closed();
        // Only the active project plays; one made active again gets an output.
        if let Some(id) = self.app.take_player_request() {
            match self.app.projects_mut().open_output(Some(id)) {
                Ok(notice) => {
                    if let Some(notice) = notice {
                        self.app.set_status(Status::Hint(notice));
                    }
                }
                Err(e) => self.app.set_status(Status::Error(e.to_string())),
            }
            self.share_about();
        }
        if let Some(settings) = self.app.take_changed_settings() {
            let saved = save_settings(&settings);
            self.settings_saved(ui.ctx(), saved, settings.data_folder.trim());
        }
        if let Some(keymap) = self.app.take_changed_keymap()
            && let Err(e) = save_file(KEYMAP_FILE, &keymap.to_json())
        {
            self.app.set_status(Status::Error(e));
        }
        suhina_plugins::trace::timed("theme sync", || self.sync_themes(ui.ctx()));
        if let Some(splash) = self.splash.as_mut()
            && !splash.show(ui)
        {
            self.splash = None;
        }
    }

    /// Turns the system's blur behind the window on while the theme has a see-through background.
    fn blur(&mut self, frame: &eframe::Frame) {
        let wanted = self.see_through == Some(true) && suhina_ui::kit::theme::see_through();
        if wanted == self.blurred {
            return;
        }
        let Some(window) = frame.winit_window() else { return };
        self.blurred = wanted;
        // The window server blurs what is behind the whole window, under everything drawn: on
        // macOS and on Wayland compositors that offer it (winit does nothing elsewhere).
        window.set_blur(wanted);
        // Windows has no such call in winit: DWM's acrylic, under the window's content.
        #[cfg(target_os = "windows")]
        {
            let result = if wanted {
                window_vibrancy::apply_acrylic(&**window, None)
            } else {
                window_vibrancy::clear_acrylic(&**window)
            };
            if let Err(e) = result {
                self.app.set_status(Status::Error(format!("could not blur behind the window: {e}")));
            }
        }
    }

    /// Before drawing (ADR 0028): opens the projects later starts of this build handed over,
    /// passes on what agents ask, and runs their work on the open projects, so this frame shows
    /// it.
    fn serve_agents(&mut self, ctx: &eframe::egui::Context) {
        let Some(agents) = self.agents.as_ref() else { return };
        agents.set_enabled(self.app.settings().agents);
        let share = self.app.settings().agents && self.app.settings().mcp_audio;
        self.app.projects_mut().set_mcp_audio(share);
        let include_project = self.app.settings().mcp_project_folder;
        let folders: Vec<PathBuf> = self.app.settings().mcp_write_folders.iter().map(PathBuf::from).collect();
        self.app.projects_mut().set_mcp_write_folders(include_project, &folders);
        let opens = agents.take_opens();
        for event in agents.take_events() {
            match event {
                suhina_automation::AppEvent::Ask { connection, client } => self.app.ask_agent(connection, client),
                suhina_automation::AppEvent::Gone { connection } => self.app.agent_gone(connection),
            }
        }
        if agents.run_jobs(self.app.projects_mut()) > 0 {
            self.app.note_outside_change();
        }
        self.app.set_agents(agents.connected());
        // A later start comes forward here, with its project if it had one.
        if let Some(files) = opens {
            ctx.send_viewport_cmd(eframe::egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(eframe::egui::ViewportCommand::Focus);
            for path in files {
                self.open(&path, OpenAs::NewTab);
            }
        }
    }

    /// The projects Finder asked Suhina to open while it runs (macOS; ADR 0042 › 4): the window
    /// comes forward and each opens in a tab of its own, as a later start's project does.
    fn open_finder_files(&mut self, ctx: &eframe::egui::Context) {
        let taken = suhina_mac_open::take();
        if taken.files.is_empty() && taken.left_out == 0 {
            return;
        }
        ctx.send_viewport_cmd(eframe::egui::ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(eframe::egui::ViewportCommand::Focus);
        self.open_taken(taken);
    }

    /// Opens what Finder asked for, each in a tab of its own, and says when it asked for more
    /// than Suhina opens at once.
    fn open_taken(&mut self, taken: suhina_mac_open::Taken) {
        for path in taken.files {
            self.open(&path, OpenAs::NewTab);
        }
        if taken.left_out > 0 {
            self.app.set_status(Status::Error(format!(
                "{} more projects were not opened: Suhina opens up to {} at once",
                taken.left_out,
                suhina_mac_open::MOST
            )));
        }
    }

    /// After drawing: the person's answers to agents, the agents they disconnected, and agents
    /// asked again when the last project ended a remembered decision.
    fn answer_agents(&mut self) {
        let Some(agents) = self.agents.as_ref() else { return };
        for (connection, allow) in self.app.take_agent_answers() {
            agents.answer(connection, allow);
        }
        for connection in self.app.take_agent_disconnects() {
            agents.disconnect(connection);
        }
        if self.app.take_agent_reask() {
            agents.reask_allowed();
        }
    }

    /// Starts the browser's library and the sample map, and opens the project asked for, or what
    /// Settings › Projects and backups › Startup project says without one.
    fn start(&mut self, start_up: StartUp) {
        let StartUp { source, output_choice, mut warnings } = start_up;
        warnings.extend(self.start_library());
        // The extensions store lives beside the library's indexes (ADR 0015), unless
        // SUHINA_EXTENSIONS named another root at start-up.
        if let Some(settings) = data_dir() {
            self.app.projects_mut().set_extensions_root(&settings.join("extensions"));
            // The shipped surface programs install into the store when it does not hold them,
            // so the port scan runs them without the user adding anything
            // (docs/spec/shipped-scripts.md, issue 1676); a failure joins the start-up
            // warnings.
            warnings.extend(self.app.projects_mut().install_shipped_scripts());
        }
        // What a crash left in the backups folder is offered (`docs/spec/backups.md`).
        self.app.offer_recovery();
        // Shown first, so what opening the project says comes after it.
        if let Some(warning) = warnings.first() {
            self.app.set_status(Status::Hint(warning.clone()));
        }
        // The projects Finder launched Suhina to open (macOS) take the place of the startup
        // project; they open below, after the one given on the command line, if any.
        let finder = suhina_mac_open::take();
        match source {
            // What Settings › Projects and backups › Startup project says; the last project is the newest recent one.
            Source::Nothing if finder.files.is_empty() => {
                self.app.open_at_start(self.recent.existing().into_iter().next());
            }
            Source::Nothing => {}
            Source::Demo => {
                self.app.projects_mut().close_preview_output();
                let session = Session::new(suhina_ui::demo::demo_project());
                let (session, opened) = with_audio(session, &output_choice);
                self.app.open_project(session, &opened, OpenAs::NewTab);
            }
            Source::Als(path) => self.open(&path, OpenAs::NewTab),
        }
        self.open_taken(finder);
    }

    /// Reads the browser's library in the data folder (browser.json and the folder indexes beside
    /// the settings, ADR 0012), and starts it and the sample map, which analyses its samples in the
    /// background (ADR 0013). Returns what went wrong.
    fn start_library(&mut self) -> Vec<String> {
        let mut library = suhina_library::Library::new(data_dir());
        let mut warnings = library.take_warnings();
        warnings.extend(library.start().err());
        self.app.set_file_library(library);
        self.app.projects_mut().start_sound_map();
        warnings
    }

    /// Opens a project in a new tab or in place of the active project: imports it, decodes its
    /// audio and starts playing it, stopped.
    fn open(&mut self, path: &Path, how: OpenAs) {
        // A theme package (a double-click on it, or handed over by a second start) is brought in.
        // A zipped project asks where to unpack it first (the app's prompt), then opens from there.
        if suhina_ui::app::is_theme_package(path) || path.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip")) {
            self.app.request_open(path.to_path_buf());
            return;
        }
        match self.app.projects_mut().open_path(path, suhina_session::OpenOptions { audio: false }) {
            Ok((session, warnings)) => {
                if self.show_session(session, warnings, how) {
                    self.remember(path);
                }
            }
            Err(e) => self.app.set_status(Status::Error(e.message().to_owned())),
        }
    }

    /// Makes a new project, blank or from a template, and opens it in a new tab.
    fn new_project(&mut self, new: NewProject) {
        let made = match new {
            NewProject::Blank { returns } => {
                Ok((Session::new(suhina_session::blank_project_with(returns.into())), Vec::new()))
            }
            NewProject::Template(path) => Session::from_template(&path, Some(&documents_base())),
        };
        match made {
            Ok((session, warnings)) => {
                self.show_session(session, warnings, OpenAs::NewTab);
            }
            Err(e) => self.app.set_status(Status::Error(e.message().to_owned())),
        }
    }

    /// Decodes a session's audio, starts it playing (stopped) and shows it.
    fn show_session(&mut self, mut session: Session, mut warnings: Vec<String>, how: OpenAs) -> bool {
        // The library's base is the session's before its first loads: a device's file state
        // may say a library-relative path ([ADR 0036]), which resolves against it. A load that
        // ran before the base was set missed, so the files are built again with it — before
        // the output opens, and the player hears them from the start.
        session.set_library_base(documents_base());
        session.sync_device_files();
        if let Err(error) = self.app.projects().ensure_output_can_close() {
            self.app.set_status(Status::Error(error.to_string()));
            return false;
        }
        // Outside the project's folder only the person's own saved files and library folders
        // are read (`docs/spec/missing-files.md` › Project file boundaries), as the CLI and MCP do.
        warnings.extend(self.app.projects_mut().load_audio(&mut session));
        let waveforms = suhina_ui::kit::waveform::from_pool(session.audio());
        let opened = open_project_with_audio(&mut self.app, session, warnings, how);
        if opened {
            self.app.set_waveforms(waveforms);
        }
        let _closed = self.app.take_closed();
        self.share_about();
        opened
    }

    /// Puts a project opened or saved first among the recent ones.
    fn remember(&mut self, path: &Path) {
        if let Err(e) = self.recent.add(path) {
            self.app.set_status(Status::Error(e));
        }
        self.app.record_project(path);
        // The system's menu bar shows Open recent without the File menu being opened.
        if cfg!(target_os = "macos") {
            self.app.want_project_lists();
        }
    }

    /// After the settings were `saved`, moves the settings folder when they choose another one.
    /// When they could not be saved the folder stays, so nothing moves without them.
    fn settings_saved(&mut self, ctx: &eframe::egui::Context, saved: Result<(), String>, chosen: &str) {
        match saved {
            Ok(()) => self.move_data_folder(ctx, chosen),
            Err(error) => {
                self.app.revert_data_folder(self.data_folder.clone());
                self.app.set_status(Status::Error(error));
            }
        }
    }

    /// Settings › Projects and backups › Settings folder changed (the person confirmed the move): a backup of
    /// Suhina's data is made beside it, the data moves into the folder chosen (what is there
    /// already is kept) and is used from now on; empty moves it back to the default.
    fn move_data_folder(&mut self, ctx: &eframe::egui::Context, chosen: &str) {
        if chosen == self.data_folder {
            return;
        }
        let previous = std::mem::replace(&mut self.data_folder, chosen.to_owned());
        let Some(default) = default_data_dir() else { return };
        if data_override().is_some() {
            self.app.set_status(Status::Hint("--data-dir or SUHINA_DATA chooses the settings folder this time".into()));
            return;
        }
        let to = if chosen.is_empty() { default.clone() } else { PathBuf::from(chosen) };
        if !to.is_absolute() {
            self.app
                .set_status(Status::Error(format!("{} is not a whole path; the settings folder stays", to.display())));
            self.app.revert_data_folder(previous.clone());
            self.data_folder = previous;
            return;
        }
        let from = data_dir().unwrap_or_else(|| default.clone());
        let pointer = (!chosen.is_empty()).then_some(to.as_path());
        // The extension store rides when it is the settings folder's own: an independent
        // `SUHINA_EXTENSIONS` root keeps its place (the session refuses a caller's root then).
        let extensions_rides = std::env::var_os("SUHINA_EXTENSIONS").is_none();
        // Nothing may write in the folder while it moves: the backups being written finish, the
        // themes in it are written out, and the library and the sample map let go of it. All three
        // start again, in the folder that is then in use: the themes in `sync_themes`.
        let old_themes = from.join(THEMES_FOLDER);
        // A link stays where it is, and so does a Themes folder setting that names it.
        let themes_ride = data_folder::is_folder(&old_themes);
        let moved = if self.app.projects_mut().pause_backups(MOVE_WAIT) {
            if self.themes_folder.as_ref() == Some(&old_themes) {
                self.release_themes();
            }
            self.app.set_file_library(suhina_library::Library::new(None));
            let switch = || data_folder::point(&default, pointer);
            let moved = data_folder::move_data(&from, &to, false, extensions_rides, switch);
            if moved.is_ok()
                && let Ok(mut current) = MOVED_DATA_DIR.lock()
            {
                *current = Some(to.clone());
            }
            for warning in self.start_library() {
                eprintln!("warning: {warning}");
            }
            moved
        } else {
            Err("the settings folder stays: a backup is still being written; try again in a moment".into())
        };
        self.folder_moved = true;
        match moved {
            Ok(data_folder::Moved { backup, files, left }) => {
                let settings_kept = self.use_kept_files(ctx, &to, &files);
                self.app.projects_mut().backups_moved_to(to.join(suhina_session::backup::SETTINGS_SUBFOLDER), &files);
                crash_log::set_folder(to.join(CRASHES_FOLDER));
                self.app.set_default_themes_folder(to.join(THEMES_FOLDER));
                if themes_ride {
                    self.app.themes_folder_moved(&old_themes);
                }
                // The extension store reads the new folder's from now on; an independent
                // `SUHINA_EXTENSIONS` root was not moved and the session keeps it.
                if extensions_rides {
                    self.app.projects_mut().set_extensions_root(&to.join("extensions"));
                }
                // The settings were moved with the rest; they are written there whole now, unless
                // the folder had its own.
                let settings = self.app.settings().clone();
                if !settings_kept && let Err(e) = save_settings(&settings) {
                    self.app.set_status(Status::Error(e));
                    return;
                }
                self.app.set_status(moved_status(&format!("{} files", files.len()), &to, &backup, left));
            }
            Err(error) => {
                // The setting goes back too: left at the folder refused, every later change of
                // settings would try the move again, each time with a backup of its own.
                self.app.revert_data_folder(previous.clone());
                self.data_folder = previous;
                self.app.set_status(Status::Error(error));
            }
        }
    }

    /// Uses the settings, keys and recent projects the folder `to` had before the move that made
    /// the copies `files`, as the next start would: they were kept, and the ones in use would be
    /// written over them at the next change. Whether `to` had settings.
    fn use_kept_files(&mut self, ctx: &eframe::egui::Context, to: &Path, files: &[(PathBuf, PathBuf)]) -> bool {
        let kept = |name: &str| {
            let file = to.join(name);
            file.is_file() && !files.iter().any(|(_, copy)| *copy == file)
        };
        if kept(RECENT_FILE) {
            self.recent = recent::Recent::load(Some(to.join(RECENT_FILE)));
        } else {
            self.recent.set_file(Some(to.join(RECENT_FILE)));
        }
        let mut warnings = Vec::new();
        if kept(KEYMAP_FILE) {
            let (keymap, unread) = load_keymap(Some(to));
            self.app.set_keymap(keymap);
            warnings.extend(unread);
        }
        let settings_kept = kept(SETTINGS_FILE);
        if settings_kept {
            let (mut settings, unread) = load_settings(Some(to));
            settings.data_folder.clone_from(&self.data_folder);
            // An output that is open stays; the next one opens on the device they name.
            use_device_settings(&mut self.app, &settings);
            self.app.set_settings(ctx, settings);
            warnings.extend(unread);
        }
        for warning in warnings {
            eprintln!("warning: {warning}");
        }
        settings_kept
    }

    /// Writes out the themes edited and ends their worker, so nothing writes in their folder;
    /// [`Window::sync_themes`] starts another, on the folder then in use.
    fn release_themes(&mut self) {
        self.themes.finish();
        self.themes_folder = None;
    }

    /// Does what Settings asked of the theme files (write, rename, read again, back up, export
    /// the template, bring in a dropped file, show the folder) and reads a theme file saved
    /// elsewhere. While a theme file is in use the folder is looked at every second.
    fn sync_themes(&mut self, ctx: &eframe::egui::Context) {
        // The themes folder moved, as the person agreed: a backup beside the old one, then its
        // themes go to the new one before it is read.
        if let Some((from, to)) = self.app.take_theme_move()
            && from != to
            // A folder that is a link stays where it is, with its themes.
            && data_folder::is_folder(&from)
        {
            match data_folder::move_data(&from, &to, true, false, || Ok(())) {
                Ok(data_folder::Moved { backup, files, left }) => {
                    let what = format!("{} theme files", files.len());
                    self.app.set_status(moved_status(&what, &to, &backup, left));
                }
                Err(error) => {
                    self.app.revert_themes_folder(&from);
                    self.app.set_status(Status::Error(error));
                }
            }
            self.folder_moved = true;
        }
        let moved = std::mem::take(&mut self.folder_moved);
        // Settings › Themes › Themes folder changed: the themes are read from the new one.
        let wanted = themes_env().or_else(|| Some(self.app.themes_folder()));
        // A folder that is not there (a path half typed) is not read; the default is made, and so
        // is one while no worker reads any, since themes are saved through it.
        let make = self.app.settings().themes_folder.trim().is_empty() || self.themes_folder.is_none();
        if wanted != self.themes_folder && (make || wanted.as_ref().is_some_and(|f| f.is_dir())) {
            match theme_io::ThemeIo::new(theme_files::ThemeFiles::new(wanted.clone())) {
                Ok(themes) => {
                    self.themes = themes;
                    self.themes.queue(suhina_ui::settings::themes::FileAction::Reload { quiet: moved });
                    if let Some(folder) = wanted.as_ref().filter(|_| !moved) {
                        self.app.set_status(Status::Done(format!("Reading themes from {}", folder.display())));
                    }
                }
                Err(error) => self.app.set_status(Status::Error(error)),
            }
            self.themes_folder = wanted;
        }
        for action in self.app.take_theme_actions() {
            self.themes.queue(action);
        }
        if let Some(reply) = self.themes.tick(ctx) {
            if let Some(css) = reply.user_css {
                suhina_ui::kit::native_css::set_user_sheet(css);
                ctx.request_repaint();
            }
            if let Some(names) = reply.reserved {
                self.app.reserve_theme_ids(names);
            }
            if reply.replace {
                self.app.set_themes(ctx, reply.entries, reply.folder);
            } else {
                for entry in reply.entries {
                    self.app.put_theme(ctx, entry);
                }
            }
            if let Some(id) = reply.select {
                self.app.use_theme(ctx, &id);
            }
            if let Some((path, name)) = reply.conflict {
                self.app.ask_theme_import(path, name);
            }
            let clean = reply.notices.iter().all(Result::is_ok);
            if clean && let Some(error) = self.theme_error.take() {
                self.app.clear_error(&error);
            }
            for notice in reply.notices {
                self.app.set_status(match notice {
                    Ok(message) => Status::Done(message),
                    Err(error) => {
                        self.theme_error = Some(error.clone());
                        Status::Error(error)
                    }
                });
            }
        }
    }

    /// Tells the Settings page what is in use.
    fn share_about(&mut self) {
        self.app.set_about(About {
            graphics_now: Some(self.graphics_now),
            editors_embeddable: self.editors_embeddable,
            ..Default::default()
        });
    }
}

/// `"<what> <file>"`, and the file shown in the file manager.
/// Shows the system's file or folder dialog `request` asks for; `None` when it was cancelled.
/// It waits on the main thread, as macOS requires, and stays above the window, which owns it.
fn pick(request: &suhina_ui::interaction::pick::PickRequest, frame: &eframe::Frame) -> Option<PathBuf> {
    let mut dialog = rfd::FileDialog::new().set_title(request.field.title()).set_parent(frame);
    if let Some(start) = request.start.as_ref().filter(|s| s.is_dir()) {
        dialog = dialog.set_directory(start);
    }
    if request.field.folder() {
        dialog.pick_folder()
    } else if request.field == suhina_ui::interaction::pick::PickField::ExportFile {
        // The export writes a file that need not exist yet: a save dialog, not an open one.
        dialog.add_filter(request.field.filter_label(), request.field.extensions()).save_file()
    } else {
        dialog.add_filter(request.field.filter_label(), request.field.extensions()).pick_file()
    }
}

/// The picture beside the pointer while samples are dragged out of the window.
#[cfg(any(target_os = "windows", target_os = "macos"))]
const DRAG_OUT_IMAGE: &[u8] = include_bytes!("drag_out.png");

/// Hands `files` to the system as a drag the file manager copies where they are dropped, never
/// moves (#865): whether they were dropped, when the system says so before it returns (Windows
/// does; macOS reports later and the status line says nothing).
#[cfg(any(target_os = "windows", target_os = "macos"))]
fn drag_out(frame: &eframe::Frame, files: Vec<PathBuf>) -> Result<bool, String> {
    let (sender, receiver) = std::sync::mpsc::channel();
    drag::start_drag(
        frame,
        drag::DragItem::Files(files),
        drag::Image::Raw(DRAG_OUT_IMAGE.to_vec()),
        move |result, _| {
            let _ = sender.send(matches!(result, drag::DragResult::Dropped));
        },
        drag::Options { mode: drag::DragMode::Copy, ..Default::default() },
    )
    .map_err(|e| e.to_string())?;
    Ok(receiver.try_recv().unwrap_or(false))
}

/// Linux has no drag of files out of a winit window yet: Copy to folder… does the same.
#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn drag_out(_frame: &eframe::Frame, _files: Vec<PathBuf>) -> Result<bool, String> {
    Err("dragging samples out is not available on this system yet; right-click one and choose Copy to folder…".into())
}

fn saved(path: &Path, what: &str) -> String {
    let _shown = theme_files::reveal(path, true);
    format!("{what} {}", path.display())
}

/// Suhina's icon for the window, the Dock and Suhina › About Suhina: without one eframe shows its
/// own. Inside `Suhina.app` on macOS the empty icon tells eframe to leave the Dock alone, so it
/// keeps the bundle's icon, which macOS draws with rounded corners; an image set at run time is
/// drawn square as it is (#799). Run from outside a bundle there is no icon to keep.
fn app_icon() -> Option<eframe::egui::IconData> {
    if cfg!(target_os = "macos") && in_app_bundle() {
        return Some(eframe::egui::IconData::default());
    }
    eframe::icon_data::from_png_bytes(include_bytes!("../../../assets/brand/suhina-icon.png")).ok()
}

/// Whether this program runs from an app bundle.
fn in_app_bundle() -> bool {
    std::env::current_exe().ok().and_then(|exe| exe.canonicalize().ok()).is_some_and(|exe| is_bundle_program(&exe))
}

/// Whether `exe` is a program in an app bundle's `Contents/MacOS`.
fn is_bundle_program(exe: &Path) -> bool {
    let mut up = exe.ancestors().skip(1).map(|dir| dir.file_name().and_then(|name| name.to_str()));
    up.next() == Some(Some("MacOS"))
        && up.next() == Some(Some("Contents"))
        && up.next().flatten().is_some_and(|app| app.ends_with(".app"))
}

/// What the status bar says once `what` moved to `to`: where the backup is, and what could not be
/// taken out of the old folder.
fn moved_status(what: &str, to: &Path, backup: &Path, left: Option<String>) -> Status {
    let done = format!("Moved {what} to {}; a backup of them is in {}", to.display(), backup.display());
    match left {
        None => Status::Done(done),
        Some(left) => Status::Hint(format!("{done}; the old folder is not empty: {left}")),
    }
}

/// The app id whose folder holds the settings: the old one while only its folder exists
/// (copying it under the new name failed), so the settings stay readable.
/// The data folder `--data-dir` chose for this run.
static DATA_DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

/// Suhina's data folder: `--data-dir`, `SUHINA_DATA`, the folder chosen in Settings › Projects and
/// backups › Settings folder (named in the default folder, `data_folder`), or Suhina's folder of the
/// user's app data. Worked out once, at the first call after the command line is read.
fn data_dir() -> Option<PathBuf> {
    if let Some(moved) = MOVED_DATA_DIR.lock().ok().and_then(|moved| moved.clone()) {
        return Some(moved);
    }
    static RESOLVED: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    RESOLVED.get_or_init(|| suhina_plugins::library::resolve_data_folder(data_override(), default_data_dir())).clone()
}

/// The folder Suhina's data was moved to while it runs (Settings › Projects and backups › Settings folder).
static MOVED_DATA_DIR: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);

/// The data folder `--data-dir` or `SUHINA_DATA` gives for this run, over the setting.
fn data_override() -> Option<PathBuf> {
    DATA_DIR.get().cloned().or_else(|| std::env::var_os("SUHINA_DATA").filter(|v| !v.is_empty()).map(PathBuf::from))
}

/// Suhina's folder of the user's app data, where the chosen folder is named: the folder eframe
/// keeps the window's storage in (`app_id`), which the CLI finds through
/// `suhina_plugins::library::default_data_folder`.
fn default_data_dir() -> Option<PathBuf> {
    eframe::storage_dir(app_id())
}

/// The themes folder `SUHINA_THEMES` names, which wins over the setting.
fn themes_env() -> Option<PathBuf> {
    std::env::var_os("SUHINA_THEMES").filter(|v| !v.is_empty()).map(PathBuf::from)
}

fn app_id() -> &'static str {
    match (eframe::storage_dir(APP_ID), eframe::storage_dir(OLD_APP_ID)) {
        (Some(new), Some(old)) if !new.exists() && old.is_dir() => OLD_APP_ID,
        _ => APP_ID,
    }
}

/// Where projects are saved and templates kept until the settings say otherwise: `Suhina`
/// in the user's documents folder, or the folder made under the program's old name while only
/// that one exists (projects there stay where recent lists and links expect them).
fn default_folders() -> (PathBuf, PathBuf) {
    let base = documents_base();
    (base.join("Projects"), base.join("Templates"))
}

/// `Suhina` in the user's documents folder, or the folder made under the program's old name
/// while only that one exists; defaults are built beside it.
fn documents_base() -> PathBuf {
    suhina_session::documents_base()
}

/// Connects the output `choice` names to `session`, playing its audio; a device that is gone
/// falls back to the default with a warning, and without any output the project still opens.
/// Returns the session and warnings.
fn with_audio(mut session: Session, choice: &OutputChoice) -> (Session, Vec<String>) {
    match suhina_output::open_chosen(session.project(), session.audio(), session.device_assets(), choice, None) {
        Ok(opened) => {
            session.attach_player(opened.player);
            (session, opened.notice.into_iter().collect())
        }
        Err(e) => (session, vec![format!("no audio output: {e}")]),
    }
}

/// Activate first: adding/replacing the tab closes the previous player and preview.
/// Opening the device before that would overlap two owners of the same driver.
fn open_project_with_audio(app: &mut App, session: Session, mut warnings: Vec<String>, how: OpenAs) -> bool {
    let name =
        session.source().and_then(|p| p.file_name()).map_or("the project".into(), |n| n.to_string_lossy().to_string());
    let Some(id) = app.open_project(session, &warnings, how) else { return false };
    match app.projects_mut().open_output(Some(id)) {
        Ok(notice) => {
            warnings.extend(notice);
            let status = match warnings.len() {
                0 => Status::Done(format!("Opened {name}")),
                1 => Status::Hint(format!("Opened {name}: {}", warnings.first().map_or("", String::as_str))),
                n => Status::Hint(format!(
                    "Opened {name} with {n} warnings; the first: {}",
                    warnings.first().map_or("", String::as_str)
                )),
            };
            app.set_status(status);
        }
        Err(error) => app.set_status(Status::Error(error.to_string())),
    }
    true
}

/// The main window's native handle, for plug-in editors to float above it (ADR 0006): a Win32
/// `HWND` or an X11 window id; `None` elsewhere (Wayland, macOS), where the plug-in host cannot
/// open editors yet.
/// On Linux the window opens as an X11 one whenever an X server is there (`DISPLAY`): the
/// desktop's own, or XWayland on a Wayland desktop, which every distribution ships. Plug-in
/// editors are X11 windows (the hosts open them with `DISPLAY` too), and only an X11 window
/// can own them or embed them (ADR 0006); a Wayland window could do neither. Without
/// `DISPLAY` winit chooses as usual (Wayland), and editors do not open: the host opens them
/// only as X11 windows, so they need an X server.
#[cfg(target_os = "linux")]
fn x11_first() -> Option<eframe::EventLoopBuilderHook> {
    use winit::platform::x11::EventLoopBuilderExtX11;
    let display = std::env::var("DISPLAY").is_ok_and(|d| !d.is_empty());
    display.then(|| {
        Box::new(|builder: &mut eframe::EventLoopBuilder<eframe::UserEvent>| {
            builder.with_x11();
        }) as eframe::EventLoopBuilderHook
    })
}

#[cfg(not(target_os = "linux"))]
fn x11_first() -> Option<eframe::EventLoopBuilderHook> {
    None
}

// An X11 window id is a `c_ulong`: 32 bits on Windows, 64 on Linux, where `u64::from` changes
// nothing.
#[allow(clippy::useless_conversion)]
fn native_window(cc: &eframe::CreationContext<'_>) -> Option<u64> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match cc.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => u64::try_from(handle.hwnd.get()).ok(),
        RawWindowHandle::Xlib(handle) => Some(u64::from(handle.window)),
        RawWindowHandle::Xcb(handle) => Some(u64::from(handle.window.get())),
        _ => None,
    }
}

/// eframe's wgpu settings: on Windows the DX12 swapchain is made from a DirectComposition visual,
/// the kind that hands the window's alpha to the compositor, and only DX12 and GL are started.
fn wgpu_options() -> eframe::egui_wgpu::WgpuConfiguration {
    #[allow(unused_mut)]
    let mut options = eframe::egui_wgpu::WgpuConfiguration::default();
    #[cfg(target_os = "windows")]
    if let eframe::egui_wgpu::WgpuSetup::CreateNew(create) = &mut options.wgpu_setup {
        create.instance_descriptor.backends = windows_backends(eframe::wgpu::Backends::from_env());
        create.instance_descriptor.backend_options.dx12.presentation_system =
            eframe::wgpu::Dx12SwapchainKind::DxgiFromVisual;
    }
    options
}

/// The wgpu backends Suhina starts on Windows: the ones `WGPU_BACKEND` names, else DX12 with GL
/// as the fallback. Vulkan is left out because wgpu lists the adapters of every backend it is
/// given, and starting Vulkan loads the GPU's Vulkan driver and the layers installed on the
/// machine even though the window is drawn with DX12. A faulty one crashes the app at launch:
/// Intel's driver 31.0.101.2135 for UHD Graphics 620 does, with no layer loaded.
#[cfg(any(target_os = "windows", test))]
fn windows_backends(from_env: Option<eframe::wgpu::Backends>) -> eframe::wgpu::Backends {
    from_env.unwrap_or(eframe::wgpu::Backends::DX12 | eframe::wgpu::Backends::GL)
}

#[cfg(test)]
mod wgpu_backend_tests {
    use super::windows_backends;
    use eframe::wgpu::Backends;

    #[test]
    fn windows_starts_dx12_and_gl_but_not_vulkan() {
        let backends = windows_backends(None);
        assert!(backends.contains(Backends::DX12));
        assert!(backends.contains(Backends::GL));
        assert!(!backends.contains(Backends::VULKAN));
    }

    #[test]
    fn wgpu_backend_from_the_environment_wins() {
        assert_eq!(windows_backends(Some(Backends::VULKAN)), Backends::VULKAN);
    }
}

/// The height of macOS's title bar and the radius of a window's corners, in points: 32 and 16
/// from macOS 26 on, 28 and 10 before it.
fn mac_window_frame() -> (f32, u8) {
    let version = std::process::Command::new("sw_vers").arg("-productVersion").output().ok();
    let major = version
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .and_then(|text| text.trim().split('.').next().and_then(|n| n.parse::<u32>().ok()));
    if major.is_some_and(|major| major >= 26) { (32.0, 16) } else { (28.0, 10) }
}

/// Gives the projects the audio device, its inputs and the MIDI ports of `settings`.
fn use_device_settings(app: &mut App, settings: &Settings) {
    let projects = app.projects_mut();
    projects.set_output_choice(settings.output_choice());
    // Each audio device keeps its input and its default track input (Settings › Audio,
    // `audio.setTrackInput`): new audio tracks hear the chosen device's.
    projects.set_device_inputs(settings.device_inputs());
    // The MIDI controllers, every port on but the ones the settings turn off (Settings › MIDI,
    // `midi.*`, ADR 0017).
    projects.set_midi_mpe(settings.midi_mpe.clone());
    projects.set_midi_inputs_off(settings.midi_inputs_off.clone());
}

/// The settings saved in `folder`, or the defaults when there are none yet.
fn load_settings(folder: Option<&Path>) -> (Settings, Vec<String>) {
    let text = match folder.map(|folder| std::fs::read_to_string(folder.join(SETTINGS_FILE))) {
        Some(Ok(text)) => Some(text),
        Some(Err(e)) if e.kind() != std::io::ErrorKind::NotFound => {
            return (Settings::default(), vec![format!("could not read the settings: {e}")]);
        }
        _ => None,
    };
    let (mut settings, warnings) =
        text.as_deref().map_or_else(|| (Settings::default(), Vec::new()), Settings::from_text);
    // On macOS the bar at the top of the screen has the window's menus: the window's own bar is
    // off until the settings say otherwise.
    let said = text.as_deref().is_some_and(|text| text.lines().any(|line| line.trim_start().starts_with("menu_bar")));
    if cfg!(target_os = "macos") && !said {
        settings.view.menu_bar = false;
    }
    (settings, warnings)
}

fn save_settings(settings: &Settings) -> Result<(), String> {
    save_file(SETTINGS_FILE, &settings.to_text())
}

/// The keymap saved in `folder` over the default keys, or the defaults when there is none yet.
fn load_keymap(folder: Option<&Path>) -> (Keymap, Vec<String>) {
    match folder.map(|folder| std::fs::read_to_string(folder.join(KEYMAP_FILE))) {
        Some(Ok(text)) => Keymap::from_json(&text),
        Some(Err(e)) if e.kind() != std::io::ErrorKind::NotFound => {
            (Keymap::default(), vec![format!("could not read the keymap: {e}")])
        }
        _ => (Keymap::default(), Vec::new()),
    }
}

/// Writes one of Suhina's files in its app-data folder.
fn save_file(name: &str, text: &str) -> Result<(), String> {
    let dir = data_dir().ok_or("there is no folder to keep settings in")?;
    std::fs::create_dir_all(&dir).map_err(|e| save_error::message(name, &e))?;
    write_whole(&dir.join(name), text).map_err(|e| save_error::message(name, &e))
}

/// Writes `text` to `path` whole or not at all: into a file beside it, then renamed over it, so a
/// crash or a full disk while writing never leaves the settings half written (they would then be
/// read as defaults). A link stays, and the file it names is written; a link to a file that is not
/// there is an error, since writing over it would replace the link.
fn write_whole(path: &Path, text: &str) -> std::io::Result<()> {
    if std::fs::symlink_metadata(path).is_ok_and(|m| m.is_symlink()) {
        return suhina_fs::write_atomic(&std::fs::canonicalize(path)?, text);
    }
    suhina_fs::write_atomic(path, text)
}

#[cfg(test)]
mod tests {
    struct ExclusiveTestOutput(std::sync::Arc<std::sync::atomic::AtomicBool>);

    struct TestOutputOwner(std::sync::Arc<std::sync::atomic::AtomicBool>);

    impl Drop for TestOutputOwner {
        fn drop(&mut self) {
            self.0.store(false, std::sync::atomic::Ordering::Release);
        }
    }

    impl suhina_session::OutputHandle for TestOutputOwner {
        fn close(self: Box<Self>) -> Option<(u32, suhina_engine::Plugins)> {
            None
        }
    }

    impl suhina_session::AudioSystem for ExclusiveTestOutput {
        fn hosts(&self) -> Vec<suhina_session::audio::HostInfo> {
            Vec::new()
        }

        fn open(
            &self,
            project: &suhina_engine::model::Project,
            _audio: &suhina_engine::AudioPool,
            _assets: &suhina_engine::DeviceAssets,
            _choice: &OutputChoice,
            previous: Option<suhina_session::Player>,
        ) -> Result<suhina_session::audio::Opened, String> {
            drop(previous);
            self.0
                .compare_exchange(
                    false,
                    true,
                    std::sync::atomic::Ordering::AcqRel,
                    std::sync::atomic::Ordering::Acquire,
                )
                .map_err(|_| "previous output is still open".to_string())?;
            let owner = TestOutputOwner(std::sync::Arc::clone(&self.0));
            let mut renderer = suhina_engine::Renderer::new(project, 48_000, suhina_session::devices())
                .map_err(|error| error.to_string())?;
            Ok(suhina_session::audio::Opened {
                player: suhina_session::Player::new(renderer.controller(), Some(Box::new(owner))),
                notice: None,
                plugins_kept: false,
            })
        }
    }

    #[test]
    fn desktop_new_and_replace_release_the_old_output_before_opening_the_new_one() {
        let mut app = App::new();
        app.projects_mut().set_audio_system(std::sync::Arc::new(ExclusiveTestOutput(Default::default())));
        for how in [OpenAs::NewTab, OpenAs::NewTab, OpenAs::Replace] {
            assert!(open_project_with_audio(&mut app, Session::new(Default::default()), Vec::new(), how));
            let id = app.projects().active().unwrap();
            assert!(app.projects().get(id).unwrap().player().is_some());
            assert!(matches!(app.status(), Status::Done(_)));
        }
        assert_eq!(app.projects().len(), 2);
        assert_eq!(app.projects().outputs_opened(), 3);
    }

    #[test]
    fn desktop_output_failure_keeps_the_new_project_and_reports_the_error() {
        let mut app = App::new();
        let busy = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
        app.projects_mut().set_audio_system(std::sync::Arc::new(ExclusiveTestOutput(busy)));
        let mut project = suhina_engine::model::Project::default();
        project.transport.tempo_bpm = 137.0;
        assert!(open_project_with_audio(&mut app, Session::new(project), Vec::new(), OpenAs::NewTab));
        let id = app.projects().active().unwrap();
        let kept = app.projects().get(id).unwrap();
        assert_eq!(kept.project().transport.tempo_bpm, 137.0);
        assert!(kept.player().is_none());
        assert!(matches!(app.status(), Status::Error(error) if error.contains("previous output is still open")));
    }

    /// The end of the process is called for once its limit has passed (#823).
    #[test]
    fn quitting_ends_the_process_after_its_limit() {
        let (ended, end) = std::sync::mpsc::channel();
        super::end_by(std::time::Duration::ZERO, move || {
            let _ = ended.send(());
        });
        assert!(end.recv().is_ok(), "the end was called");
    }

    use super::*;

    fn parse(v: &[&str]) -> Result<Option<Args>, String> {
        parse_args(&v.iter().map(|s| s.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn settings_are_written_whole_over_the_old_file() {
        let dir = std::env::temp_dir().join(format!("suhina-write-whole-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.txt");
        std::fs::write(&path, "old").unwrap();
        write_whole(&path, "animations = off\n").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "animations = off\n");
        assert!(!dir.join("settings.txt.tmp").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn one_project_or_none() {
        assert_eq!(parse(&[]).ok().flatten().map(|a| a.source), Some(Source::Nothing));
        assert_eq!(parse(&["--demo"]).ok().flatten().map(|a| a.source), Some(Source::Demo));
        assert_eq!(parse(&["set.als"]).ok().flatten().map(|a| a.source), Some(Source::Als("set.als".into())));
        assert!(matches!(parse(&["--help"]), Ok(None)));
        assert!(parse(&["--bogus"]).is_err());
        assert!(parse(&["a.als", "b.als"]).is_err());
        // The process serial number older macOS versions give an app Finder starts is no project.
        let psn = parse(&["-psn_0_12345", "Song.suhina"]).ok().flatten().map(|a| a.source);
        assert_eq!(psn, Some(Source::Als("Song.suhina".into())));
    }

    #[test]
    fn renderer_and_animations_can_be_chosen() {
        let args = parse(&["--demo", "--renderer", "glow", "--no-animations"]).ok().flatten();
        assert_eq!(args.as_ref().map(|a| a.renderer), Some(Some(eframe::Renderer::Glow)));
        assert_eq!(args.map(|a| a.animations), Some(false));
        assert!(parse(&["--renderer", "metal"]).is_err());
        assert!(parse(&["--renderer"]).is_err());
    }

    #[test]
    fn a_new_instance_is_asked_for_by_its_flag() {
        assert_eq!(parse(&["set.als"]).ok().flatten().map(|a| a.new_instance), Some(false));
        let args = parse(&["--new-instance", "set.als"]).ok().flatten();
        assert_eq!(args.as_ref().map(|a| a.new_instance), Some(true));
        assert_eq!(args.map(|a| a.source), Some(Source::Als("set.als".into())));
    }

    #[test]
    fn a_program_in_contents_macos_of_an_app_is_in_a_bundle() {
        assert!(is_bundle_program(Path::new("/Applications/Suhina.app/Contents/MacOS/suhina")));
        assert!(is_bundle_program(Path::new("/Users/me/Desktop/suhina-pr879/Suhina.app/Contents/MacOS/suhina")));
        assert!(!is_bundle_program(Path::new("/Users/me/suhina-daw/target/release/suhina")));
        assert!(!is_bundle_program(Path::new("/Users/me/Suhina/Contents/MacOS/suhina")));
        assert!(!is_bundle_program(Path::new("/Contents/MacOS/suhina")));
        assert!(!is_bundle_program(Path::new("suhina")));
    }
}

#[cfg(test)]
mod open_tests;
