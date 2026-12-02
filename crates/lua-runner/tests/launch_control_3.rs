// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The shipped Launch Control 3 script against a stand-in Suhina (`support/fake_suhina.lua`):
//! DAW mode on its ports, the mixer rows (pan, sends, volume) of a bank of eight tracks that
//! follows the selection, the device rows in banks of sixteen, the buttons' four meanings, and
//! Track and Page. The script under test is the shipped file itself.

mod support;

use support::Fake;

const SCRIPT: &str = include_str!("../../../packs/launch-control-3/script.lua");

/// The script with its ports open on a project of `tracks` tracks, track 1 selected with a
/// device of `dials` dials.
fn started(tracks: u32, dials: u32) -> Fake {
    let fake = Fake::new(SCRIPT);
    fake.run(&format!(
        r#"
        fake.ports("LC3 1 DAW Out")
        fake.state("project.launcher", fake.launcher({tracks}))
        fake.state("project.tracks", fake.tracks({tracks}))
        fake.state("project.selection", fake.selection(1, {dials}, "Utility"))
        fake.clear()
        "#
    ));
    fake
}

#[test]
fn opening_the_ports_enters_daw_mode_with_relative_encoders_and_the_mixer() {
    let fake = Fake::new(SCRIPT);
    fake.run(
        r#"
        fake.ports("LC3 1 DAW Out")
        assert(fake.sends[1].bytes == "\x9F\x0C\x7F", "DAW mode goes first")
        assert(fake.sent("\xB6\x45\x7F") and fake.sent("\xB6\x48\x7F"), "both rows relative")
        assert(fake.sent("\xB6\x1E\x01"), "DAW Mixer")
        local reset = fake.quit_reset
        assert(reset[#reset] == "\x9F\x0C\x00", "the quit reset leaves DAW mode last")
        "#,
    );
}

#[test]
fn the_lower_row_sets_volume_and_counts_its_own_clicks_while_the_session_trails() {
    let fake = started(3, 4);
    fake.run(
        r#"
        -- Encoder 9 (the lower row's first) is track 1's volume; 0 dB is position 60/66.
        fake.cc(15, 85, 64 + 3)
        local first = fake.last("track.setVolume")
        assert(first.params.tracks[1] == 1 and first.gesture == "launch-control-3 volume 1")
        assert(first.params.db > 0 and first.params.db < 2, tostring(first.params.db))
        -- No answer yet: the next click steps from the script's own value, not 0 dB again.
        fake.cc(15, 85, 64 + 3)
        local second = fake.last("track.setVolume")
        assert(second.params.db > first.params.db, "a trailing session must not lose a click")
        -- Down to silence.
        fake.cc(15, 85, 0)
        fake.cc(15, 85, 0)
        assert(fake.last("track.setVolume").params.db == "-inf")
        "#,
    );
}

#[test]
fn the_upper_row_pans_and_shift_page_down_takes_it_to_the_sends() {
    let fake = started(3, 4);
    fake.run(
        r#"
        fake.cc(15, 78, 64 - 32)
        local pan = fake.last("track.setPan")
        assert(pan.params.tracks[1] == 2 and pan.params.pan == -0.5, tostring(pan.params.pan))
        -- Shift + Page down: the sends, the first one.
        fake.cc(6, 63, 127)
        fake.cc(0, 107, 127)
        fake.cc(6, 63, 0)
        fake.cc(15, 77, 64 + 10)
        local s = fake.last("track.setSend")
        assert(s.params.track == 1 and s.params["return"] == 50, "send A of track 1")
        assert(type(s.params.level) == "number" or s.params.level == "-inf")
        -- Page down: the next send, which starts at -12 dB on every track.
        fake.cc(0, 107, 127)
        fake.cc(15, 77, 65)
        local b = fake.last("track.setSend")
        assert(b.params["return"] == 51 and b.params.level > -12 and b.params.level < -11, tostring(b.params.level))
        -- Shift + Page up: back to pan.
        fake.cc(6, 63, 127)
        fake.cc(0, 106, 127)
        fake.cc(6, 63, 0)
        fake.clear()
        fake.cc(15, 77, 65)
        assert(#fake.commands_of("track.setPan") == 1 and #fake.commands_of("track.setSend") == 0)
        "#,
    );
}

#[test]
fn function_cycles_the_buttons_through_solo_arm_mute_and_select() {
    let fake = started(3, 4);
    fake.run(
        r#"
        fake.cc(0, 38, 127)
        assert(fake.last("track.setSolo").params.solo == true)
        fake.cc(0, 66, 127)
        fake.cc(0, 38, 127)
        local arm = fake.last("track.setArm")
        assert(arm.params.track == 2 and arm.params.armed == true)
        fake.cc(0, 66, 127)
        fake.cc(0, 38, 127)
        assert(fake.last("track.setMute").params.mute == true)
        fake.cc(0, 66, 127)
        fake.cc(0, 39, 127)
        assert(fake.last("track.select").params.track == 3)
        -- Back to solo; a button past the last track does nothing.
        fake.cc(0, 66, 127)
        fake.clear()
        fake.cc(0, 44, 127)
        assert(#fake.commands == 0)
        "#,
    );
}

#[test]
fn the_buttons_light_their_meaning() {
    let fake = started(2, 4);
    fake.run(
        r#"
        -- Solo first: dim blue, bright once the track is soloed.
        local strips = fake.tracks(2)
        strips[1].solo = true
        fake.state("project.tracks", strips)
        local bright = suhina.midi.sysex("\x00\x20\x29\x02\x16\x01\x53\x25\x00\x28\x7F")
        assert(fake.sent(bright), "button 1 bright blue")
        -- Select: the selected track's button full, the other dim, the empty ones dark.
        fake.clear()
        fake.cc(0, 66, 127)
        fake.cc(0, 66, 127)
        fake.cc(0, 66, 127)
        assert(fake.sent(suhina.midi.sysex("\x00\x20\x29\x02\x16\x01\x53\x25\x7F\x7F\x7F")))
        assert(fake.sent(suhina.midi.sysex("\x00\x20\x29\x02\x16\x01\x53\x26\x13\x13\x13")))
        "#,
    );
}

#[test]
fn track_buttons_move_the_selection_and_the_bank_follows_it() {
    let fake = started(20, 4);
    fake.run(
        r#"
        fake.cc(0, 102, 127)
        assert(#fake.commands_of("track.selectNext") == 1)
        fake.cc(0, 103, 127)
        assert(#fake.commands_of("track.selectPrevious") == 1)
        -- Shift + Track right: eight tracks on.
        fake.cc(6, 63, 127)
        fake.cc(0, 102, 127)
        fake.cc(6, 63, 0)
        assert(fake.last("track.select").params.track == 9)
        -- Track 10 selected: the bank shows tracks 9-16, so button 2 is track 10.
        fake.state("project.selection", fake.selection(10, 4))
        fake.cc(0, 38, 127)
        assert(fake.last("track.setSolo").params.tracks[1] == 10)
        "#,
    );
}

#[test]
fn daw_control_turns_the_selected_devices_dials_in_banks_of_sixteen() {
    let fake = started(2, 20);
    fake.run(
        r#"
        fake.cc(6, 30, 2)
        fake.cc(15, 77 + 15, 64 + 127 // 10)
        local first = fake.last("device.setParam")
        assert(first.params.param == "p16" and first.params.track == 1 and first.params.device == 0)
        assert(first.params.normalized > 0.5, tostring(first.params.normalized))
        -- Page down: dials 17-20; encoder 5 is past the device's last.
        fake.cc(0, 107, 127)
        fake.cc(15, 77, 65)
        assert(fake.last("device.setParam").params.param == "p17")
        fake.clear()
        fake.cc(15, 81, 65)
        assert(#fake.commands == 0)
        -- Shift + Page: the next and previous device.
        fake.cc(6, 63, 127)
        fake.cc(0, 107, 127)
        fake.cc(0, 106, 127)
        fake.cc(6, 63, 0)
        assert(#fake.commands_of("device.selectNext") == 1 and #fake.commands_of("device.selectPrevious") == 1)
        -- Another device starts at its first bank.
        fake.state("project.selection", fake.selection(2, 20, "Other"))
        fake.cc(15, 77, 65)
        assert(fake.last("device.setParam").params.param == "p1")
        "#,
    );
}

#[test]
fn a_custom_mode_leaves_the_encoders_alone_and_a_turn_shows_its_value() {
    let fake = started(2, 4);
    fake.run(
        r#"
        fake.cc(15, 85, 65)
        -- The pop-up of encoder 9 (address 21) names the control.
        assert(fake.sent(suhina.midi.sysex("\x00\x20\x29\x02\x16\x06\x15\x01Volume")))
        fake.cc(6, 30, 6)
        fake.clear()
        fake.cc(15, 85, 65)
        assert(#fake.commands == 0)
        "#,
    );
}
