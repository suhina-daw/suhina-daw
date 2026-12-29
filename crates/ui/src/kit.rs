// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The building blocks every view draws with: the theme, widgets, meters, motion, the logo, a
//! floating list picked from with the keyboard, the system the window looks like, the scroll bar
//! of a self-drawn list and waveforms. Nothing here knows about a view.

pub mod artwork;
pub mod artwork_png;
pub mod controls;
pub mod dialog;
pub mod divider;
pub mod element;
pub mod floating;
pub mod floating_list;
pub mod frame_trace;
pub mod gradient;
pub mod liquid;
pub mod logo;
pub mod menu;
pub mod meter;
pub mod mixer_controls;
pub mod motion;
pub mod native_css;
pub mod own_window;
pub(crate) mod panel;
pub mod platform;
pub mod scroll;
pub mod selection;
pub mod session_geometry;
pub mod skin;
pub mod strands;
pub mod style_class;
pub mod surface;
pub mod table;
pub mod theme;
pub mod theme_css;
pub mod theme_vars;
pub mod time_axis;
pub mod waveform;
pub mod widgets;
