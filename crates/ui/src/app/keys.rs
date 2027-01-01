// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Keyboard shortcuts and launch keys: what a key does in the window.

use super::*;

impl App {
    /// Keys mapped to slots, scenes and stop buttons, and the keys of the mapping mode, before
    /// the shortcuts see them: only while the Launcher view is shown and nothing else has the
    /// keyboard (`docs/spec/ui-session-view.md` › Launch keys). A key held when that ends, or
    /// when the window loses focus, is released.
    pub(super) fn launch_keys(&mut self, ui: &Ui, actions: &mut Vec<Action>) {
        let dialog = self.project_dialog.is_some()
            || self.save_prompt.is_some()
            || self.export_dialog.is_some()
            || self.unsaved_prompt.is_some()
            || self.ara_prompt.is_some()
            || self.group_removal.is_some()
            || self.unfreeze.is_some()
            || self.missing.open
            || !self.agent_asks.is_empty()
            || self.plugin_configure.is_some();
        let session_view = self.shown == View::Session && !self.sample_map.view.large;
        // A clicked slot or button keeps the focus; only a text field takes the keys away.
        let focused = session_view
            && !dialog
            && !(self.settings_open && !self.page.window)
            && !ui.ctx().text_edit_focused()
            && !self.color_window_owns_keyboard(ui.ctx());
        let lost = ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::WindowFocused(false))));
        let Some(project) = self.projects.active().and_then(|id| self.projects.get(id)).map(Session::project) else {
            return;
        };
        let keys = &mut self.view.launch_keys;
        if !focused || lost {
            keys.release_all(project, actions);
        }
        if !session_view && keys.mode.on {
            keys.toggle_mode();
        }
        if !focused {
            return;
        }
        let events = ui.input(|i| crate::session::launch_keys::key_events(&i.events));
        let mut taken = Vec::new();
        for (index, event) in events {
            if keys.handle(project, &event, actions) == crate::session::launch_keys::Outcome::Taken {
                taken.push(index);
            }
        }
        if !taken.is_empty() {
            ui.input_mut(|i| {
                let mut index = 0;
                i.events.retain(|_| {
                    let keep = !taken.contains(&index);
                    index += 1;
                    keep
                });
            });
        }
    }

    /// MIDI notes mapped to slots, scenes and stop buttons (`docs/spec/clip-launching.md` ›
    /// Launching from keys and notes): tells the live input which notes the active project maps,
    /// every note while the mapping mode is on, and runs the presses and releases it took since
    /// the last frame. Unlike mapped keys, pads launch in any view and without the keyboard.
    ///
    /// Each command runs here, at once, not with the frame's other actions: those wait behind
    /// a dialog and are dropped with it, and the active project can change before they run. A
    /// release must reach the project its press ran in.
    pub(super) fn launch_notes(&mut self, ctx: &egui::Context) {
        let live = self.projects.live_input();
        if !self.launch_notes_wake {
            // A note arrives on the MIDI driver's thread without an egui event: it asks for
            // the frame that runs it, so a launch does not wait for an idle window to repaint.
            let ctx = ctx.clone();
            live.set_mapped_waker(Some(std::sync::Arc::new(move || ctx.request_repaint())));
            self.launch_notes_wake = true;
        }
        let Some(active) = self.projects.active() else {
            live.set_mapped_notes(Default::default(), false);
            return;
        };
        let keys = &self.view.launch_keys;
        let Some(session) = self.projects.get_mut(active) else { return };
        live.set_mapped_notes(crate::session::launch_keys::mapped_notes(session.project()), keys.mode.on);
        let mut run = Vec::new();
        for note in live.drain_mapped() {
            match keys.learn_note(note) {
                Some(learned) => run.extend(learned),
                None => run.extend(session.mapped_note(note).map(|(id, params)| Action::new(id, params))),
            }
        }
        for action in &run {
            self.run(action);
        }
    }

    /// Turns the mapping mode on (showing the Launcher view) or off.
    pub(super) fn toggle_mapping_mode(&mut self) {
        let keys = &mut self.view.launch_keys;
        keys.toggle_mode();
        if keys.mode.on {
            self.shown = View::Session;
            self.close_large_map();
            self.status = Status::Hint(
                "Mapping: click a slot, a scene or a stop button, then press a key or a pad. Delete removes, Escape leaves"
                    .into(),
            );
        } else {
            self.status = Status::Hint("Mapping off".into());
        }
    }

    /// Whether a dialog is open that the keymap's actions wait for: their keys, in either
    /// window, and the menu bar's items do nothing meanwhile.
    pub(super) fn dialog_holds_actions(&self) -> bool {
        self.project_dialog.is_some()
            || self.save_prompt.is_some()
            || self.export_dialog.is_some()
            || self.unsaved_prompt.is_some()
            || self.ara_prompt.is_some()
            || self.group_removal.is_some()
            || self.unfreeze.is_some()
            || self.folder_drop.is_some()
            || self.folder_move.is_some()
            || self.open_prompt.is_some()
            || self.zip_prompt.is_some()
            || self.name_clash.is_some()
            || self.missing.open
            || self.audio_reset_shown
            || self.about_open
            || self.theme_import.is_some()
            || self.source_editor.is_some()
            || !self.agent_asks.is_empty()
            || self.updates.open
    }

    /// Whether a dialog or overlay owns Escape ahead of Map mode: everything that holds the
    /// keymap's actions, plus the non-blocking loading, audio-preparation and recovery dialogs
    /// that leave shortcuts working meanwhile.
    pub(super) fn dialog_owns_escape(&self) -> bool {
        let preparing = self.session().is_some_and(Session::audio_preparing);
        let loading = self.session().is_some_and(|session| !session.rack().progress().loading.is_empty());
        self.dialog_holds_actions()
            || self.recovery_open.is_some()
            || !self.recovery.is_empty()
            || plugin_dialogs_own_escape(preparing, self.audio_preparation_hidden, self.plugin_dialog_hidden, loading)
    }

    /// Whether Escape belongs to an open dialog or overlay rather than Map mode, a panel or a
    /// shortcut.
    pub(super) fn escape_modal_open(&self, ctx: &egui::Context) -> bool {
        self.dialog_owns_escape()
            || self.audio_reset_shown
            || self.open_prompt.is_some()
            || self.zip_prompt.is_some()
            || self.settings_open
            || self.sample_map.view.large
            || crate::detail::detail_view::configured(ctx).is_some()
    }

    /// Whether a drag under way owns Escape ahead of Map mode and double-Escape focus mode.
    pub(super) fn drag_owns_escape(&self) -> bool {
        self.arrangement.gesture_under_way()
            || self.browser.drag.is_some()
            || self.browser.drag_tag.is_some()
            || self.device_carry.is_some()
            || self.carry.is_some()
            || self.map_window.drag.is_some()
    }

    /// Runs the actions whose keys were pressed (the keymap), unless a text field has the
    /// keyboard or Settings is waiting for a key to bind.
    pub(super) fn shortcuts(&mut self, ui: &Ui, actions: &mut Vec<Action>) {
        crate::detail::lfo_modulation::set_project(ui.ctx(), self.projects.active().map(|project| project.0));
        crate::detail::lfo_modulation::validate_armed(ui.ctx(), self.session().map(|session| session.project()));
        // A drag in the Arrangement let go of while the Launcher view is shown ends then (#1158).
        // Escape lets go of a drag under way in the Arrangement, doing nothing its release would
        // have done. That press is the drag's alone: it does not count toward Escape twice
        // or run another key's action. A value control holding the keys still sees it, and lets
        // them go.
        if self.shown != View::Arrangement {
            self.arrangement.settle_gesture(ui.input(|i| i.pointer.any_down()));
        }
        if ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::WindowFocused(false)))) {
            self.arrangement.lose_focus();
        }
        // A browser drag owns Escape before any focused field or the map do: cancelling the drag
        // never clears the search text or closes the map instead.
        if (self.browser.drag.is_some() || self.map_window.drag.is_some())
            && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            self.clear_browser_drag(ui);
        }
        let drag_owns_escape = self.drag_owns_escape();
        if self.arrangement.gesture_under_way() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.arrangement.cancel_gesture();
            // The widget's own drag ends too: a value control gives the pointer back, and a clip
            // held is carried nowhere.
            ui.ctx().stop_dragging();
            if !widgets::value_active(ui.ctx()) {
                ui.input_mut(|i| {
                    i.events.retain(|e| !matches!(e, egui::Event::Key { key: egui::Key::Escape, pressed: true, .. }))
                });
            }
        }
        // A focused control of the expanded device editor keeps its own keys and the shortcuts
        // stay off, but the computer keyboard's letters, which no editor control uses, still play.
        if crate::detail::device_canvas::owns_keyboard(ui.ctx())
            && !ui.ctx().text_edit_focused()
            && !self.dialog_holds_actions()
            && !widgets::value_active(ui.ctx())
        {
            self.typing_keys(ui);
        }
        let menu_open = egui::Popup::is_any_open(ui.ctx());
        // A prompt waiting on a stored edit (the ARA one) included: a key that changed the
        // project meanwhile would leave that edit naming what is gone.
        if ui.ctx().egui_wants_keyboard_input()
            || self.color_window_owns_keyboard(ui.ctx())
            || self.plugin_configure.is_some()
            || self.dialog_holds_actions()
            || (self.settings_open && self.page.capture.is_some())
            || widgets::value_active(ui.ctx())
        {
            // The Configure dialog, and a menu with an entry highlighted, leave the computer
            // keyboard's held notes no release event to read; end them here instead of letting them
            // sound on. The expanded device editor's keys were read above.
            if self.plugin_configure.is_some() || (menu_open && !crate::detail::device_canvas::owns_keyboard(ui.ctx()))
            {
                self.release_typing_keys();
            }
            return;
        }
        // With the computer keyboard on, its keys play notes and run no shortcut (#944).
        self.typing_keys(ui);
        // A row of the browser pressed last: the arrows move through its list.
        // An open menu has the arrows: egui moves its highlight with them, so neither the browser's
        // list nor the selection behind the menu follows.
        if self.browser_part > 0.001 && !menu_open {
            crate::browser::browser_view::list_keys(ui, &mut self.browser);
        }
        // The piano roll's right-click menu holds the keys while it is open: Escape closes it,
        // and only it (the piano roll's own Escape would clear the selection and leave the menu
        // open), and no shortcut acts behind it.
        if self.piano_roll.menu_open() {
            if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
                self.piano_roll.close_menu(ui.ctx());
            }
            return;
        }
        // Escape cancels an armed Map mode before the piano roll's Escape or the focus-mode
        // double-Escape sees it. A drag under way or a dialog owns the key first.
        if !drag_owns_escape && !self.escape_modal_open(ui.ctx()) {
            crate::detail::lfo_modulation::handle_escape(ui.ctx());
        }
        // Escape twice in a row (the focus mode, › Pulled to the top), seen before the piano
        // roll's Escape takes the key.
        self.escape_twice = !drag_owns_escape && self.double_escape(ui);
        // The piano roll's own keys only while it has the keyboard; the selected slot's keys
        // only while it does not, as the two share keys.
        let notes = self.piano_roll.focused || self.audio_editor_has_keyboard();
        let pressed = ui.input_mut(|i| {
            let menus_own = if menu_open { take_arrows(i) } else { Vec::new() };
            let pressed = self.keymap.pressed(i, |id| {
                if notes {
                    !crate::settings::keymap::not_in_piano_roll(id)
                } else {
                    !crate::settings::keymap::piano_roll_only(id)
                }
            });
            i.events.extend(menus_own);
            pressed
        });
        // The window reports Ctrl+V only while the system clipboard holds text
        // (`keymap::clipboard_keys`): the copy and cut commands that ran put a line there
        // (`App::run`, `clipboard_line`), so a key that copied nothing (the audio editor holding
        // the keys, nothing selected, a command refused) leaves the clipboard as it was.
        for action in pressed {
            self.do_action(&action, actions);
        }
    }
}

