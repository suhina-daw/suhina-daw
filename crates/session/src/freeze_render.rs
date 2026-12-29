// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Frozen tracks in an offline render (`docs/spec/track-freeze.md` › Exports): the export and the
//! renders of the CLI and the MCP server play a frozen track's file in place of its clips and
//! devices when there is one for what they render, and start none of its plug-ins.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use suhina_device_api::Role;
use suhina_engine::{AudioPool, FrozenTracks};
use suhina_model::{DeviceKind, Project, TrackId, walk_devices};

use crate::freeze_cache::{self, Source, Stamp};
use crate::{OfflinePlugins, PluginEnv, Session};

/// Where a render finds the sounds of frozen tracks: taken off the session
/// ([`Session::frozen_files`]), so a worker thread can read the files. The default finds none, and
/// every track plays live.
#[derive(Debug, Clone, Default)]
pub struct FrozenFiles {
    /// The sounds in memory, and whether they were rendered with the implicit tones.
    playing: FrozenTracks,
    tones: bool,
    settings: Option<PathBuf>,
    /// The stamps of the files the frozen tracks read, by the name the project gives them.
    audio: HashMap<String, Stamp>,
    devices: HashMap<String, Stamp>,
}

impl FrozenFiles {
    /// The sounds a render of `project` at `sample_rate` plays, and its plug-ins, but for those of
    /// the tracks that play from their files. `tones`: a track with no instrument plays tones.
    /// Reads files and waits for the plug-ins to start.
    pub fn start(
        &self,
        project: &Project,
        audio: &AudioPool,
        env: Option<&PluginEnv>,
        sample_rate: u32,
        tones: bool,
    ) -> (FrozenTracks, OfflinePlugins) {
        let frozen = self.sounds(project, env, sample_rate, tones);
        let replaced = frozen.replaced(project, sample_rate);
        let plugins = env.map_or_else(OfflinePlugins::none, |env| {
            crate::rack::start_offline_without(project, audio, env, sample_rate, &replaced)
        });
        (frozen, plugins)
    }

    fn sounds(&self, project: &Project, env: Option<&PluginEnv>, sample_rate: u32, tones: bool) -> FrozenTracks {
        let mut sounds = FrozenTracks::default();
        for track in project.tracks.iter().filter(|t| t.frozen).map(|t| t.id) {
            // The setting changes nothing where every track with notes has an instrument, and the
            // file may have been rendered with the other one.
            let either = !hears_tones(&suhina_engine::freeze_project(project, track), env);
            let in_memory = (either || self.tones == tones)
                .then(|| self.playing.current(project, track))
                .flatten()
                .filter(|audio| audio.sample_rate() == sample_rate)
                .map(Arc::clone);
            let found = in_memory.or_else(|| {
                let settings = self.settings.as_deref()?;
                let wanted = [Some(tones), either.then_some(!tones)];
                wanted.into_iter().flatten().find_map(|tones| {
                    let key = freeze_cache::key(project, track, sample_rate, tones, &|source| self.stamp(source));
                    // One that cannot be read plays live, as one that is missing.
                    freeze_cache::load(settings, &key, sample_rate, &|| false).ok().flatten().map(Arc::new)
                })
            });
            if let Some(audio) = found {
                sounds.insert(project, track, audio);
            }
        }
        sounds
    }

    fn stamp(&self, source: Source<'_>) -> Stamp {
        let stamps = if matches!(source, Source::Device(_)) { &self.devices } else { &self.audio };
        stamps.get(source.name()).copied().flatten()
    }
}

/// Whether a track of `rendered` plays notes and may have no instrument, so that the setting for
/// the implicit tones changes what is heard.
fn hears_tones(rendered: &Project, env: Option<&PluginEnv>) -> bool {
    let instrument = |track: TrackId| {
        let Some(channel) = rendered.channel_of_track(track) else { return false };
        walk_devices(&channel.devices).iter().any(|(_, device)| {
            device.enabled
                && match &device.kind {
                    DeviceKind::Builtin(id) => {
                        suhina_device_registry::info(id.as_str()).is_some_and(|info| info.role == Role::Instrument)
                    }
                    _ => {
                        device.instrument
                            || env
                                .and_then(|env| crate::plugins::device_plugin(&env.catalog, device))
                                .is_some_and(|(found, _)| crate::is_instrument(found.plugin))
                    }
                }
        })
    };
    rendered.tracks.iter().any(|t| t.content.notes && !instrument(t.id))
}

impl Session {
    /// The settings folder the cache of frozen tracks is in, for the exports of a session that
    /// plays nothing ([`Session::sync_freezes`] is given it as well).
    pub fn set_freeze_folder(&mut self, settings: &Path) {
        if self.freezes.folder.as_deref() != Some(settings) {
            self.freezes.folder = Some(settings.to_path_buf());
        }
    }

    /// What a render off this session finds the frozen tracks' sounds with. Reads the size and the
    /// time of the files they play, and nothing when no track is frozen.
    pub fn frozen_files(&mut self) -> FrozenFiles {
        let frozen: Vec<TrackId> = self.project.tracks.iter().filter(|t| t.frozen).map(|t| t.id).collect();
        if frozen.is_empty() {
            return FrozenFiles::default();
        }
        self.sync_device_files();
        let mut files = FrozenFiles {
            playing: self.freezes.playing().clone(),
            tones: self.live.implicit_tones,
            settings: self.freezes.folder.clone(),
            ..FrozenFiles::default()
        };
        let mut stamps = self.freezes.take_stamps();
        for track in frozen {
            let rendered = suhina_engine::freeze_project(&self.project, track);
            for source in freeze_cache::sources(&rendered) {
                let stamp = self.freeze_stamp(source, &mut stamps);
                let of = if matches!(source, Source::Device(_)) { &mut files.devices } else { &mut files.audio };
                of.insert(source.name().to_owned(), stamp);
            }
        }
        self.freezes.put_stamps(stamps);
        files
    }
}

impl FrozenFiles {
    /// A queued project has no live player. Look up frozen renders only from the files
    /// verified against the snapshot, using the same dependency stamps as a live export.
    pub(crate) fn for_queue(project: &Project, origins: &HashMap<String, PathBuf>, settings: Option<&Path>) -> Self {
        let mut files = Self { settings: settings.map(Path::to_path_buf), ..Self::default() };
        if project.tracks.iter().any(|t| t.frozen) {
            for source in freeze_cache::sources(project) {
                let stamp = origins.get(source.name()).and_then(|path| freeze_cache::stamp_of(path));
                let map = if matches!(source, Source::Device(_)) { &mut files.devices } else { &mut files.audio };
                map.insert(source.name().to_owned(), stamp);
            }
        }
        files
    }
}
