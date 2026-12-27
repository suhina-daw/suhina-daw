// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Settings of the window's layout and editing that live in their own lines of the settings
//! file: the Launcher mixer's height, where the detail area goes, and whether a double-click on an
//! empty slot or lane makes a clip (`docs/design/components.md` › Settings).

/// The Launcher mixer's height in points: the least, the default and the most a file may say
/// (the view clamps it further to the space it has).
pub const MIXER_HEIGHTS: (u32, u32, u32) = (46, 166, 2000);

/// `db` as the settings keep a level, in tenths of a dB; silence as -160 dB.
pub fn tenths(db: f64) -> i16 {
    if db.is_finite() { (db.clamp(-160.0, 100.0) * 10.0).round() as i16 } else { -1600 }
}

/// The narrowest and the widest a return may be set to, in points.
pub const RETURN_WIDTHS: (u16, u16) = (crate::kit::theme::RETURN_COLUMN as u16, crate::kit::theme::TRACK_COLUMN as u16);

/// The least and the most the default volume may be, in dB.
pub const VOLUME_DEFAULT_RANGE: (f64, f64) = (-24.0, 6.0);

/// How Arrangement waveforms and note previews choose their ink, independently of clip names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WaveformColor {
    /// The theme's color (`clip-waveform`, `clip-notes`), or Dark where it gives none.
    #[default]
    Theme,
    Auto,
    Light,
    Dark,
    Custom,
}

impl WaveformColor {
    fn name(self) -> &'static str {
        match self {
            Self::Theme => "theme",
            Self::Auto => "auto",
            Self::Light => "light",
            Self::Dark => "dark",
            Self::Custom => "custom",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WaveformAppearance {
    pub mode: WaveformColor,
    pub custom: egui::Color32,
}

impl Default for WaveformAppearance {
    fn default() -> Self {
        Self { mode: WaveformColor::Theme, custom: egui::Color32::from_rgb(232, 228, 221) }
    }
}

impl WaveformAppearance {
    pub fn ink(self, automatic: egui::Color32) -> egui::Color32 {
        match self.mode {
            WaveformColor::Auto => automatic,
            WaveformColor::Light => egui::Color32::from_rgb(240, 237, 232),
            WaveformColor::Dark | WaveformColor::Theme => egui::Color32::from_rgb(32, 31, 29),
            WaveformColor::Custom => self.custom,
        }
    }
}

/// How the Arrangement's automation envelopes are colored (Settings › Arrangement › Automation ›
/// Automation color).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AutomationColor {
    /// Each envelope in its track's color.
    #[default]
    Track,
    /// Every envelope's line in one color and every point in one color: the theme's
    /// `automation-line[fixed]` and `automation-point[fixed]`, or the colors chosen here.
    Fixed,
}

impl AutomationColor {
    fn name(self) -> &'static str {
        match self {
            Self::Track => "track",
            Self::Fixed => "fixed",
        }
    }
}

/// The automation color setting: the choice, and the line and point colors **Fixed** uses where
/// they are chosen here rather than taken from the theme (`None`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AutomationAppearance {
    pub mode: AutomationColor,
    pub line: Option<egui::Color32>,
    pub point: Option<egui::Color32>,
}

/// A color the settings file keeps as `theme` or `#RRGGBB`.
fn themed_color(color: Option<egui::Color32>) -> String {
    color.map_or_else(|| "theme".to_owned(), crate::kit::theme::hex)
}

/// What [`themed_color`] wrote: `Some(None)` for `theme`, `None` when it is neither.
fn parse_themed_color(value: &str) -> Option<Option<egui::Color32>> {
    if value == "theme" { Some(None) } else { crate::kit::theme::parse_hex(value).map(Some) }
}

/// Where the detail area goes: beside the browser, or under it across the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DetailLayout {
    /// The detail area starts right of the browser, which runs down to the status bar.
    #[default]
    Beside,
    /// The detail area spans the whole window width; the browser ends above it.
    FullWidth,
}

impl DetailLayout {
    fn param(self) -> &'static str {
        match self {
            Self::Beside => "beside",
            Self::FullWidth => "full_width",
        }
    }
}

/// What samples dropped on a folder in the browser do (#943).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FolderDrop {
    /// A question asks whether to move or copy them, and can remember the answer.
    #[default]
    Ask,
    Move,
    Copy,
}

impl FolderDrop {
    fn param(self) -> &'static str {
        match self {
            Self::Ask => "ask",
            Self::Move => "move",
            Self::Copy => "copy",
        }
    }

    fn parse(value: &str) -> Option<Self> {
        match value {
            "ask" => Some(Self::Ask),
            "move" => Some(Self::Move),
            "copy" => Some(Self::Copy),
            _ => None,
        }
    }
}

