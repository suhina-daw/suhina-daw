// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! What the views show of the person's own presets (docs/spec/presets.md): which preset each shown
//! device holds, worked out when something changed rather than every frame, and saving one.

use std::collections::HashMap;

use serde_json::Value;
use suhina_engine::model::{Project, TrackId};
use suhina_session::{HeldPreset, ProjectId, Session};

use super::App;
use crate::detail::detail_view::DeviceAt;
use crate::interaction::status::Status;
use crate::kit::widgets::Action;

#[derive(Default)]
pub(super) struct PresetViews {
    /// What the readings below were made of: the session's changes and the presets' own.
    of: Option<(ProjectId, (u64, u64), u64)>,
    held: HashMap<(TrackId, DeviceAt), Option<HeldPreset>>,
    /// The project with the preset being tried, as the devices are shown.
    pub(super) tried: Option<Project>,
    /// A name in use the header is to ask about: the device, the text typed and the preset's name.
    pub(super) ask: Option<(TrackId, DeviceAt, String, String)>,
}

impl PresetViews {
    /// Forgets what was read of another state of the project or the presets.
    pub(super) fn follow(&mut self, session: Option<(ProjectId, &Session)>, presets: u64) {
        let of = session.map(|(id, session)| (id, session.shown_changes(), presets));
        if self.of != of {
            self.of = of;
            self.held.clear();
            self.tried = session.and_then(|(_, session)| session.project_with_trial());
        }
    }

    pub(super) fn held(&mut self, session: &Session, track: TrackId, at: &DeviceAt) -> Option<HeldPreset> {
        let project = self.tried.as_ref().unwrap_or(session.project());
        self.held
            .entry((track, at.clone()))
            .or_insert_with(|| {
                let device = suhina_engine::model::device_at(&project.channel_of_track(track)?.devices, &at.0)?;
                session.held_preset_of(device)
            })
            .clone()
    }
}

impl App {
    /// Asks in the device's header when the name to save a preset under is in use. Whether it did.
    pub(super) fn ask_to_replace_preset(&mut self, action: &Action) -> bool {
        if action.params["replace"] == true {
            return false;
        }
        let asked = || {
            let track = TrackId(u32::try_from(action.params["track"].as_u64()?).ok()?);
            let at = DeviceAt::parse(&action.params["device"])?;
            let name = action.params["name"].as_str()?;
            let session = self.session()?;
            let device = suhina_engine::model::device_at(&session.project().channel_of_track(track)?.devices, &at.0)?;
            let taken = session.own_preset_called(device, name)?;
            Some((track, at, name.trim().to_owned(), taken))
        };
        let Some(ask) = asked() else { return false };
        self.status =
            Status::Hint(format!("You already have a preset called {}: replace it or type another name", ask.3));
        self.preset_views.ask = Some(ask);
        true
    }

    /// A saved preset is said in the status bar, where the library writes land.
    pub(super) fn preset_saved(&mut self, command: &str, result: &Value) {
        self.browser.refresh();
        let name = result["name"].as_str().unwrap_or_default();
        self.status = Status::Hint(match command {
            "device.updatePreset" => format!("Preset {name} updated with the device's sound"),
            _ if result["replaced"] == true => format!("Preset {name} replaced"),
            _ => format!("Preset {name} saved into the library's Presets folder"),
        });
    }
}