/// Takes the arrow keys without a modifier out of the frame's events, for the menu that has them.
fn take_arrows(input: &mut egui::InputState) -> Vec<egui::Event> {
    use egui::Key::{ArrowDown, ArrowLeft, ArrowRight, ArrowUp};
    let (arrows, others) = std::mem::take(&mut input.events).into_iter().partition(|event| {
        matches!(event, egui::Event::Key { key: ArrowUp | ArrowDown | ArrowLeft | ArrowRight, modifiers, .. }
            if modifiers.is_none())
    });
    input.events = others;
    arrows
}

/// Whether the non-blocking plug-in loading or audio-preparation dialog is showing. While audio
/// is preparing the loading dialog is not drawn, even if plug-ins are still loading behind it.
pub(super) fn plugin_dialogs_own_escape(
    preparing: bool,
    audio_hidden: bool,
    plugin_hidden: bool,
    loading: bool,
) -> bool {
    if preparing { !audio_hidden } else { !plugin_hidden && loading }
}

/// The shortcuts pressed in plug-in editor windows (`shortcut_key`), put in this frame's input
/// as the keys they are, so the key map runs them as if they had been pressed in the window: the
/// window never sees a key pressed in another process's window. A key the key map has no name
/// for is passed over.
pub(super) fn editor_shortcuts(ctx: &egui::Context, presses: Vec<suhina_plugins::protocol::ShortcutPress>) {
    let events: Vec<egui::Event> = presses
        .into_iter()
        .filter_map(|press| {
            let key = egui::Key::from_name(&press.key)?;
            let modifiers = egui::Modifiers {
                alt: press.alt,
                ctrl: press.ctrl,
                shift: press.shift,
                mac_cmd: false,
                command: press.ctrl,
            };
            Some(egui::Event::Key { key, physical_key: None, pressed: true, repeat: press.repeat, modifiers })
        })
        .collect();
    if !events.is_empty() {
        ctx.input_mut(|i| i.events.extend(events));
    }
}