/// Which of a track header's buttons the Arrangement shows (Settings › Arrangement › Track header
/// buttons). A hidden button's state stays as it is: the mixer's strip and the commands still set
/// it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrackButtons {
    pub solo: bool,
    /// Off by default: the cue output is for listening ahead on a second output, which most
    /// setups do not have.
    pub cue: bool,
    pub arm: bool,
    /// The MIDI monitor button ("Auto").
    pub monitor: bool,
}

impl Default for TrackButtons {
    fn default() -> Self {
        Self { solo: true, cue: false, arm: true, monitor: true }
    }
}

impl TrackButtons {
    /// The settings file's key of each button, and the button.
    fn keys(&mut self) -> [(&'static str, &mut bool); 4] {
        [
            ("track_header_solo", &mut self.solo),
            ("track_header_cue", &mut self.cue),
            ("track_header_arm", &mut self.arm),
            ("track_header_monitor", &mut self.monitor),
        ]
    }

    fn to_text(mut self) -> String {
        self.keys()
            .iter()
            .map(|(key, shown)| {
                format!(
                    "{key} = {}
",
                    if **shown { "on" } else { "off" }
                )
            })
            .collect()
    }

    /// Reads one line of the settings file; `false` when it is not one of these.
    fn parse(&mut self, key: &str, value: &str) -> bool {
        let shown = match value {
            "on" => true,
            "off" => false,
            _ => return false,
        };
        for (name, button) in self.keys() {
            if name == key {
                *button = shown;
                return true;
            }
        }
        false
    }
}

/// The gain envelope's grid steps Settings offers, in tenths of a dB.
pub const ENVELOPE_STEPS: [u8; 5] = [5, 10, 20, 30, 60];

impl ViewSettings {
    /// What the Arrangement's gain envelopes are drawn and edited with.
    pub fn envelope(&self) -> crate::arrangement::envelope::EnvelopeSettings {
        crate::arrangement::envelope::EnvelopeSettings {
            show: self.envelope_show,
            ceiling: f64::from(self.envelope_ceiling),
            step: f64::from(self.envelope_step) / 10.0,
            free: self.envelope_free,
            all: self.envelope_all,
        }
    }
}

/// The settings this module reads and writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ViewSettings {
    /// Experimental materials, independent of theme colors. Each 0..=100 strength defaults off.
    pub liquid: crate::kit::liquid::Options,
    pub track_sizes: super::track_sizes::TrackSizes,
    /// Which buttons the Arrangement's track headers show.
    pub track_buttons: TrackButtons,
    pub waveform: WaveformAppearance,
    /// The audio editor's waveform in the theme's `clip-waveform` color; off, in the clip's
    /// color (its own, else its track's), as the Arrangement colors the clip.
    pub audio_editor_theme_waveform: bool,
    /// A warp marker's line down the audio editor's waveform can be dragged as its flag can.
    pub audio_editor_line_drag: bool,
    /// How automation envelopes are colored: in their track's color, or in one line and one
    /// point color (#1518).
    pub automation: AutomationAppearance,
    /// The color selected track headers and clips are filled with (#1217, #1218).
    pub selection: crate::kit::selection::SelectionLook,
    /// Audio clip color strength, as a percentage of its source RGB color.
    pub audio_color_strength: u8,
    /// Track header color strength, as a percentage of its source RGB color.
    pub header_color_strength: u8,
    /// Show sends in a disclosure panel rather than in the name row.
    pub send_panel: bool,
    /// The Launcher mixer's height, in points.
    pub mixer_height: u32,
    /// The strips' fader height the divider under their device lists sets, in points; 0 is
    /// automatic.
    pub strip_fader: u32,
    /// The level a dragged volume stops at and a double-click puts it to, in tenths of a dB.
    pub volume_default: i16,
    /// The metronome's level, as it was left, in tenths of a dB.
    pub metronome_level: i16,
    /// The FX tracks at the end of the list stay at the views' edge instead of scrolling with the
    /// others.
    pub fx_docked: bool,
    /// How wide the returns are in the Launcher and the mixers, in points; the most is as wide as
    /// the tracks.
    pub return_width: u16,
    /// The Launcher view shows its mixer under the slots.
    pub launcher_mixer: bool,
    /// Both views' strips show their Inserts and their Sends, where they are tall enough.
    pub mixer_inserts: bool,
    pub mixer_sends: bool,
    /// The devices in the Inserts have their place in the chain, from 1, before their names.
    pub mixer_insert_numbers: bool,
    /// The mixer strips show their I/O sections (the I/O button over Main's strip).
    pub mixer_io: bool,
    /// The mixer's height from before the I/O button grew it, to go back to when the I/O
    /// sections are hidden again; 0 is none (the button did not change the height).
    pub mixer_io_restore: u32,
    /// The Arrangement view shows its mixer, the strips under the timeline (View › Show mixer).
    pub arrangement_mixer: bool,
    /// The height of that mixer's strips, in points, their headers apart.
    pub arrangement_mixer_height: u32,
    /// [`Self::mixer_io_restore`] for that mixer.
    pub arrangement_mixer_io_restore: u32,
    pub detail_layout: DetailLayout,
    /// A double-click on an empty slot or an empty spot of a lane makes an empty clip of the track's kind.
    pub double_click_clip: bool,
    /// A click anywhere on an automation lane adds a point; off (the default), only a click on or
    /// near the line does, and a double-click adds one anywhere.
    pub automation_click_anywhere: bool,
    /// A lane mounted from a hosted plug-in goes into a group of that plug-in's lanes, named after
    /// it, one group a plug-in (on by default, #1322).
    pub automation_group_plugins: bool,
    /// What a track's top automation lane shows when its lanes are first opened: none, the
    /// track's volume (the default) or its pan (#1322).
    pub automation_top_lane: crate::arrangement::automation_lanes::TopLane,
    /// Audio clips with gain envelope points show their line while not being edited (on by
    /// default).
    pub envelope_show: bool,
    /// The highest gain a gain envelope point can be dragged to, in dB: 3, 6 (the default), 12
    /// or 24.
    pub envelope_ceiling: u8,
    /// The gain envelope's dB grid, in tenths of a dB (10, 1 dB, by default).
    pub envelope_step: u8,
    /// Gain envelope points move freely by default, instead of on the dB grid.
    pub envelope_free: bool,
    /// Edit gain envelope opens every audio clip's envelope at once (on by default), rather than
    /// one clip's at a time.
    pub envelope_all: bool,
    /// Clip menus carry a name field that renames in place, instead of Rename (off by default).
    pub menu_name_field: bool,
    /// Notes placed over others of their key replace them (on by default); Settings shows it the
    /// other way round, as Allow stacked notes.
    pub notes_replace: bool,
    /// With stacked notes off, a note covered from its start by notes placed over it goes whole (on
    /// by default), rather than keeping what runs on past them (Covered notes).
    pub covered_whole: bool,
    /// Pasting onto a selected arrangement clip replaces that clip at its start.
    pub replace_clip: bool,
    /// How long the crossfade of a part comped from a take is: 10, 20 or 40 milliseconds, or 0
    /// for [`Self::take_crossfade_custom`].
    pub take_crossfade: u32,
    /// The length in milliseconds when `take_crossfade` is custom.
    pub take_crossfade_custom: u32,
    /// The window shows its own menu bar. The macOS app turns it off when the settings file does not
    /// say (`main.rs`), since the bar at the top of the screen has the same menus there.
    pub menu_bar: bool,
    /// Draw the Launcher and Arrangement switch as icons instead of text.
    pub view_icons: bool,
    /// Center the always-visible application name in the application bar.
    pub app_name_centered: bool,
    /// Show the active project's name in the application bar.
    pub bar_project_name: bool,
    /// Show project tempo and meter in the application bar.
    pub bar_project_timing: bool,
    /// Center project information; otherwise place it at the left.
    pub bar_project_centered: bool,
    /// Opacity of neutral surfaces above the private background image, 0..=100.
    pub background_tint: u8,
    /// Blur radius for the background image, in logical display pixels.
    pub background_blur: u8,
    /// Ctrl+drag over a clip selects time; off (the default), a drag from a clip's upper half
    /// does.
    pub time_select_ctrl: bool,
    /// Lower half: a clip's lower half moves it and its upper half selects time; off (the
    /// default), its name bar moves it and its body selects time.
    pub clip_halves: bool,
    /// The grid shows through the clips in the Arrangement view (on by default).
    pub grid_in_clips: bool,
    /// The Arrangement's waveform zoom in percent, 100 … 1600 (×1 … ×16): audio clips drawn
    /// larger, never louder. Saved as the factor.
    pub waveform_zoom: u32,
    /// Alt held while an audio clip's edge is dragged stretches its audio (on by default).
    pub stretch_alt: bool,
    /// Ctrl+R with several clips selected renames them all at once (on by default, #693).
    pub rename_selected: bool,
    /// Clips picked while stopped move the play start marker to the first one's start (on by
    /// default, #721).
    pub play_from_clip: bool,
    /// A long parameter list opened from its device's chevron scrolls down in two columns, instead
    /// of continuing in columns to the right (the default).
    pub device_list_vertical: bool,
    /// With the devices in a row, a clip's editor (the piano roll) keeps its place when Devices is
    /// shown: the devices stack in a column beside the view, as with the Stack layout (off by
    /// default).
    pub stack_in_piano_roll: bool,
    /// New tracks all get the palette's first color, instead of the next one in turn (off by
    /// default, #709).
    pub fixed_track_color: bool,
    /// A new clip takes its track's color, instead of the theme's MIDI or audio clip default
    /// (on by default).
    pub new_clip_track_color: bool,
    /// The browser shows Recent's kinds as chips over its list rather than as items indented
    /// under it in the sidebar (#711).
    pub recent_chips: bool,
    /// The Arrangement view leaves out the return tracks' rows (its "Hide FX tracks" button).
    pub returns_hidden: bool,
    /// The Arrangement view leaves out the bus tracks' rows (its "Hide buses" button).
    pub buses_hidden: bool,
    /// A new blank project gets the A and B return tracks (on by default); off, it starts with
    /// none, so no sends show until a return is inserted (#898).
    pub new_returns: u8,
    /// A copy of a track whose name is taken reads "Bass (2)" (on by default) or, off, "Bass #2"
    /// (#946).
    pub copy_wrapped: bool,
    /// Alt and the wheel change only the lane under the pointer (a track's or an automation
    /// lane's); off (the default), every lane (#957).
    pub alt_wheel_one: bool,
    /// What samples dropped on a folder in the browser do: ask, move or copy (#943).
    pub folder_drop: FolderDrop,
    /// Desktop-only consent to remove processing when dissolving an emptied audio group.
    /// Off asks first; CLI and MCP always supply their own explicit group ids.
    pub remove_group_processing: bool,
    /// The Arrangement's toolbar of tools shows, and the tool keys choose them while it has the
    /// focus (off by default, #991).
    pub arrangement_toolbar: bool,
    /// The Arrangement's grid when Suhina starts, and again when this is changed: a fixed value
    /// such as `1/4` or an adaptive width such as `adaptive narrow` (1/4 by default).
    pub default_grid: &'static str,
}

