// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Drum pad controller synchronization (#1901) and MIDI pad follow (#1902): opt-in settings
//! that map the visible 4 by 4 pad bank to controller notes 36–51, and select the drum pad a
//! live MIDI note plays without retriggering it. Playback and preview never pass through the
//! live input tap, so neither moves the selection or the bank.

use suhina_engine::LiveEvent;

use super::*;

impl App {
    /// Publishes the active temporary sample replacement to the kit panel (#1900).
    pub(super) fn publish_sample_replacement(&self, ctx: &egui::Context) {
        let view = self.session().and_then(Session::sample_replacement).map(|r| detail_view::SampleReplacementView {
            track: r.track,
            kit: r.kit,
            pad: r.pad,
            token: r.token,
            path: r.path.map(|p| p.display().to_string()),
        });
        detail_view::set_sample_replacement_view(ctx, view);
    }

    /// Publishes the visible drum kit bank to the live MIDI input, releasing held mapped notes
    /// when the bank changes, the setting is off, no kit is visible or focus is lost.
    /// `current_pass_only` is the call after the views draw: it accepts only a kit panel painted
    /// in this pass, so hiding or collapsing the panel releases its held notes at once.
    pub(super) fn sync_pad_controller(&mut self, ctx: &egui::Context, current_pass_only: bool) {
        let live = self.projects.live_input();
        if ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::WindowFocused(false)))) {
            live.release_pad_notes();
        }
        let keys = if self.settings.pad_controller_sync {
            let pass = ctx.cumulative_pass_nr();
            crate::detail::detail_view::pad_bank_view(ctx)
                .filter(|view| if current_pass_only { view.pass == pass } else { view.pass + 1 >= pass })
                .filter(|view| {
                    self.session().is_some_and(|session| {
                        let project = session.project();
                        let path = project.channel_of_track(view.track).and_then(|channel| {
                            suhina_engine::model::walk_devices(&channel.devices)
                                .into_iter()
                                .find(|(_, d)| d.id == view.kit && d.id.is_some())
                                .map(|(path, _)| path)
                        });
                        path.and_then(|path| {
                            project.channel_of_track(view.track).and_then(|c| {
                                suhina_engine::model::device_at(&c.devices, &path)
                                    .and_then(|d| d.as_group().map(|g| g.drum_kit))
                            })
                        })
                        .unwrap_or(false)
                    })
                })
                .map(|view| view.keys)
        } else {
            None
        };
        live.set_pad_bank(keys);
    }

    /// Selects and reveals the pad a live MIDI note plays when Follow MIDI notes is on. The
    /// lowest matching pad wins when pads are layered, unassigned keys change nothing, and the
    /// grid scrolls to the bank holding the pad. Note-off, playback and preview never select.
    pub(super) fn follow_midi_pads(&mut self, ctx: &egui::Context) {
        if self.settings.pad_follow_midi {
            // A live note arrives on the MIDI thread without an egui event, so while follow is
            // on keep a frame coming to read it; an idle window would otherwise miss it.
            ctx.request_repaint_after(std::time::Duration::from_millis(30));
        }
        let events = self.projects.live_input().drain_observed();
        if !self.settings.pad_follow_midi || events.is_empty() {
            return;
        }
        let pass = ctx.cumulative_pass_nr();
        let devices_showing = self.detail_open && self.detail_showing == crate::detail::detail_view::Showing::Devices;
        let bank_view = devices_showing
            .then(|| crate::detail::detail_view::pad_bank_view(ctx).filter(|view| view.pass + 1 >= pass))
            .flatten();
        let target = (|| -> Option<(TrackId, Vec<usize>, usize, suhina_engine::model::DeviceId)> {
            let session = self.session()?;
            let project = session.project();
            let visible = bank_view.as_ref().and_then(|view| {
                let channel = project.channel_of_track(view.track)?;
                let (path, _) = suhina_engine::model::walk_devices(&channel.devices)
                    .into_iter()
                    .find(|(_, d)| d.id == view.kit && d.id.is_some())?;
                let device = suhina_engine::model::device_at(&channel.devices, &path)?;
                device.as_group()?.drum_kit.then_some((view.track, path, view.kit))
            });
            let kit = visible.or_else(|| {
                let track = self.selected_track()?;
                let channel = project.channel_of_track(track)?;
                suhina_engine::model::walk_devices(&channel.devices)
                    .into_iter()
                    .find(|(_, d)| d.as_group().is_some_and(|g| g.drum_kit))
                    .map(|(path, d)| (track, path, d.id))
            });
            let (track, path, kit) = kit?;
            let channel = project.channel_of_track(track)?;
            let group = suhina_engine::model::device_at(&channel.devices, &path)?.as_group()?;
            let mut matched = None;
            for observed in events {
                // Port 0 is the computer keyboard and other in-app sends, not a MIDI input.
                if observed.source.port == 0 {
                    continue;
                }
                if !session.track_hears_live(track, observed.source) {
                    continue;
                }
                if let LiveEvent::NoteOn { key, velocity } = observed.event
                    && velocity > 0.0
                {
                    let key = observed.mapped.unwrap_or(key);
                    // Layered pads: the lowest index that plays the key and velocity is stable.
                    if let Some((index, _)) =
                        group.branches.iter().enumerate().find(|(_, branch)| branch.plays(key, velocity))
                    {
                        matched = Some(index);
                    }
                }
            }
            matched.map(|pad| (track, path, pad, kit))
        })();
        let Some((track, path, pad, kit)) = target else { return };
        let at = detail_view::DeviceAt(path.clone());
        if self.selected_track() != Some(track) {
            self.arrangement.select_one(track);
            self.view.selected = Some(track);
            self.view.selected_tracks = vec![track];
            self.run(&Action::new("track.select", json!({ "track": track.0 })));
        }
        if self.session().and_then(Session::selected_device_path).as_deref() != Some(path.as_slice()) {
            self.selected_device = Some((track, at.clone()));
            self.device_picks = vec![(track, at.clone())];
            self.run(&Action::new("device.select", json!({ "track": track.0, "device": at.value() })));
        }
        if !self.detail_open || self.detail_showing != crate::detail::detail_view::Showing::Devices {
            self.show_devices();
        }
        // Keep the current scroll when the pad is already visible, so following a note does
        // not change the visible bank and release the controller note that played it.
        let pad_visible =
            bank_view.as_ref().is_some_and(|view| view.track == track && view.kit == kit && view.pads.contains(&pad));
        crate::detail::detail_view::reveal_pad_bank(ctx, track, &at, pad, pad_visible);
        ctx.request_repaint();
    }
}