/// Keys are the shortcuts' (Tab switches the view, the arrows move the selection): egui's own
/// keyboard focus, which Tab and the arrows move from widget to widget, is kept to text fields.
/// A button that held it would also make every shortcut wait, as if the user were typing.
/// A control a screen reader focuses keeps it for the frame it asked in, so that the frame can
/// scroll it into view (egui 0.37 hands that focus over before the frame, not as the control is
/// drawn).
/// An open menu is the other exception: its highlighted entry is the focus, and the arrow keys move
/// it from entry to entry. Tab stays the shortcuts'.
pub(super) fn keys_for_shortcuts(ctx: &egui::Context) {
    let focused = ctx.memory(|m| m.focused());
    let menu_open = egui::Popup::is_any_open(ctx);
    let highlighted = menu_open
        && focused
            .and_then(|id| ctx.read_response(id))
            .is_some_and(|entry| entry.layer_id.order == egui::Order::Foreground);
    let arrows = menu_open && !ctx.input(|i| i.key_pressed(egui::Key::Tab));
    let typing = focused.is_some_and(|id| egui::text_edit::TextEditState::load(ctx, id).is_some());
    let asked =
        focused.is_some_and(|id| ctx.input(|i| i.has_accesskit_action_request(id, egui::accesskit::Action::Focus)));
    if !typing && !asked {
        ctx.memory_mut(|m| {
            if !arrows {
                m.move_focus(egui::FocusDirection::None);
            }
            if let Some(id) = focused.filter(|_| !highlighted) {
                m.surrender_focus(id);
            }
        });
    }
}