/// The values Settings › Arrangement › Default grid offers, as the settings file keeps them.
pub const DEFAULT_GRIDS: [&str; 14] = [
    "adaptive widest",
    "adaptive wide",
    "adaptive medium",
    "adaptive narrow",
    "adaptive narrowest",
    "8 bars",
    "4 bars",
    "2 bars",
    "1 bar",
    "1/2",
    "1/4",
    "1/8",
    "1/16",
    "1/32",
];

impl Default for ViewSettings {
    fn default() -> Self {
        Self {
            liquid: crate::kit::liquid::Options::default(),
            track_sizes: super::track_sizes::TrackSizes::default(),
            track_buttons: TrackButtons::default(),
            waveform: WaveformAppearance::default(),
            audio_editor_theme_waveform: false,
            audio_editor_line_drag: false,
            automation: AutomationAppearance::default(),
            selection: crate::kit::selection::SelectionLook::default(),
            audio_color_strength: 82,
            header_color_strength: 10,
            send_panel: true,
            mixer_height: MIXER_HEIGHTS.1,
            strip_fader: 0,
            volume_default: 0,
            metronome_level: -60,
            fx_docked: true,
            return_width: RETURN_WIDTHS.1,
            launcher_mixer: true,
            mixer_inserts: true,
            mixer_insert_numbers: false,
            mixer_sends: true,
            mixer_io: false,
            mixer_io_restore: 0,
            arrangement_mixer: false,
            arrangement_mixer_height: MIXER_HEIGHTS.1,
            arrangement_mixer_io_restore: 0,
            detail_layout: DetailLayout::Beside,
            double_click_clip: true,
            automation_click_anywhere: false,
            automation_group_plugins: true,
            automation_top_lane: crate::arrangement::automation_lanes::TopLane::Volume,
            envelope_show: true,
            envelope_ceiling: 6,
            envelope_step: 10,
            envelope_free: false,
            envelope_all: true,
            menu_name_field: false,
            notes_replace: true,
            covered_whole: true,
            replace_clip: false,
            take_crossfade: 10,
            take_crossfade_custom: 10,
            menu_bar: true,
            view_icons: false,
            app_name_centered: false,
            bar_project_name: true,
            bar_project_timing: false,
            bar_project_centered: true,
            background_tint: 70,
            background_blur: 12,
            time_select_ctrl: false,
            clip_halves: false,
            grid_in_clips: true,
            waveform_zoom: 100,
            stretch_alt: true,
            rename_selected: true,
            play_from_clip: true,
            device_list_vertical: false,
            stack_in_piano_roll: false,
            fixed_track_color: false,
            new_clip_track_color: true,
            recent_chips: false,
            returns_hidden: false,
            buses_hidden: false,
            new_returns: 2,
            copy_wrapped: true,
            alt_wheel_one: false,
            folder_drop: FolderDrop::Ask,
            remove_group_processing: false,
            arrangement_toolbar: false,
            default_grid: "1/4",
        }
    }
}

impl ViewSettings {
    /// How long the crossfade of a part comped from a take is, in milliseconds.
    pub fn take_crossfade_ms(&self) -> u32 {
        if self.take_crossfade == 0 { self.take_crossfade_custom } else { self.take_crossfade }
    }

    /// How a copy of a track with a taken name reads, as `track.paste` and `track.duplicate`
    /// take it: "wrapped" ("Bass (2)") or "hash" ("Bass #2").
    pub fn copy_suffix(&self) -> &'static str {
        if self.copy_wrapped { "wrapped" } else { "hash" }
    }

    /// The lines this module adds to the settings file.
    pub fn to_text(&self) -> String {
        format!(
            "device_list_scroll = {}\nsession_mixer_height = {}\nsession_strip_fader = {}\nsession_mixer_io = {}\nsession_mixer_io_restore = {}\narrangement_mixer = {}\narrangement_mixer_height = {}\narrangement_mixer_io_restore = {}\ndetail_layout = {}\ndouble_click_clip = {}\nmenu_name_field = {}\nnotes_replace = {}\ncovered_notes = {}\ntime_select = {}\nstretch_alt_drag = {}\nrename_selected_clips = {}\nplay_from_selected_clip = {}\nnew_track_color = {}\nnew_clip_color = {}\nbrowser_recent = {}\narrangement_returns = {}\narrangement_buses = {}\nnew_project_returns = {}\ncopy_names = {}\nalt_wheel = {}\nbrowser_folder_drop = {}\narrangement_toolbar = {}\nclip_drag = {}\nclip_grid = {}\nwaveform_zoom = {}\nautomation_click = {}\nautomation_group = {}\nautomation_top_lane = {}\n",
            if self.device_list_vertical { "vertical" } else { "horizontal" },
            self.mixer_height,
            self.strip_fader,
            if self.mixer_io { "on" } else { "off" },
            self.mixer_io_restore,
            if self.arrangement_mixer { "shown" } else { "hidden" },
            self.arrangement_mixer_height,
            self.arrangement_mixer_io_restore,
            self.detail_layout.param(),
            if self.double_click_clip { "on" } else { "off" },
            if self.menu_name_field { "on" } else { "off" },
            if self.notes_replace { "on" } else { "off" },
            if self.covered_whole { "delete" } else { "keep" },
            if self.time_select_ctrl { "ctrl_drag" } else { "clip_lower_half" },
            if self.stretch_alt { "on" } else { "off" },
            if self.rename_selected { "on" } else { "off" },
            if self.play_from_clip { "on" } else { "off" },
            if self.fixed_track_color { "fixed" } else { "alternating" },
            if self.new_clip_track_color { "track" } else { "theme" },
            if self.recent_chips { "chips" } else { "indented" },
            if self.returns_hidden { "hidden" } else { "shown" },
            if self.buses_hidden { "hidden" } else { "shown" },
            match self.new_returns {
                0 => "none",
                2 => "two",
                4 => "four",
                _ => "six",
            },
            self.copy_suffix(),
            if self.alt_wheel_one { "pointer" } else { "all" },
            self.folder_drop.param(),
            if self.arrangement_toolbar { "on" } else { "off" },
            if self.clip_halves { "halves" } else { "name_bar" },
            if self.grid_in_clips { "on" } else { "off" },
            f64::from(self.waveform_zoom) / 100.0,
            if self.automation_click_anywhere { "anywhere" } else { "line" },
            if self.automation_group_plugins { "on" } else { "off" },
            match self.automation_top_lane {
                crate::arrangement::automation_lanes::TopLane::None => "none",
                crate::arrangement::automation_lanes::TopLane::Volume => "volume",
                crate::arrangement::automation_lanes::TopLane::Pan => "pan",
            },
        ) + &format!("empty_group_processing = {}\n", if self.remove_group_processing { "remove" } else { "ask" })
            + &format!(
                "waveform_color = {}
audio_editor_waveform_color = {}
audio_editor_marker_line_drag = {}
waveform_custom_color = {}
audio_clip_color_strength = {}
track_header_color_strength = {}
arrangement_sends = {}
default_volume = {:.1}
metronome_level = {:.1}
fx_tracks_at_end = {}
return_width = {}
launcher_mixer = {}
mixer_inserts = {}
mixer_sends = {}
mixer_insert_numbers = {}
",
                self.waveform.mode.name(),
                if self.audio_editor_theme_waveform { "theme" } else { "track" },
                if self.audio_editor_line_drag { "on" } else { "off" },
                crate::kit::theme::hex(self.waveform.custom),
                self.audio_color_strength,
                self.header_color_strength,
                if self.send_panel { "panel" } else { "inline" },
                f64::from(self.volume_default) / 10.0,
                f64::from(self.metronome_level) / 10.0,
                if self.fx_docked { "fixed" } else { "scroll" },
                self.return_width,
                if self.launcher_mixer { "shown" } else { "hidden" },
                if self.mixer_inserts { "on" } else { "off" },
                if self.mixer_sends { "on" } else { "off" },
                if self.mixer_insert_numbers { "on" } else { "off" },
            )
            + &format!(
                "automation_color = {}
automation_line_color = {}
automation_point_color = {}
selection_color = {}
selection_custom_color = {}
",
                self.automation.mode.name(),
                themed_color(self.automation.line),
                themed_color(self.automation.point),
                self.selection.mode.name(),
                crate::kit::theme::hex(self.selection.custom),
            )
            + &format!(
                "liquid_panel_strength = {}\nliquid_track_strength = {}\nliquid_clip_strength = {}\n",
                self.liquid.panels, self.liquid.tracks, self.liquid.clips,
            )
            + &format!("replace_clip = {}\n", if self.replace_clip { "on" } else { "off" })
            + &format!("stack_in_piano_roll = {}\n", if self.stack_in_piano_roll { "on" } else { "off" })
            + &format!(
                "take_crossfade = {}\ntake_crossfade_custom = {}\n",
                if self.take_crossfade == 0 { "custom".to_string() } else { self.take_crossfade.to_string() },
                self.take_crossfade_custom
            )
            + &format!("view_switch = {}\n", if self.view_icons { "icons" } else { "text" })
            + &format!("menu_bar = {}\n", if self.menu_bar { "on" } else { "off" })
            + &format!(
                "app_name_centered = {}\nbar_project_name = {}\nbar_project_timing = {}\nbar_project_centered = {}\n",
                self.app_name_centered, self.bar_project_name, self.bar_project_timing, self.bar_project_centered
            )
            + &format!("background_tint = {}\nbackground_blur = {}\n", self.background_tint, self.background_blur)
            + &format!("arrangement_grid = {}\n", self.default_grid)
            + &format!(
                "gain_envelope_show = {}\ngain_envelope_ceiling = {}\ngain_envelope_step = {}\ngain_envelope_move = {}\ngain_envelope_editing = {}\n",
                if self.envelope_show { "on" } else { "off" },
                self.envelope_ceiling,
                f64::from(self.envelope_step) / 10.0,
                if self.envelope_free { "free" } else { "grid" },
                if self.envelope_all { "all" } else { "one" },
            )
            + &self.track_buttons.to_text()
            + &self.track_sizes.to_text()
    }

    /// Reads one line of the settings file; `false` when the key and value are not one of these
    /// settings, so the caller goes on with its own.
    pub fn parse(&mut self, key: &str, value: &str) -> bool {
        if self.track_sizes.parse(key, value) || self.track_buttons.parse(key, value) {
            return true;
        }
        match (key, value) {
            // Retired experimental native backdrop: accept old preferences without enabling it.
            ("windows_mica", "on" | "off") => {}
            ("background_tint" | "background_blur", value) => {
                let Ok(value) = value.parse::<u8>() else { return false };
                if key == "background_tint" {
                    self.background_tint = value.min(100);
                } else {
                    self.background_blur = value.min(40);
                }
            }
            (
                "app_name_centered" | "bar_project_name" | "bar_project_timing" | "bar_project_centered",
                "true" | "false",
            ) => {
                let on = value == "true";
                match key {
                    "app_name_centered" => self.app_name_centered = on,
                    "bar_project_name" => self.bar_project_name = on,
                    "bar_project_timing" => self.bar_project_timing = on,
                    _ => self.bar_project_centered = on,
                }
            }
            ("replace_clip", "on" | "off") => self.replace_clip = value == "on",
            ("take_crossfade", "custom") => self.take_crossfade = 0,
            ("take_crossfade", "10" | "20" | "40") => self.take_crossfade = value.parse().unwrap_or(10),
            ("take_crossfade_custom", ms) if ms.parse::<u32>().is_ok_and(|ms| (1..=500).contains(&ms)) => {
                self.take_crossfade_custom = ms.parse().unwrap_or(10);
            }
            ("view_switch", "text" | "icons") => self.view_icons = value == "icons",
            ("menu_bar", "on" | "off") => self.menu_bar = value == "on",
            ("liquid_panel_strength" | "liquid_track_strength" | "liquid_clip_strength", strength) => {
                let Ok(strength) = strength.parse::<u32>() else { return false };
                let strength = strength.min(100) as u8;
                match key {
                    "liquid_panel_strength" => self.liquid.panels = strength,
                    "liquid_track_strength" => self.liquid.tracks = strength,
                    _ => self.liquid.clips = strength,
                }
            }
            ("audio_clip_color_strength" | "track_header_color_strength", strength) => {
                let Ok(strength) = strength.parse::<u32>() else { return false };
                let strength = strength.min(100) as u8;
                if key == "audio_clip_color_strength" {
                    self.audio_color_strength = strength;
                } else {
                    self.header_color_strength = strength;
                }
            }
            ("waveform_color", mode) => {
                self.waveform.mode = match mode {
                    "theme" => WaveformColor::Theme,
                    "auto" => WaveformColor::Auto,
                    "light" => WaveformColor::Light,
                    "dark" => WaveformColor::Dark,
                    "custom" => WaveformColor::Custom,
                    _ => return false,
                };
            }
            ("audio_editor_waveform_color", "track") => self.audio_editor_theme_waveform = false,
            ("audio_editor_waveform_color", "theme") => self.audio_editor_theme_waveform = true,
            ("audio_editor_marker_line_drag", "on") => self.audio_editor_line_drag = true,
            ("audio_editor_marker_line_drag", "off") => self.audio_editor_line_drag = false,
            ("waveform_custom_color", color) => {
                let Some(color) = crate::kit::theme::parse_hex(color) else { return false };
                self.waveform.custom = color;
            }
            ("automation_color", "track") => self.automation.mode = AutomationColor::Track,
            ("automation_color", "fixed") => self.automation.mode = AutomationColor::Fixed,
            ("automation_line_color" | "automation_point_color", color) => {
                let Some(color) = parse_themed_color(color) else { return false };
                if key == "automation_line_color" {
                    self.automation.line = color;
                } else {
                    self.automation.point = color;
                }
            }
            ("selection_color", mode) => {
                let Some(mode) = crate::kit::selection::SelectionColor::parse(mode) else { return false };
                self.selection.mode = mode;
            }
            ("selection_custom_color", color) => {
                let Some(color) = crate::kit::theme::parse_hex(color) else { return false };
                self.selection.custom = color;
            }
            ("session_mixer_height", height) => match height.parse::<u32>() {
                Ok(height) => self.mixer_height = height.clamp(MIXER_HEIGHTS.0, MIXER_HEIGHTS.2),
                Err(_) => return false,
            },
            ("fx_tracks_at_end", "fixed" | "scroll") => self.fx_docked = value == "fixed",
            ("return_width", width) => match width.parse::<u16>() {
                Ok(width) => self.return_width = width.clamp(RETURN_WIDTHS.0, RETURN_WIDTHS.1),
                Err(_) => return false,
            },
            ("launcher_mixer", "shown" | "hidden") => self.launcher_mixer = value == "shown",
            ("mixer_inserts", "on" | "off") => self.mixer_inserts = value == "on",
            ("mixer_insert_numbers", "on" | "off") => self.mixer_insert_numbers = value == "on",
            ("mixer_sends", "on" | "off") => self.mixer_sends = value == "on",
            ("metronome_level", db) => match db.parse::<f64>() {
                Ok(db) if db.is_finite() => self.metronome_level = tenths(db.clamp(-160.0, 6.0)),
                _ => return false,
            },
            ("default_volume", db) => match db.parse::<f64>() {
                Ok(db) if db.is_finite() => {
                    let (low, high) = VOLUME_DEFAULT_RANGE;
                    self.volume_default = (db.clamp(low, high) * 10.0).round() as i16;
                }
                _ => return false,
            },
            ("session_strip_fader", fader) => match fader.parse::<u32>() {
                Ok(fader) => self.strip_fader = fader.min(MIXER_HEIGHTS.2),
                Err(_) => return false,
            },
            ("session_mixer_io", "on" | "off") => self.mixer_io = value == "on",
            ("session_mixer_io_restore", height) => match height.parse::<u32>() {
                Ok(0) => self.mixer_io_restore = 0,
                Ok(height) => self.mixer_io_restore = height.clamp(MIXER_HEIGHTS.0, MIXER_HEIGHTS.2),
                Err(_) => return false,
            },
            ("arrangement_mixer", "shown" | "hidden") => self.arrangement_mixer = value == "shown",
            ("arrangement_mixer_height", height) => match height.parse::<u32>() {
                Ok(height) => self.arrangement_mixer_height = height.clamp(MIXER_HEIGHTS.0, MIXER_HEIGHTS.2),
                Err(_) => return false,
            },
            ("arrangement_mixer_io_restore", height) => match height.parse::<u32>() {
                Ok(0) => self.arrangement_mixer_io_restore = 0,
                Ok(height) => {
                    self.arrangement_mixer_io_restore = height.clamp(MIXER_HEIGHTS.0, MIXER_HEIGHTS.2);
                }
                Err(_) => return false,
            },
            ("detail_layout", "beside") => self.detail_layout = DetailLayout::Beside,
            ("detail_layout", "full_width") => self.detail_layout = DetailLayout::FullWidth,
            ("double_click_clip", "on" | "off") => self.double_click_clip = value == "on",
            ("automation_click", "anywhere" | "line") => self.automation_click_anywhere = value == "anywhere",
            ("automation_group", "on" | "off") => self.automation_group_plugins = value == "on",
            ("automation_top_lane", "none") => {
                self.automation_top_lane = crate::arrangement::automation_lanes::TopLane::None
            }
            ("automation_top_lane", "volume") => {
                self.automation_top_lane = crate::arrangement::automation_lanes::TopLane::Volume
            }
            ("automation_top_lane", "pan") => {
                self.automation_top_lane = crate::arrangement::automation_lanes::TopLane::Pan
            }
            ("gain_envelope_show", "on" | "off") => self.envelope_show = value == "on",
            ("gain_envelope_ceiling", "3" | "6" | "12" | "24") => self.envelope_ceiling = value.parse().unwrap_or(6),
            ("gain_envelope_step", step) => match step.parse::<f64>() {
                Ok(db) if ENVELOPE_STEPS.contains(&((db * 10.0).round() as u8)) => {
                    self.envelope_step = (db * 10.0).round() as u8;
                }
                _ => return false,
            },
            ("gain_envelope_move", "free" | "grid") => self.envelope_free = value == "free",
            ("gain_envelope_editing", "all" | "one") => self.envelope_all = value == "all",
            ("menu_name_field", "on" | "off") => self.menu_name_field = value == "on",
            ("notes_replace", "on" | "off") => self.notes_replace = value == "on",
            ("covered_notes", "delete" | "keep") => self.covered_whole = value == "delete",
            ("time_select", "ctrl_drag" | "clip_lower_half") => self.time_select_ctrl = value == "ctrl_drag",
            ("stretch_alt_drag", "on" | "off") => self.stretch_alt = value == "on",
            ("rename_selected_clips", "on" | "off") => self.rename_selected = value == "on",
            ("play_from_selected_clip", "on" | "off") => self.play_from_clip = value == "on",
            ("device_list_scroll", "horizontal" | "vertical") => self.device_list_vertical = value == "vertical",
            ("stack_in_piano_roll", "on" | "off") => self.stack_in_piano_roll = value == "on",
            ("new_track_color", "fixed" | "alternating") => self.fixed_track_color = value == "fixed",
            ("new_clip_color", "track" | "theme") => self.new_clip_track_color = value == "track",
            ("browser_recent", "chips" | "indented") => self.recent_chips = value == "chips",
            ("arrangement_returns", "hidden" | "shown") => self.returns_hidden = value == "hidden",
            ("arrangement_buses", "hidden" | "shown") => self.buses_hidden = value == "hidden",
            ("arrangement_sends", "panel" | "inline") => self.send_panel = value == "panel",
            ("new_project_returns", "none") => self.new_returns = 0,
            ("new_project_returns", "two") => self.new_returns = 2,
            ("new_project_returns", "four") => self.new_returns = 4,
            ("new_project_returns", "six") => self.new_returns = 6,
            ("copy_names", "wrapped" | "hash") => self.copy_wrapped = value == "wrapped",
            ("empty_group_processing", "ask" | "remove") => self.remove_group_processing = value == "remove",
            ("alt_wheel", "pointer" | "all") => self.alt_wheel_one = value == "pointer",
            ("browser_folder_drop", drop) if FolderDrop::parse(drop).is_some() => {
                self.folder_drop = FolderDrop::parse(drop).unwrap_or_default();
            }
            ("arrangement_toolbar", "on" | "off") => self.arrangement_toolbar = value == "on",
            ("arrangement_grid", grid) if DEFAULT_GRIDS.contains(&grid) => {
                self.default_grid = DEFAULT_GRIDS.iter().find(|g| **g == grid).copied().unwrap_or("1/4");
            }
            ("clip_drag", "halves" | "name_bar") => self.clip_halves = value == "halves",
            ("clip_grid", "on" | "off") => self.grid_in_clips = value == "on",
            ("waveform_zoom", zoom) => match zoom.parse::<f32>() {
                Ok(zoom) if zoom.is_finite() => self.waveform_zoom = (zoom.clamp(1.0, 16.0) * 100.0).round() as u32,
                _ => return false,
            },
            _ => return false,
        }
        true
    }
}

#[cfg(test)]
#[path = "view_settings_tests.rs"]
mod tests;
