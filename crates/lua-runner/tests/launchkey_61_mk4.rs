// Copyright (C) 2026 The Suhina contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! The shipped Launchkey 61 MK4 script against a stand-in Suhina (`support_launchkey`): DAW
//! mode on its ports, the 2x8 clip pads and their pages, the faders and their buttons, the
//! track bank, the encoder modes, the transport and workflow buttons, and the reset on quit.
//! The script under test is the shipped file itself.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // a test harness

mod support_launchkey;

use support_launchkey::Fake;

const SCRIPT: &str = include_str!("../../../packs/launchkey-61-mk4/script.lua");

/// The script with its DAW ports open on a project of `tracks` tracks and `scenes` scenes,
/// track 1 selected with a device of `dials` dials, and the transport stopped at 120 BPM.
fn started(tracks: u32, scenes: u32, dials: u32) -> Fake {
    let fake = Fake::new(SCRIPT);
    fake.run(&format!(
        r##"
        fake.ports("Launchkey MK4 61 DAW In", "Launchkey MK4 61 DAW Out")
        fake.state("project.launcher", fake.launcher({tracks}, {scenes}))
        fake.state("project.tracks", fake.tracks({tracks}))
        fake.state("project.selection", fake.selection(1, {dials}, "Utility"))
        fake.state("launcher.state", fake.playback(false, 120, false))
        fake.state("record.state", fake.recording(false))
        fake.state("project.info", fake.info(false, true, false))
        fake.reads["launcher.state"] = fake.playback(false, 120, false)
        fake.clear()
        "##
    ));
    fake
}

#[test]
fn opening_the_ports_enters_daw_mode_sets_the_modes_and_builds_a_bounded_reset() {
    let fake = Fake::new(SCRIPT);
    fake.run(
        r##"
        fake.ports("Launchkey MK4 61 DAW In", "Launchkey MK4 61 DAW Out")
        assert(fake.sends[1].bytes == "\x9F\x0C\x7F", "DAW mode goes first")
        assert(fake.sent("\xB6\x1D\x02"), "the pads take the DAW layout")
        assert(fake.sent("\xB6\x1E\x02"), "the encoders take Plugin")
        assert(fake.sent("\xB6\x1F\x01"), "the faders take Volume")
        assert(fake.sent("\xB6\x54\x01"), "the Drum pads take the DAW layout")
        local header = "\x00\x20\x29\x02\x14"
        assert(fake.sent(suhina.midi.sysex(header .. "\x04\x20\x61")), "the stationary screen is a name and value")
        assert(fake.sent(suhina.midi.sysex(header .. "\x04\x21\x61")), "the pop-up screen is a name and value")
        assert(fake.sent(suhina.midi.sysex(header .. "\x04\x15\x62")), "the first encoder screen is three lines")
        assert(fake.sent(suhina.midi.sysex(header .. "\x04\x1C\x62")), "the last encoder screen is three lines")
        assert(fake.sent(suhina.midi.sysex(header .. "\x04\x05\x01")), "the first fader's own display is off")
        assert(fake.sent(suhina.midi.sysex(header .. "\x04\x0D\x01")), "the ninth fader's own display is off")
        assert(fake.sent(suhina.midi.sysex(header .. "\x06\x22\x00" .. "Clip")), "the DAW pad-mode name is Clip")
        assert(fake.sent(suhina.midi.sysex(header .. "\x06\x23\x00" .. "Drum")), "the Drum pad-mode name")
        assert(#fake.commands == 0, "nothing commands the session while the ports open")
        local reset = fake.quit_reset
        assert(reset[#reset] == "\x9F\x0C\x00", "the quit reset leaves DAW mode last")
        assert(#reset <= 4096, "the reset stays under the message cap")
        local bytes = 0
        for _, message in ipairs(reset) do
            bytes = bytes + #message
        end
        assert(bytes <= 65536, "the reset stays under the byte cap")
        local pad_off, brightness_off = false, false
        for _, message in ipairs(reset) do
            if message == "\x90\x60\x00" then pad_off = true end
            if message == "\xB3\x60\x00" then brightness_off = true end
        end
        assert(pad_off and brightness_off, "the reset clears the pads and the button brightness")
        "##,
    );
}

#[test]
fn a_pad_launches_its_clip_lights_while_it_plays_and_stops_on_a_second_press() {
    let fake = started(4, 4, 8);
    fake.run(
        r##"
        local grid = fake.launcher(4, 4)
        fake.clip(grid, 1, 0, "#00ff00")
        fake.state("project.launcher", grid)
        fake.clear()
        fake.note(0, 96, 127)
        local launch = fake.last("clip.launch")
        assert(launch.params.track == 1 and launch.params.scene == 0, "the upper-left pad launches the upper-left slot")
        fake.state("launcher.state", fake.playback(true, 120, false, { [1] = { scene = 0 } }))
        assert(fake.sent_note(2, 96) == 21, "a playing pad pulses green")
        fake.clear()
        fake.note(0, 96, 127)
        assert(fake.last("track.stop").params.track == 1, "a second press stops the track")
        "##,
    );
}

#[test]
fn another_pad_mode_clears_the_pads_and_takes_no_presses() {
    let fake = started(4, 4, 8);
    fake.run(
        r##"
        local grid = fake.launcher(4, 4)
        fake.clip(grid, 1, 0, "#00ff00")
        fake.state("project.launcher", grid)
        fake.state("launcher.state", fake.playback(true, 120, false, { [1] = { scene = 0 } }))
        assert(fake.sent_note(2, 96) == 21, "the DAW pad is pulsing")
        fake.clear()
        fake.cc(6, 29, 15) -- the device's DAW Drum layout
        assert(fake.sent_note(2, 96) == 0, "the launcher pad is cleared on its pulsing channel")
        fake.note(0, 96, 127)
        assert(#fake.commands == 0, "another layout's pads are the device's")
        "##,
    );
}

#[test]
fn a_replug_clears_a_pulsing_pad_before_the_window_draws_it_again() {
    let fake = started(4, 4, 8);
    fake.run(
        r##"
        local grid = fake.launcher(4, 4)
        fake.clip(grid, 1, 0, "#00ff00")
        fake.state("project.launcher", grid)
        fake.state("launcher.state", fake.playback(true, 120, false, { [1] = { scene = 0 } }))
        assert(fake.sent_note(2, 96) == 21)
        fake.clear()
        fake.ports("Launchkey MK4 61 DAW In", "Launchkey MK4 61 DAW Out")
        assert(fake.sent("\x92\x60\x00"), "the old pulsing light goes")
        "##,
    );
}

#[test]
fn clip_pads_take_the_tracks_exact_rgb_colors() {
    let fake = started(4, 2, 8);
    fake.run(
        r##"
        local grid = fake.launcher(4, 2)
        fake.clip(grid, 1, 0, "#FF9A3C")
        fake.clip(grid, 2, 0, "#F2D541")
        fake.clip(grid, 3, 0, "#4FC3F7")
        fake.clip(grid, 4, 0, "#B38BFF")
        fake.state("project.launcher", grid)
        local function rgb_pad(note, r, g, b)
            return suhina.midi.sysex(string.char(0x00, 0x20, 0x29, 0x02, 0x14, 0x01, 0x43, note, r, g, b))
        end
        assert(fake.sent(rgb_pad(0x60, 127, 77, 30)), "the drum pad takes its orange")
        assert(fake.sent(rgb_pad(0x61, 121, 106, 32)), "the bass pad takes its yellow")
        assert(fake.sent(rgb_pad(0x62, 39, 97, 123)), "the keys pad takes its blue")
        assert(fake.sent(rgb_pad(0x63, 89, 69, 127)), "the lead pad takes its purple")
        "##,
    );
}

#[test]
fn the_screen_shows_the_selected_tracks_name_and_level() {
    let fake = started(4, 2, 8);
    fake.run(
        r##"
        local header = "\x00\x20\x29\x02\x14"
        local function sysex(data) return suhina.midi.sysex(data) end
        fake.state("project.selection", fake.selection(2, 8, "Utility"))
        assert(fake.sent(sysex(header .. "\x06\x20\x00Track 2")), "the name on the stationary screen")
        assert(fake.sent(sysex(header .. "\x06\x20\x01Vol 0.0 dB")), "the level on the stationary screen")
        assert(fake.sent(sysex(header .. "\x04\x21\x7F")), "the pop-up on a selection")
        local strips = fake.tracks(4)
        strips[2].mute = true
        fake.state("project.tracks", strips)
        assert(fake.sent(sysex(header .. "\x06\x20\x01M Vol 0.0 dB")), "mute on the level line")
        fake.state("project.selection", { track = suhina.null, track_name = "Main", device = suhina.null })
        assert(fake.sent(sysex(header .. "\x06\x20\x00Main")), "the main name")
        assert(fake.sent(sysex(header .. "\x06\x20\x01Main output")), "the main line")
        fake.state("project.selection", fake.selection(1, 8, "Utility"))
        fake.clear()
        local same = fake.selection(1, 8, "Utility")
        same.device.params[1].value = 0.75
        fake.state("project.selection", same)
        assert(not fake.sent(sysex(header .. "\x04\x21\x7F")), "a parameter change does not pop the track screen")
        fake.state("project.selection", fake.selection(2, 8, "Utility"))
        assert(fake.sent(sysex(header .. "\x04\x21\x7F")), "a track change pops it")
        "##,
    );
}

#[test]
fn encoder_screens_show_the_track_parameter_and_value() {
    let fake = started(4, 2, 8);
    fake.run(
        r##"
        local header = "\x00\x20\x29\x02\x14"
        local function sysex(data) return suhina.midi.sysex(data) end
        local strips = fake.tracks(4)
        strips[#strips + 1] = fake.return_track(50, "A-Reverb")
        strips[#strips + 1] = fake.return_track(51, "B-Delay")
        fake.state("project.tracks", strips)
        local selection = fake.selection(2, 8, "EQ")
        selection.device.params[1].name = "Frequency"
        selection.device.params[1].unit = "Hz"
        selection.device.params[1].value = 1000
        fake.state("project.selection", selection)
        assert(fake.sent(sysex(header .. "\x06\x15\x00Track 2")), "the track name")
        assert(fake.sent(sysex(header .. "\x06\x15\x01Freq")), "the short parameter name")
        assert(fake.sent(sysex(header .. "\x06\x15\x02" .. "1.0 kHz")), "the value")
        fake.cc(6, 30, 1)
        assert(fake.sent(sysex(header .. "\x06\x15\x00Track 1")), "Mixer's track name")
        assert(fake.sent(sysex(header .. "\x06\x15\x01Volume")), "Mixer's parameter")
        assert(fake.sent(sysex(header .. "\x06\x15\x02" .. "0.0 dB")), "Mixer's value")
        fake.cc(6, 30, 4)
        assert(fake.sent(sysex(header .. "\x06\x21\x01Sends")), "the screen names the Sends mode")
        assert(fake.sent(sysex(header .. "\x06\x15\x01A-Reverb")), "Sends' return name")
        assert(fake.sent(sysex(header .. "\x06\x15\x02" .. "-12.0 dB")), "Sends' level")
        fake.cc(6, 30, 5)
        assert(fake.sent(sysex(header .. "\x06\x1C\x00Transport")), "Transport's title")
        assert(fake.sent(sysex(header .. "\x06\x1C\x01Tempo")), "Transport's parameter")
        assert(fake.sent(sysex(header .. "\x06\x1C\x02" .. "120.0 BPM")), "Transport's value")
        "##,
    );
}

#[test]
fn the_pad_bank_moves_the_window_and_scene_launch_takes_its_upper_scene() {
    let fake = started(4, 6, 8);
    fake.run(
        r##"
        local grid = fake.launcher(4, 6)
        fake.clip(grid, 1, 1, "#ff0000")
        fake.state("project.launcher", grid)
        fake.clear()
        fake.cc(0, 107, 127)
        local window = fake.last("surface.setWindow")
        assert(window.params.track == 0 and window.params.scene == 1, "Pad Bank moves one scene")
        fake.note(0, 96, 127)
        assert(fake.last("clip.launch").params.scene == 1, "the pad's slot moved with the window")
        fake.clear()
        fake.cc(0, 104, 127)
        assert(fake.last("scene.launch").params.scene.id == 101, "Scene Launch takes the upper scene")
        fake.state("launcher.state", fake.playback(true, 120, false, { [1] = { scene = 1 } }))
        fake.clear()
        fake.cc(0, 104, 127)
        assert(fake.last("scene.stop").params.scene.id == 101, "a lit scene stops")
        fake.cc(6, 63, 127)
        fake.cc(0, 104, 127)
        fake.cc(6, 63, 0)
        assert(fake.last("launcher.stopAll"), "Shift + Scene Launch stops every clip")
        "##,
    );
}

#[test]
fn the_lower_row_pages_stop_mute_and_solo_and_function_takes_the_page_color() {
    let fake = started(4, 2, 8);
    fake.run(
        r##"
        local header = "\x00\x20\x29\x02\x14"
        fake.cc(0, 105, 127)
        assert(fake.sent(suhina.midi.sysex(header .. "\x06\x21\x01" .. "Stop")), "the screen says the Stop page")
        fake.clear()
        fake.note(0, 112, 127)
        assert(fake.last("track.stop").params.track == 1, "the Stop page stops the track")
        fake.cc(0, 105, 127)
        assert(fake.sent(suhina.midi.sysex(header .. "\x06\x21\x01" .. "Mute")), "the screen says the Mute page")
        fake.note(0, 112, 127)
        local mute = fake.last("track.setMute")
        assert(mute.params.tracks[1] == 1 and mute.params.mute == true, "the Mute page mutes")
        fake.cc(0, 105, 127)
        assert(fake.sent(suhina.midi.sysex(header .. "\x06\x21\x01" .. "Solo")), "the screen says the Solo page")
        fake.note(0, 112, 127)
        assert(fake.last("track.setSolo").params.solo == true, "the Solo page solos")
        assert(fake.sent_cc(0, 105) == 41, "Function is blue on the Solo page")
        "##,
    );
}

#[test]
fn the_faders_set_the_track_bank_and_the_main_output() {
    let fake = started(4, 2, 8);
    fake.run(
        r##"
        local header = "\x00\x20\x29\x02\x14"
        fake.cc(15, 5, 127)
        local volume = fake.last("track.setVolume")
        assert(volume.params.tracks[1] == 1 and volume.params.db == 6, "the first fader is track 1's +6 dB")
        assert(volume.gesture == "launchkey-61-mk4 volume 1", "a fader move is one gesture")
        assert(fake.sent(suhina.midi.sysex(header .. "\x06\x21\x00" .. "Track 1")), "the screen names the track")
        assert(fake.sent(suhina.midi.sysex(header .. "\x06\x21\x01" .. "Vol 6.0 dB")), "and its level")
        fake.cc(15, 13, 0)
        assert(fake.last("mixer.setMainVolume").params.db == "-inf", "the ninth fader is the main output")
        assert(fake.sent(suhina.midi.sysex(header .. "\x06\x21\x00" .. "Main")), "the screen names the main output")
        "##,
    );
}

#[test]
fn the_fader_buttons_arm_then_select_and_light_their_track() {
    let fake = started(4, 2, 8);
    fake.run(
        r##"
        fake.cc(0, 37, 127)
        local arm = fake.last("track.setArm")
        assert(arm.params.track == 1 and arm.params.armed == true, "the first button arms track 1")
        local strips = fake.tracks(4)
        strips[1].armed = true
        fake.state("project.tracks", strips)
        assert(fake.sent_cc(0, 37) == 5, "an armed button is red")
        local header = "\x00\x20\x29\x02\x14"
        fake.cc(0, 45, 127)
        assert(fake.sent(suhina.midi.sysex(header .. "\x06\x21\x01" .. "Select")), "the screen names the mode")
        fake.cc(0, 37, 127)
        assert(fake.last("track.select").params.track == 1, "in Select mode the button selects")
        fake.state("project.selection", fake.selection(1, 8, "Utility"))
        assert(fake.sent_cc(0, 37) == 3, "the selected button is white")
        assert(fake.sent_cc(0, 38) == 13, "another button takes its track's color")
        assert(fake.sent_cc(0, 45) == 3, "the ninth button shows Select mode")
        "##,
    );
}

#[test]
fn the_plugin_encoders_turn_the_selected_devices_dials_in_banks_of_eight() {
    let fake = started(4, 2, 20);
    fake.run(
        r##"
        fake.cc(15, 21, 127)
        local first = fake.last("device.setParam")
        assert(first.params.param == "p1" and first.params.track == 1 and first.params.normalized == 1)
        local header = "\x00\x20\x29\x02\x14"
        fake.cc(0, 52, 127)
        fake.cc(15, 21, 65)
        assert(fake.last("device.setParam").params.param == "p9", "the next bank starts at the ninth dial")
        assert(fake.sent(suhina.midi.sysex(header .. "\x06\x21\x01" .. "9-16")), "the screen shows the bank")
        fake.cc(6, 63, 127)
        fake.cc(0, 52, 127)
        fake.cc(6, 63, 0)
        assert(fake.last("device.selectNext"), "Shift + Bank steps to the next device")
        fake.state("project.selection", fake.selection(1, 8, "Piano"))
        assert(fake.sent(suhina.midi.sysex(header .. "\x06\x21\x00" .. "Track 1")), "the screen names the track")
        assert(fake.sent(suhina.midi.sysex(header .. "\x06\x21\x01" .. "Piano")), "and the new device")
        "##,
    );
}

#[test]
fn plugin_mode_reaches_a_switch_after_the_dials() {
    let fake = started(4, 2, 8);
    fake.run(
        r##"
        local selection = fake.selection(1, 8, "FM")
        selection.device.params[#selection.device.params + 1] = {
            id = "mode", name = "Mode", value = 0, min = 0, max = 1, normalized = 0, kind = "toggle",
        }
        selection.device.switches = { "mode" }
        fake.state("project.selection", selection)

        fake.cc(0, 52, 127) -- the next encoder bank, where the switch sits
        fake.clear()
        fake.cc(15, 21, 127)
        local on = fake.last("device.setParam")
        assert(on.params.param == "mode" and on.params.normalized == 1, "the switch turns on")
        fake.cc(15, 21, 0)
        local off = fake.last("device.setParam")
        assert(off.params.param == "mode" and off.params.normalized == 0, "the switch turns off")
        "##,
    );
}

#[test]
fn plugin_mode_uses_the_plugins_own_range_for_a_plug_in() {
    let fake = started(4, 2, 8);
    fake.run(
        r##"
        local selection = fake.selection(1, 8, "Piano")
        selection.device.kind = "vst3"
        selection.device.params = {
            { id = 0.0, name = "Gain", value = 0.5, min = 0, max = 2, unit = "", kind = "continuous" },
        }
        selection.device.dials = { 0.0 }
        fake.state("project.selection", selection)
        fake.clear()

        fake.cc(15, 21, 127)
        local set = fake.last("device.setParam")
        assert(set.params.value == 2, "the plug-in's own range is used")
        assert(set.params.normalized == nil, "a plug-in takes no normalized position")
        assert(set.params.param == "0", "a whole-number id is text as an integer, not 0.0")
        fake.cc(15, 21, 0)
        assert(fake.last("device.setParam").params.value == 0, "the low end is the minimum")
        "##,
    );
}

#[test]
fn the_mixer_and_sends_encoder_modes_page_volume_pan_and_the_returns() {
    let fake = started(4, 2, 8);
    fake.run(
        r##"
        local strips = fake.tracks(4)
        strips[#strips + 1] = fake.return_track(50, "A-Reverb")
        strips[#strips + 1] = fake.return_track(51, "B-Delay")
        fake.state("project.tracks", strips)

        local header = "\x00\x20\x29\x02\x14"
        fake.cc(6, 30, 1)
        fake.cc(15, 21, 127)
        assert(fake.last("track.setVolume").params.db == 6, "Mixer's first page sets volume")
        fake.cc(0, 52, 127)
        assert(fake.sent(suhina.midi.sysex(header .. "\x06\x21\x01" .. "Pan")), "the screen names the mixer page")
        fake.cc(15, 21, 0)
        assert(fake.last("track.setPan").params.pan == -1, "Mixer's second page pans")
        fake.cc(6, 30, 4)
        fake.cc(15, 21, 127)
        local send = fake.last("track.setSend")
        assert(send.params.track == 1 and send.params["return"] == 50 and send.params.level == 0, "Sends starts at the first return")
        fake.cc(0, 52, 127)
        assert(fake.sent(suhina.midi.sysex(header .. "\x06\x21\x01" .. "B-Delay")), "the screen names the next return")
        fake.cc(15, 21, 65)
        assert(fake.last("track.setSend").params["return"] == 51, "Bank moves to the second return")
        local sends = fake.commands_of("track.setSend")
        assert(sends[1].gesture ~= sends[#sends].gesture, "another return is another undo step")
        assert(sends[1].gesture:find(":50", 1, true) ~= nil and sends[#sends].gesture:find(":51", 1, true) ~= nil)
        "##
    );
}

#[test]
fn sends_mode_makes_a_send_a_track_does_not_have_yet() {
    let fake = started(4, 2, 8);
    fake.run(
        r##"
        local strips = fake.tracks(4)
        strips[1].sends = {}
        strips[#strips + 1] = fake.return_track(50, "A-Reverb")
        fake.state("project.tracks", strips)
        fake.cc(6, 30, 4)
        fake.clear()
        fake.cc(15, 21, 127)
        local send = fake.last("track.setSend")
        assert(send.params.track == 1 and send.params["return"] == 50, "the first track gets a send to the first return")
        assert(send.params.level == 0, "the encoder's top is unity")
        "##
    );
}

#[test]
fn the_transport_encoders_scrub_and_turn_the_tempo_across_clicks() {
    let fake = started(4, 2, 8);
    fake.run(
        r##"
        fake.cc(6, 30, 5) -- Transport mode, relative encoders on CC 85-92
        fake.cc(15, 92, 65)
        assert(fake.last("transport.setTempo").params.bpm == 121, "one click is one BPM on")
        fake.cc(15, 92, 65)
        assert(fake.last("transport.setTempo").params.bpm == 122, "the second click reads the first answer")
        fake.cc(15, 92, 63)
        assert(fake.last("transport.setTempo").params.bpm == 121, "a click below the pivot steps back")
        fake.reads["launcher.state"].beat = 4
        fake.cc(15, 85, 65)
        assert(fake.last("transport.setPosition").params.beats == 5, "encoder 1 seeks a beat, not a launch-quantized jump")
        -- The engine applied that seek: the next detent reads 5 and moves to 6.
        fake.cc(15, 85, 65)
        assert(fake.last("transport.setPosition").params.beats == 6, "the second detent reads the applied seek")
        -- Before the monitor publishes a seek, the same reading still accumulates the move.
        fake.reads["launcher.state"].beat = 10
        fake.cc(15, 85, 65)
        assert(fake.last("transport.setPosition").params.beats == 11, "a seek from beat ten")
        fake.reads["launcher.state"].beat = 10 -- the monitor has not caught up yet
        fake.cc(15, 85, 65)
        assert(fake.last("transport.setPosition").params.beats == 12, "the queued seek continues from eleven")
        "##,
    );
}

#[test]
fn the_transport_and_workflow_buttons_run_the_transport_undo_redo_and_metronome() {
    let fake = started(4, 2, 8);
    fake.run(
        r##"
        fake.cc(0, 115, 127)
        assert(fake.last("transport.play"), "Play starts")
        fake.cc(0, 116, 127)
        assert(fake.last("transport.stop"), "Stop stops")
        local arrangement = fake.info(false, true, false)
        arrangement.view = "arrangement"
        fake.state("project.info", arrangement)
        fake.cc(0, 117, 127)
        assert(fake.last("transport.record").params.on == true, "Record starts an arrangement take")
        fake.cc(0, 118, 127)
        assert(fake.last("transport.setLoopEnabled").params.enabled == true, "Loop turns looping on")
        fake.cc(0, 76, 127)
        local metronome = fake.last("transport.setMetronome")
        assert(metronome ~= nil and metronome.params.on == nil, "Metronome asks the session to toggle the click")
        fake.cc(0, 76, 127)
        assert(#fake.commands_of("transport.setMetronome") == 2, "a fast second press still toggles")
        fake.cc(0, 77, 127)
        assert(fake.last("edit.undo"), "Undo runs undo")
        fake.cc(6, 63, 127)
        fake.cc(0, 77, 127)
        fake.cc(6, 63, 0)
        assert(fake.last("edit.redo"), "Shift + Undo runs redo")
        "##,
    );
}

#[test]
fn a_failed_capture_shows_why_on_the_screen() {
    let fake = started(4, 2, 8);
    fake.run(
        r##"
        local header = "\x00\x20\x29\x02\x14"
        fake.failures["clip.capture"] = "no notes here"
        fake.cc(0, 74, 127)
        assert(fake.sent(suhina.midi.sysex(header .. "\x06\x21\x01" .. "no notes here")), "the screen says why")
        "##,
    );
}

#[test]
fn capture_midi_sends_the_command_and_lights_while_notes_wait() {
    let fake = started(4, 2, 8);
    fake.run(
        r##"
        fake.state("project.info", fake.info(false, true, false, 2))
        assert(fake.sent_cc(0, 74) == 3, "Capture lights while notes wait")
        fake.clear()
        fake.cc(0, 74, 127)
        assert(fake.last("clip.capture"), "Capture runs the capture command")
        fake.state("project.info", fake.info(false, true, false, 0))
        assert(fake.sent_cc(0, 74) == 0, "Capture goes dark after the take")
        "##,
    );
}

#[test]
fn quantise_sends_the_clip_command_and_lights_for_a_midi_clip() {
    let fake = started(4, 2, 8);
    fake.run(
        r##"
        local grid = fake.launcher(4, 2)
        fake.clip(grid, 1, 0, "#FF9A3C")
        fake.state("project.launcher", grid)
        fake.state("project.selection", fake.selection(1, 8, "Utility", fake.clip_selection(101, 1, 4, "#FF9A3C")))
        assert(fake.sent_cc(0, 75) == 3, "Quantise lights for a MIDI clip")
        fake.clear()
        fake.cc(0, 75, 127)
        assert(fake.last("clip.quantize"), "Quantise runs the clip command")
        fake.state("project.selection", fake.selection(1, 8, "Utility"))
        assert(fake.sent_cc(0, 75) == 0, "Quantise goes dark with no clip")
        "##,
    );
}

#[test]
fn transport_mode_scrolls_zooms_loops_and_jumps_markers_with_its_screens() {
    let fake = started(4, 2, 8);
    fake.run(
        r##"
        local header = "\x00\x20\x29\x02\x14"
        fake.cc(6, 30, 5) -- Transport mode, relative encoders on CC 85-92
        local project = fake.info(true, true, false)
        project.loop.start = 0
        project.loop["end"] = 8
        project.zoom_h = 100
        project.zoom_v = 72
        fake.reads["project.info"] = project
        fake.state("project.info", project)
        fake.reads["project.markers"] = {
            { index = 0, beat = 4, name = "Verse" },
            { index = 1, beat = 8, name = "Chorus" },
        }
        assert(fake.sent(suhina.midi.sysex(header .. "\x06\x15\x02" .. "1.1")), "the position screen shows bar and beat")
        assert(fake.sent(suhina.midi.sysex(header .. "\x06\x16\x02" .. "100 pt")), "horizontal zoom is points a beat")
        assert(fake.sent(suhina.midi.sysex(header .. "\x06\x17\x02" .. "72 px")), "vertical zoom is the track height")
        fake.reads["launcher.state"].position = "9.1"
        fake.state("launcher.state", fake.reads["launcher.state"])
        assert(fake.sent(suhina.midi.sysex(header .. "\x06\x15\x02" .. "9.1")), "the screen follows the engine's position")
        fake.clear()

        fake.cc(15, 86, 65) -- encoder 2: horizontal zoom in
        assert(fake.last("view.zoomHorizontalIn"), "encoder 2 zooms the timeline in")
        fake.cc(15, 87, 63) -- encoder 3: vertical zoom out
        assert(fake.last("view.zoomVerticalOut"), "encoder 3 zooms the track out")

        fake.cc(15, 88, 65) -- encoder 4: loop start on
        local loop = fake.last("transport.setLoop").params
        assert(loop.start == 1 and loop["end"] == 8, "loop start moves a beat")
        assert(fake.last("transport.setLoop").gesture == "launchkey-61-mk4 loop start", "the turn is one gesture")
        project.loop.start = 1
        fake.state("project.info", project)
        assert(fake.sent(suhina.midi.sysex(header .. "\x06\x18\x02" .. "1.2")), "the loop start screen shows the point")
        fake.cc(15, 89, 63) -- encoder 5: loop end back
        loop = fake.last("transport.setLoop").params
        assert(loop.start == 1 and loop["end"] == 7, "loop end moves back a beat")

        fake.cc(15, 90, 65) -- encoder 6: next marker
        assert(fake.last("marker.jump").params.index == 0, "the next marker after beat 0 is chosen")
        assert(fake.sent(suhina.midi.sysex(header .. "\x06\x1A\x02" .. "Verse")), "the marker screen shows its name")

        fake.cc(0, 106, 127) -- Pad Up adds a marker at the playhead
        assert(fake.last("marker.add").params.beat == 0, "the marker is added at the playhead")

        fake.cc(15, 92, 65) -- encoder 8: tempo on
        fake.state("launcher.state", fake.reads["launcher.state"])
        assert(fake.sent(suhina.midi.sysex(header .. "\x06\x1C\x02" .. "121.0 BPM")), "the tempo screen follows the tempo")
        "##,
    );
}

#[test]
fn arrangement_view_keeps_play_and_stop_on_the_transport() {
    let fake = started(4, 2, 8);
    fake.run(
        r##"
        local grid = fake.launcher(4, 2)
        fake.clip(grid, 1, 0, "#FF9A3C")
        fake.state("project.launcher", grid)
        fake.state("project.selection", fake.selection(1, 8, "Utility", fake.clip_selection(101, 1, 4, "#FF9A3C")))
        fake.cc(6, 63, 127)
        fake.note(0, 112, 127)
        fake.cc(6, 63, 0)
        fake.clear()
        fake.cc(0, 115, 127)
        assert(fake.last("clip.launch"), "Launcher Play launches the selected clip")

        local info = fake.info(false, true, false)
        info.view = "arrangement"
        fake.state("project.info", info)
        fake.clear()
        fake.cc(0, 115, 127)
        assert(fake.last("transport.play"), "Arrangement Play starts the transport")
        fake.cc(0, 116, 127)
        assert(fake.last("transport.stop"), "Arrangement Stop stops the transport")
        "##,
    );
}

#[test]
fn a_second_stop_returns_to_the_start() {
    let fake = started(4, 2, 8);
    fake.run(
        r##"
        fake.message(suhina.midi.cc(0, 116, 127), 1000000)
        assert(fake.last("transport.stop"), "the first Stop stops")
        fake.message(suhina.midi.cc(0, 116, 127), 1100000)
        assert(fake.last("transport.setPosition").params.beats == 0, "a quick second Stop returns to the start")
        "##,
    );
}

#[test]
fn session_view_record_takes_the_selected_slot() {
    let fake = started(4, 2, 8);
    fake.run(
        r##"
        fake.state("project.selection", fake.selection(1, 8, "Utility", nil, fake.empty_slot(1, 1)))
        fake.clear()
        fake.cc(0, 117, 127)
        local take = fake.last("clip.record")
        assert(take.params.track == 1 and take.params.scene == 1, "Record arms the selected slot")

        -- The take is recording there now: the button lights red and a second press ends it
        -- by launching the slot.
        fake.state("record.state", { arrangement = false, takes = { { track = 1, into = { scene = 1 } } } })
        assert(fake.sent_cc(0, 117) == 5, "the record light is red while the slot's take records")
        fake.clear()
        fake.cc(0, 117, 127)
        assert(fake.last("clip.launch").params.scene == 1, "a second press launches the take")
        assert(#fake.commands_of("clip.record") == 0, "it does not start another")

        -- Without a selected slot there is nothing to record into.
        fake.state("project.selection", fake.selection(1, 8, "Utility"))
        fake.clear()
        fake.cc(0, 117, 127)
        assert(#fake.commands_of("clip.record") == 0, "no slot, no take")
        "##,
    );
}

#[test]
fn shift_play_pauses_and_play_resumes() {
    let fake = started(4, 2, 8);
    fake.run(
        r##"
        fake.state("launcher.state", fake.playback(true, 120, false))
        fake.cc(6, 63, 127)
        fake.cc(0, 115, 127)
        fake.cc(6, 63, 0)
        assert(fake.last("transport.stop").params["return"] == "here", "Shift + Play pauses where it is")
        fake.cc(0, 115, 127)
        assert(fake.last("transport.play"), "Play resumes")
        "##,
    );
}

#[test]
fn the_track_buttons_step_the_selection_and_shift_banks_by_eight() {
    let fake = started(40, 4, 8);
    fake.run(
        r##"
        fake.cc(0, 102, 127)
        assert(fake.last("track.selectNext"), "Track > selects the next track")
        fake.cc(0, 103, 127)
        assert(fake.last("track.selectPrevious"), "Track < selects the previous track")
        fake.clear()
        local header = "\x00\x20\x29\x02\x14"
        fake.cc(0, 108, 127)
        assert(fake.last("surface.setWindow").params.track == 8, "the shifted Track > banks eight on")
        assert(fake.sent(suhina.midi.sysex(header .. "\x06\x21\x01" .. "9-16")), "the screen shows the bank")
        fake.clear()
        fake.cc(0, 109, 127)
        assert(fake.last("surface.setWindow").params.track == 0, "the shifted Track < banks eight back")
        assert(fake.sent(suhina.midi.sysex(header .. "\x06\x21\x01" .. "1-8")), "the screen shows the first bank")
        fake.clear()
        fake.cc(6, 63, 127)
        fake.cc(0, 102, 127)
        fake.cc(6, 63, 0)
        local window = fake.last("surface.setWindow")
        assert(window.params.track == 8, "Shift + Track > moves the bank eight tracks on")
        "##,
    );
}

#[test]
fn a_pad_bank_press_reports_the_window_and_an_unplug_clears_it() {
    let fake = started(4, 6, 8);
    fake.run(
        r##"
        fake.clear()
        fake.cc(0, 107, 127)
        assert(fake.last("surface.setWindow").params.scene == 1)
        fake.clear()

        -- Another project with the same grid and offsets needs its own outline.
        local next_project = fake.info(false, true, false)
        next_project.project_id = 2
        fake.state("project.info", next_project)
        assert(#fake.commands_of("surface.setWindow") == 1, "a new project reports its window again")
        fake.clear()
        fake.state("project.info", next_project)
        assert(#fake.commands_of("surface.setWindow") == 0, "the same project keeps the cache")

        -- A refused report is retried after the backoff, not on every look.
        fake.failures["surface.setWindow"] = "no room"
        fake.clear()
        fake.cc(0, 107, 127) -- Pad Bank: another scene window, refused
        assert(#fake.commands_of("surface.setWindow") == 1, "the changed window is tried")
        fake.clear()
        for _ = 1, 29 do
            fake.tick()
        end
        assert(#fake.commands_of("surface.setWindow") == 0, "the backoff holds the retry")
        fake.tick()
        assert(#fake.commands_of("surface.setWindow") == 1, "the report is tried again")

        fake.unplugged()
        assert(fake.last("surface.clearWindow").params.id == "launchkey-61-mk4", "unplugging clears the outline")
        assert(fake.last("midi.play").params.channel == 9, "the Drum notes let go on their channel")
        "##,
    );
}

/// A grid update from another edit does not pull a manually banked track window back to the
/// selected track; only a change of the selected track moves it.
#[test]
fn a_grid_change_keeps_a_manual_track_bank() {
    let fake = started(16, 2, 8);
    fake.run(
        r##"
        fake.clear()
        fake.cc(6, 63, 127)
        fake.cc(0, 108, 127) -- Shift + Track >
        fake.cc(6, 63, 0)
        assert(fake.last("surface.setWindow").params.track == 8, "the bank moved to track 9")
        local grid = fake.launcher(16, 2)
        fake.clip(grid, 3, 0, "#FF9A3C")
        fake.state("project.launcher", grid)
        assert(fake.last("surface.setWindow").params.track == 8, "a clip color change keeps the bank")
        "##,
    );
}

#[test]
fn the_device_pad_modes_name_themselves_on_the_screen() {
    let fake = started(4, 2, 8);
    fake.run(
        r##"
        local header = "\x00\x20\x29\x02\x14"
        fake.cc(6, 29, 1)
        assert(fake.sent(suhina.midi.sysex(header .. "\x06\x21\x00" .. "Pad Mode")), "the screen says pad mode")
        assert(fake.sent(suhina.midi.sysex(header .. "\x06\x21\x01" .. "Drum")), "Drum is named")
        fake.cc(6, 29, 4)
        assert(fake.sent(suhina.midi.sysex(header .. "\x06\x21\x01" .. "User Chord")), "User Chord is named")
        fake.cc(6, 29, 5)
        assert(fake.sent(suhina.midi.sysex(header .. "\x06\x21\x01" .. "Custom 1")), "a custom mode is numbered")
        fake.cc(6, 29, 13)
        assert(fake.sent(suhina.midi.sysex(header .. "\x06\x21\x01" .. "Arp Pattern")), "the arp pattern is named")
        fake.cc(6, 29, 14)
        assert(fake.sent(suhina.midi.sysex(header .. "\x06\x21\x01" .. "Chord Map")), "the chord map is named")
        fake.cc(6, 29, 2)
        assert(fake.sent(suhina.midi.sysex(header .. "\x06\x21\x01" .. "Clip")), "the DAW layout names its page")
        "##,
    );
}

#[test]
fn drum_mode_lights_the_selected_tracks_color_and_forwards_pads() {
    let fake = started(4, 2, 8);
    fake.run(
        r##"
        fake.state("project.selection", fake.selection(2, 8, "Utility")) -- track 2's color
        fake.cc(6, 29, 15) -- the DAW Drum layout
        local rgb = suhina.midi.sysex(string.char(0x00, 0x20, 0x29, 0x02, 0x14, 0x01, 0x43, 0x28, 121, 106, 32))
        assert(fake.sent(rgb), "the pads take the selected track's color")
        assert(fake.sent_note(9, 0x28) == 13, "the Drum color note carries the nearest palette color")

        fake.clear()
        fake.state("project.selection", fake.selection(1, 8, "Utility")) -- track 1 is orange
        assert(fake.sent_note(9, 0x28) == 9, "orange stays the palette's orange")
        fake.state("project.selection", fake.selection(4, 8, "Utility")) -- track 4 is purple
        assert(fake.sent_note(9, 0x28) == 49, "purple stays the palette's purple")
        local strips = fake.tracks(4)
        strips[1].color = "#2ECC71" -- a green with some blue in it
        fake.state("project.tracks", strips)
        fake.state("project.selection", fake.selection(1, 8, "Utility"))
        assert(fake.sent_note(9, 0x28) == 21, "green does not fall to cyan")
        strips[1].color = "#FF6B9D" -- pink
        fake.state("project.tracks", strips)
        local pink = fake.sent_note(9, 0x28)
        assert(pink == 54, "pink does not fall to red (got " .. tostring(pink) .. ")")

        -- Two tracks with the same purple: switching between them must not clear the pads.
        strips[1].color = "#B38BFF"
        strips[4].color = "#B38BFF"
        fake.state("project.tracks", strips)
        fake.state("project.selection", fake.selection(1, 8, "Utility"))
        fake.clear()
        fake.state("project.selection", fake.selection(4, 8, "Utility"))
        assert(not fake.sent("\x90\x60\x00"), "a same-color track change does not clear the pads")
        fake.clear()
        strips[1].color = "#FF9A3C"
        fake.state("project.tracks", strips)
        fake.state("project.selection", fake.selection(1, 8, "Utility"))
        fake.clear()
        strips[1].color = "#AC91FF" -- Suhina's first purple
        fake.state("project.tracks", strips)
        assert(fake.sent_note(9, 0x28) == 49, "the palette's first purple is purple, not blue")

        fake.clear()
        fake.message(suhina.midi.note_on(9, 36, 100), 1000)
        local on = fake.last("midi.play")
        assert(on.params.kind == "noteOn" and on.params.key == 36, "the pad forwards its note")
        assert(on.params.velocity == 100 and on.params.channel == 9, "with its velocity and the drum channel")

        fake.clear()
        fake.note(9, 36, 0) -- a note on of velocity 0 lets the pad go
        local off = fake.last("midi.play")
        assert(off.params.kind == "noteOff" and off.params.key == 36, "letting go forwards the note off")

        fake.clear()
        fake.cc(6, 29, 2) -- back to the DAW layout
        local released = fake.last("midi.play")
        assert(released.params.kind == "allNotesOff", "leaving Drum lets every held pad go")
        assert(released.params.channel == 9, "the held pads are let go on their own channel")
        "##,
    );
}

#[test]
fn drum_mode_falls_back_to_the_armed_track_and_repaints_on_a_tick() {
    let fake = started(4, 2, 8);
    fake.run(
        r##"
        local strips = fake.tracks(4)
        strips[1].armed = true
        fake.state("project.tracks", strips)
        local main = fake.selection(1, 8, "Utility")
        main.track = suhina.null
        fake.state("project.selection", main)
        fake.clear()
        fake.cc(6, 29, 15)
        assert(fake.sent_note(9, 0x28) == 9, "the armed track's color stands in")

        strips[1].armed = false
        strips[2].armed = true
        strips[2].color = "#AC91FF"
        fake.clear()
        fake.handlers.tick()
        assert(fake.sent_note(9, 0x28) == 49, "the repaint takes the new armed track's purple")
        "##,
    );
}

#[test]
fn a_queued_clip_blinks_on_the_beat() {
    let fake = started(4, 2, 8);
    fake.run(
        r##"
        local grid = fake.launcher(4, 2)
        fake.clip(grid, 1, 0, "#FF9A3C")
        fake.state("project.launcher", grid)
        local playback = fake.playback(true, 120, false)
        playback.tracks[1].queued = { scene = 0, scene_id = 100, clip = "Clip" }
        playback.beat = 0.25
        fake.state("launcher.state", playback)
        assert(fake.sent_note(0, 96) == 21, "the queued pad lights on the beat")
        playback.beat = 1.25
        fake.state("launcher.state", playback)
        assert(fake.sent_note(0, 96) == 0, "and goes dark on the next")
        playback.beat = 2.25
        fake.state("launcher.state", playback)
        assert(fake.sent_note(0, 96) == 21, "and lights on the one after")
        "##,
    );
}

#[test]
fn shift_and_the_daw_pad_open_the_selected_clips_step_editor() {
    let fake = started(4, 2, 8);
    fake.run(
        r##"
        local grid = fake.launcher(4, 2)
        fake.clip(grid, 1, 0, "#FF9A3C")
        fake.state("project.launcher", grid)
        local clip = fake.clip_selection(101, 1, 4, "#FF9A3C")
        fake.state("project.selection", fake.selection(1, 8, "Utility", clip))
        fake.set_notes(101, { { id = 1, time = 0, length = 0.25, key = 60, velocity = 100, muted = false } })
        fake.clear()

        fake.cc(6, 63, 127) -- Shift down
        fake.note(0, 112, 127) -- the DAW pad, bottom-left
        assert(fake.last("view.clip") ~= nil, "the selected clip opens in its editor")
        local header = "\x00\x20\x29\x02\x14"
        assert(fake.sent(suhina.midi.sysex(header .. "\x06\x21\x00Pad Mode")), "the screen says what the pads show")
        assert(fake.sent(suhina.midi.sysex(header .. "\x06\x21\x01Sequencer")), "the pads are in the sequencer")
        assert(fake.sent(suhina.midi.sysex(header .. "\x06\x22\x00Sequencer")), "the device's DAW name follows")
        local notes_subscription = false
        for _, subscription in pairs(fake.subscriptions) do
            if subscription.id == "note.list" and subscription.params.clip == 101 then
                notes_subscription = true
            end
        end
        assert(notes_subscription, "the sequencer follows the clip's notes")
        fake.cc(6, 63, 0) -- Shift up, leaving the sequencer's pads to press

        fake.state("note.list", fake.notes[101])
        local function rgb_pad(note, r, g, b)
            return suhina.midi.sysex(string.char(0x00, 0x20, 0x29, 0x02, 0x14, 0x01, 0x43, note, r, g, b))
        end
        assert(fake.sent(rgb_pad(0x60, 127, 77, 30)), "a step with a note takes the clip's color")
        assert(not fake.sent(rgb_pad(0x61, 127, 77, 30)), "an empty step is dark")

        fake.clear()
        fake.note(0, 97, 127) -- step 2, empty
        local added = fake.last("note.add")
        assert(added.params.track == 1 and added.params.clip == 101, "the note goes to the selected clip")
        assert(added.params.notes[1].time == 0.25 and added.params.notes[1].length == 0.25, "a sixteenth step")
        assert(added.params.notes[1].key == 60, "the nearest note's key, C3 when there is none")
        assert(added.params.replace == true, "the new step makes room")
        local preview = fake.last("preview.noteOn")
        assert(preview.params.track == 1 and preview.params.key == 60, "the instrument sounds the step")

        fake.set_notes(101, {
            { id = 1, time = 0, length = 0.25, key = 60, velocity = 100, muted = false },
            { id = 2, time = 0.25, length = 0.25, key = 60, velocity = 100, muted = false },
        })
        fake.state("note.list", fake.notes[101])
        fake.clear()
        fake.note(0, 97, 127) -- step 2 again
        local removed = fake.last("note.delete")
        assert(removed.params.notes[1].id == 2, "a second press takes the step's note out")

        fake.cc(6, 63, 127) -- Shift down
        fake.note(0, 112, 127) -- the DAW pad again
        assert(fake.sent(suhina.midi.sysex(header .. "\x06\x21\x01Clip")), "the pads go back to the launcher")
        assert(fake.sent(suhina.midi.sysex(header .. "\x06\x22\x00Clip")), "the device's DAW name follows")
        for _, subscription in pairs(fake.subscriptions) do
            assert(subscription.id ~= "note.list", "the note subscription goes")
        end
        "##,
    );
}

#[test]
fn a_chord_played_on_the_keyboard_keys_the_following_steps() {
    let fake = started(4, 2, 8);
    fake.run(
        r##"
        local grid = fake.launcher(4, 2)
        fake.clip(grid, 1, 0, "#FF9A3C")
        fake.state("project.launcher", grid)
        fake.state("project.selection", fake.selection(1, 8, "Utility", fake.clip_selection(101, 1, 4, "#FF9A3C")))
        fake.cc(6, 63, 127)
        fake.note(0, 112, 127)
        fake.cc(6, 63, 0)

        -- The MIDI input heard C, E and G just before the pad is pressed.
        local project = fake.info(false, true, false)
        project.last_keys = { 60, 64, 67 }
        project.last_key_at = 2000000
        fake.reads["project.info"] = project
        fake.clear()
        fake.message(suhina.midi.note_on(0, 97, 100), 2100000)
        local added = fake.last("note.add")
        assert(#added.params.notes == 3, "the chord's three notes go in")
        assert(added.params.notes[1].key == 60 and added.params.notes[2].key == 64 and added.params.notes[3].key == 67,
            "each key of the chord is written")
        assert(added.params.notes[1].time == 0.25 and added.params.notes[1].length == 0.25, "as one sixteenth step")
        assert(#fake.commands_of("preview.noteOn") == 3, "the chord sounds through the instrument")

        -- The chord stays the entry key: a drum note or a chord can be placed on several steps.
        fake.clear()
        fake.message(suhina.midi.note_on(0, 98, 100), 2200000)
        local next_step = fake.last("note.add")
        assert(#next_step.params.notes == 3, "the same chord goes on the next step")
        assert(next_step.params.notes[1].key == 60 and next_step.params.notes[3].key == 67,
            "the remembered keys are kept")
        assert(#fake.commands_of("preview.noteOn") == 3, "the chord sounds again")

        -- A newly played key replaces the remembered chord.
        project.last_keys = { 72 }
        project.last_key_at = 2300000
        fake.clear()
        fake.message(suhina.midi.note_on(0, 99, 100), 2400000)
        assert(#fake.last("note.add").params.notes == 1 and fake.last("note.add").params.notes[1].key == 72,
            "the newly played key is taken")
        "##,
    );
}

#[test]
fn function_copies_a_step_and_pastes_it() {
    let fake = started(4, 2, 8);
    fake.run(
        r##"
        local grid = fake.launcher(4, 2)
        fake.clip(grid, 1, 0, "#FF9A3C")
        fake.state("project.launcher", grid)
        fake.state("project.selection", fake.selection(1, 8, "Utility", fake.clip_selection(101, 1, 4, "#FF9A3C")))
        fake.set_notes(101, {
            { id = 1, time = 0.25, length = 0.5, key = 60, velocity = 100, muted = false },
            { id = 2, time = 0.25, length = 0.25, key = 64, velocity = 80, muted = false },
        })
        fake.cc(6, 63, 127)
        fake.note(0, 112, 127)
        fake.cc(6, 63, 0)
        fake.state("note.list", fake.notes[101])
        fake.clear()

        local header = "\x00\x20\x29\x02\x14"
        fake.cc(0, 105, 127) -- Function down
        fake.note(0, 97, 127) -- step 2: copy
        assert(fake.sent(suhina.midi.sysex(header .. "\x06\x21\x00" .. "Duplicate")), "the screen says duplicate")
        assert(fake.sent(suhina.midi.sysex(header .. "\x06\x21\x01" .. "Copied")), "the step is copied")
        assert(#fake.commands_of("note.delete") == 0, "Function does not toggle the step")
        assert(#fake.commands_of("note.add") == 0, "copying writes nothing")

        fake.clear()
        fake.note(0, 99, 127) -- step 4: paste
        local added = fake.last("note.add")
        assert(#added.params.notes == 2, "both notes are pasted")
        assert(added.params.notes[1].time == 0.75 and added.params.notes[1].length == 0.5,
            "the first note lands on step 4 with its length")
        assert(added.params.notes[1].key == 60 and added.params.notes[1].velocity == 100, "and its key and velocity")
        assert(added.params.notes[2].key == 64 and added.params.notes[2].velocity == 80, "the second note too")
        assert(added.params.replace == true, "the paste makes room")
        assert(fake.sent(suhina.midi.sysex(header .. "\x06\x21\x01" .. "Pasted")), "the screen says pasted")

        fake.clear()
        fake.note(0, 100, 127) -- step 5: another paste while Function is held
        assert(fake.last("note.add").params.notes[1].time == 1, "the copy can be pasted again")

        fake.cc(0, 105, 0) -- Function up ends the copy
        fake.cc(0, 105, 127) -- Function down again
        fake.clear()
        fake.note(0, 101, 127) -- step 6, empty: nothing to copy
        assert(#fake.commands_of("note.add") == 0, "an empty step is not pasted")
        assert(fake.sent(suhina.midi.sysex(header .. "\x06\x21\x01" .. "No notes")), "the screen says there is nothing")
        fake.cc(0, 105, 0)
        fake.clear()
        fake.note(0, 97, 127)
        assert(fake.last("note.delete").params.notes[1].id ~= nil, "without Function the step toggles again")
        "##,
    );
}

#[test]
fn scene_launch_selects_a_clip_to_sequence() {
    let fake = started(4, 2, 8);
    fake.run(
        r##"
        local grid = fake.launcher(4, 2)
        fake.clip(grid, 1, 0, "#FF9A3C")
        fake.clip(grid, 2, 1, "#4FC3F7")
        fake.clip(grid, 4, 0, "#B38BFF")
        grid.tracks[4].slots[1].kind = "audio"
        fake.state("project.launcher", grid)
        fake.state("project.selection", fake.selection(1, 8, "Utility", fake.clip_selection(101, 1, 4, "#FF9A3C")))
        fake.cc(6, 63, 127)
        fake.note(0, 112, 127)
        fake.cc(6, 63, 0)
        fake.clear()

        local header = "\x00\x20\x29\x02\x14"
        fake.cc(0, 104, 127) -- Scene Launch
        assert(fake.sent(suhina.midi.sysex(header .. "\x06\x21\x00" .. "Select Clip")), "the screen says select clip")
        assert(fake.sent_note(0, 98) == 5, "an empty slot is red")
        fake.clear()
        fake.note(0, 113, 127) -- track 2, bottom row
        assert(fake.last("clip.select").params.clip == 202, "the pad selects its clip")
        assert(fake.sent(suhina.midi.sysex(header .. "\x06\x21\x01" .. "Sequencer")), "back to the step editor")

        fake.clear()
        fake.cc(0, 104, 127)
        fake.note(0, 99, 127) -- track 4's audio clip
        assert(#fake.commands_of("clip.select") == 0, "an audio clip is left alone")
        local rgb_pad = suhina.midi.sysex(string.char(0x00, 0x20, 0x29, 0x02, 0x14, 0x01, 0x43, 99, 89, 69, 127))
        assert(fake.sent(rgb_pad), "the audio clip still shows its color")

        fake.note(0, 97, 127) -- track 2, empty slot
        local slot = fake.last("slot.select")
        assert(slot.params.track == 2 and slot.params.scene == 0, "an empty slot is selected")
        assert(#fake.commands_of("clip.create") == 0, "the select page does not make a clip")

        fake.cc(0, 104, 127)
        assert(fake.sent(suhina.midi.sysex(header .. "\x06\x21\x01" .. "Sequencer")), "Scene Launch leaves the page")
        "##,
    );
}

#[test]
fn the_projects_scale_goes_to_the_device() {
    let fake = started(4, 2, 8);
    fake.run(
        r##"
        local project = fake.info(false, true, false)
        project.default_scale = { root = "A", mode = "minor" }
        fake.state("project.info", project)
        assert(fake.sent("\xB6\x3D\x09"), "the tonic is A")
        assert(fake.sent("\xB6\x3E\x02"), "the type is minor")

        fake.clear()
        project.default_scale = { root = "C", mode = "major" }
        fake.state("project.info", project)
        assert(fake.sent("\xB6\x3D\x00"), "C is the zero tonic")
        assert(fake.sent("\xB6\x3E\x01"), "major is the first type")

        fake.clear()
        fake.state("project.info", project)
        assert(not fake.sent("\xB6\x3D\x00"), "the same supported tonic is not sent again")
        assert(not fake.sent("\xB6\x3E\x01"), "nor its type")

        fake.clear()
        project.default_scale = { root = "F#", mode = "blues" }
        fake.state("project.info", project)
        assert(not fake.sent("\xB6\x3D\x06"), "a mode beyond the seven is left to the device")
        assert(not fake.sent("\xB6\x3E\x0C"), "and its type is not guessed")

        fake.clear()
        fake.state("project.info", project)
        assert(not fake.sent("\xB6\x3D\x06"), "an unchanged unsupported scale is not sent either")
        "##,
    );
}

#[test]
fn holding_shift_turns_a_step_pad_into_the_note_editor() {
    let fake = started(4, 2, 8);
    fake.run(
        r##"
        local grid = fake.launcher(4, 2)
        fake.clip(grid, 1, 0, "#FF9A3C")
        fake.state("project.launcher", grid)
        fake.state("project.selection", fake.selection(1, 8, "Utility", fake.clip_selection(101, 1, 4, "#FF9A3C")))
        fake.set_notes(101, {
            { id = 1, time = 0, length = 0.25, key = 60, velocity = 100, muted = false },
            { id = 2, time = 1, length = 0.25, key = 64, velocity = 100, muted = false },
        })
        fake.cc(6, 63, 127)
        fake.note(0, 112, 127)
        fake.cc(6, 63, 0)
        fake.state("note.list", fake.notes[101])
        fake.clear()

        local header = "\x00\x20\x29\x02\x14"
        fake.cc(6, 63, 127) -- Shift down
        fake.note(0, 96, 127) -- Shift + step 1
        assert(#fake.commands_of("note.delete") == 0, "Shift selects the step instead of clearing it")
        assert(fake.sent(suhina.midi.sysex(header .. "\x06\x21\x00" .. "Step 1")), "the screen names the step")
        assert(fake.sent(suhina.midi.sysex(header .. "\x06\x21\x01" .. "Note Edit")), "the encoders edit its notes")

        fake.clear()
        fake.cc(15, 21, 64) -- encoder 1: velocity
        assert(fake.last("note.setVelocity").params.velocity == 64, "encoder 1 sets the velocity")
        assert(fake.sent(suhina.midi.sysex(header .. "\x06\x21\x00" .. "Velocity")), "the screen names velocity")

        fake.clear()
        fake.cc(15, 22, 127) -- encoder 2: length in steps, up to the next note
        local resized = fake.last("note.resize")
        assert(math.abs(resized.params.length - 1) < 1e-9, "the length stops at the next note's start")

        fake.clear()
        fake.cc(15, 23, 127) -- encoder 3: fine length
        assert(math.abs(fake.last("note.resize").params.length - 0.4) < 1e-9, "fine length is in tenths of a step")

        fake.clear()
        fake.cc(15, 24, 127) -- encoder 4: nudge forward
        assert(math.abs(fake.last("note.move").params.beats - 0.175) < 1e-9, "nudge runs to +70% of a step")

        fake.clear()
        fake.cc(0, 107, 127) -- Shift + Pad Down moves to step 2
        assert(fake.sent(suhina.midi.sysex(header .. "\x06\x21\x00" .. "Step 2")), "the selected step moves")

        -- Releasing Shift leaves the editor: the encoders take their mode back.
        fake.cc(6, 63, 0)
        fake.clear()
        fake.cc(15, 21, 64)
        assert(#fake.commands_of("note.setVelocity") == 0, "the editor ends with Shift")
        "##,
    );
}

#[test]
fn a_step_near_the_clip_end_nudges_within_the_clip() {
    let fake = started(4, 2, 8);
    fake.run(
        r##"
        local grid = fake.launcher(4, 2)
        fake.clip(grid, 1, 0, "#FF9A3C")
        fake.state("project.launcher", grid)
        fake.state("project.selection", fake.selection(1, 8, "Utility", fake.clip_selection(101, 1, 4, "#FF9A3C")))
        fake.set_notes(101, { { id = 1, time = 3.75, length = 0.25, key = 60, velocity = 100, muted = false } })
        fake.cc(6, 63, 127)
        fake.note(0, 112, 127)
        fake.cc(6, 63, 0)
        fake.state("note.list", fake.notes[101])
        fake.clear()

        fake.cc(6, 63, 127)
        fake.note(0, 119, 127) -- Shift + step 16
        fake.clear()
        fake.cc(15, 24, 127) -- nudge forward, past the clip's end
        assert(fake.last("note.move").params.beats == 0, "the note stays inside the clip")
        "##,
    );
}

#[test]
fn function_doubles_the_clip_and_cycles_the_step_grid() {
    let fake = started(4, 2, 8);
    fake.run(
        r##"
        local grid = fake.launcher(4, 2)
        fake.clip(grid, 1, 0, "#FF9A3C")
        fake.state("project.launcher", grid)
        fake.state("project.selection", fake.selection(1, 8, "Utility", fake.clip_selection(101, 1, 4, "#FF9A3C")))
        fake.cc(6, 63, 127)
        fake.note(0, 112, 127)
        fake.cc(6, 63, 0)
        fake.cc(6, 30, 5) -- Transport mode: unmodified Pad Up would add a marker
        fake.clear()

        local header = "\x00\x20\x29\x02\x14"
        fake.cc(0, 105, 127) -- Function down
        fake.cc(0, 106, 127) -- Function + Pad Up wins over the marker shortcut
        local doubled = fake.last("clip.double")
        assert(doubled.params.track == 1 and doubled.params.clip == 101, "the selected clip is doubled")
        assert(#fake.commands_of("marker.add") == 0, "Transport mode does not take the press")
        assert(#fake.commands_of("clip.setLength") == 0, "no separate length command")
        assert(#fake.commands_of("note.add") == 0, "no separate note command")
        assert(fake.sent(suhina.midi.sysex(header .. "\x06\x21\x01" .. "Doubled")), "the screen says it")

        fake.clear()
        fake.cc(0, 107, 127) -- Function + Pad Down
        assert(fake.sent(suhina.midi.sysex(header .. "\x06\x21\x00" .. "Grid")), "the screen names the grid")
        assert(fake.sent(suhina.midi.sysex(header .. "\x06\x21\x01" .. "1/8")), "the first step is an eighth")
        fake.cc(0, 107, 127)
        assert(fake.sent(suhina.midi.sysex(header .. "\x06\x21\x01" .. "1/4")), "then a quarter")
        fake.cc(0, 105, 0) -- Function up: the step pads go back to entering notes
        fake.clear()
        fake.message(suhina.midi.note_on(0, 98, 100), 5000) -- step 3, at 2 beats on a quarter grid
        assert(fake.last("note.add").params.notes[1].time == 2, "the pads step by the chosen grid")
        "##,
    );
}

#[test]
fn the_sequencer_takes_the_selected_tracks_first_clip_and_pages_its_steps() {
    let fake = started(4, 2, 8);
    fake.run(
        r##"
        local grid = fake.launcher(4, 2)
        fake.clip(grid, 1, 0, "#F2D541")
        fake.state("project.launcher", grid)
        fake.clear()
        fake.cc(6, 63, 127)
        fake.note(0, 112, 127)
        fake.cc(6, 63, 0)
        local picked = fake.last("clip.select")
        assert(picked.params.track == 1 and picked.params.clip == 101, "the track's first clip is taken")
        local clip = fake.clip_selection(101, 1, 8, "#F2D541")
        fake.state("project.selection", fake.selection(1, 8, "Utility", clip))
        assert(fake.last("view.clip") ~= nil, "the clip opens in its editor")

        fake.set_notes(101, {})
        fake.state("note.list", {})
        fake.clear()
        fake.cc(0, 107, 127) -- Pad Down pages the steps
        assert(fake.sent_cc(0, 106) == 3, "Pad Up is not dim: another page is below")
        fake.note(0, 96, 127)
        local added = fake.last("note.add")
        assert(added.params.notes[1].time == 4.0, "the second page starts at beat four")
        "##,
    );
}

/// A slot selected with a clip but no clip selection (its own clip was moved away and another
/// swapped in) does not make the sequencer pick the track's first clip.
#[test]
fn a_selected_slot_without_a_clip_selection_does_not_take_the_first_clip() {
    let fake = started(4, 2, 8);
    fake.run(
        r##"
        local grid = fake.launcher(4, 2)
        local slot = fake.clip(grid, 1, 0, "#FF9A3C")
        fake.state("project.launcher", grid)
        fake.state("project.selection", fake.selection(1, 8, "Utility", nil, slot))
        fake.clear()
        fake.cc(6, 63, 127)
        fake.note(0, 112, 127)
        fake.cc(6, 63, 0)
        assert(#fake.commands_of("clip.select") == 0, "the slot's swapped-in clip is not picked")
        "##,
    );
}

#[test]
fn the_sequencer_leaves_an_audio_clip_alone() {
    let fake = started(4, 2, 8);
    fake.run(
        r##"
        local grid = fake.launcher(4, 2)
        fake.clip(grid, 1, 0, "#4FC3F7")
        fake.state("project.launcher", grid)
        local clip = fake.clip_selection(101, 1, 4, "#4FC3F7")
        clip.kind = "audio"
        fake.state("project.selection", fake.selection(1, 8, "Utility", clip))
        fake.clear()
        fake.cc(6, 63, 127)
        fake.note(0, 112, 127)
        fake.cc(6, 63, 0) -- release Shift so the step pad reaches the editor
        fake.note(0, 96, 127) -- a step press with no MIDI clip
        assert(#fake.commands_of("note.add") == 0, "an audio clip takes no notes")
        assert(#fake.commands_of("note.delete") == 0, "and none are removed")
        "##,
    );
}

#[test]
fn the_daw_pads_mode_report_toggles_the_sequencer_on_a_second_press() {
    let fake = started(4, 2, 8);
    fake.run(
        r##"
        local grid = fake.launcher(4, 2)
        fake.clip(grid, 1, 0, "#FF9A3C")
        fake.state("project.launcher", grid)
        fake.state("project.selection", fake.selection(1, 8, "Utility", fake.clip_selection(101, 1, 4, "#FF9A3C")))
        fake.clear()
        local header = "\x00\x20\x29\x02\x14"

        fake.cc(6, 63, 127) -- Shift down
        fake.cc(6, 29, 2) -- the DAW pad's mode report, already in the DAW layout
        assert(fake.last("view.clip") ~= nil, "the selected clip opens in its editor")
        assert(fake.sent(suhina.midi.sysex(header .. "\x06\x21\x01Sequencer")), "the pads take the sequencer")

        fake.cc(6, 29, 2) -- the DAW pad again
        assert(fake.sent(suhina.midi.sysex(header .. "\x06\x21\x01Clip")), "the pads go back to the launcher")
        fake.cc(6, 63, 0)
        "##,
    );
}

#[test]
fn play_launches_the_sequencers_clip_and_stop_stops_its_track() {
    let fake = started(4, 2, 8);
    fake.run(
        r##"
        local grid = fake.launcher(4, 2)
        fake.clip(grid, 1, 0, "#FF9A3C")
        fake.state("project.launcher", grid)
        fake.state("project.selection", fake.selection(1, 8, "Utility", fake.clip_selection(101, 1, 4, "#FF9A3C")))
        fake.cc(6, 63, 127)
        fake.note(0, 112, 127)
        fake.cc(6, 63, 0)
        fake.clear()

        fake.cc(0, 115, 127) -- Play
        local launch = fake.last("clip.launch")
        assert(launch.params.track == 1 and launch.params.scene == 0, "Play launches the selected clip")

        fake.state("launcher.state", fake.playback(true, 120, false, { [1] = { scene = 0 } }))
        fake.clear()
        fake.cc(0, 115, 127) -- Play while it already plays
        assert(#fake.commands == 0, "a second Play leaves the playing clip alone")

        fake.clear()
        fake.cc(0, 116, 127) -- Stop
        assert(fake.last("track.stop").params.track == 1, "Stop stops the clip's track, not the whole transport")
        "##,
    );
}

#[test]
fn an_empty_selected_slot_gets_a_clip_when_the_sequencer_opens() {
    let fake = started(4, 2, 8);
    fake.run(
        r##"
        local grid = fake.launcher(4, 2)
        fake.state("project.launcher", grid)
        local slot = fake.empty_slot(1, 0)
        fake.state("project.selection", fake.selection(1, 8, "Utility", nil, slot))
        fake.clear()

        fake.cc(6, 63, 127)
        fake.note(0, 112, 127)
        fake.cc(6, 63, 0)
        local created = fake.last("clip.create")
        assert(created.params.track == 1 and created.params.scene == 0, "the empty selected slot gets a clip")

        -- The launcher update carries the new clip's id; the sequencer selects it and follows its notes.
        fake.clip(grid, 1, 0, "#FF9A3C")
        fake.state("project.launcher", grid)
        local picked = fake.last("clip.select")
        assert(picked.params.track == 1 and picked.params.clip == 101, "the new clip is selected")
        slot.clip = 101
        fake.state("project.selection", fake.selection(1, 8, "Utility", fake.clip_selection(101, 1, 4, "#FF9A3C"), slot))
        local notes_subscription = false
        for _, subscription in pairs(fake.subscriptions) do
            if subscription.id == "note.list" and subscription.params.clip == 101 then
                notes_subscription = true
            end
        end
        assert(notes_subscription, "the new clip's notes are followed")
        assert(fake.last("view.clip") ~= nil, "the new clip opens in its editor")
        assert(#fake.commands_of("clip.create") == 1, "the empty slot is made once")
        "##,
    );
}

#[test]
fn selecting_an_empty_slot_while_the_sequencer_is_open_leaves_it_empty() {
    let fake = started(4, 2, 8);
    fake.run(
        r##"
        local grid = fake.launcher(4, 2)
        fake.clip(grid, 1, 0, "#FF9A3C")
        fake.state("project.launcher", grid)
        fake.state("project.selection", fake.selection(1, 8, "Utility", fake.clip_selection(101, 1, 4, "#FF9A3C")))
        fake.cc(6, 63, 127)
        fake.note(0, 112, 127)
        fake.cc(6, 63, 0)

        fake.clear()
        fake.state("project.selection", fake.selection(1, 8, "Utility", nil, fake.empty_slot(1, 1)))
        assert(#fake.commands_of("clip.create") == 0, "a blank slot selected later stays empty")
        assert(#fake.commands_of("clip.select") == 0, "the sequencer does not jump to another clip")
        "##,
    );
}

#[test]
fn a_step_pad_on_a_blank_slot_makes_the_clip_and_writes_the_step() {
    let fake = started(4, 2, 8);
    fake.run(
        r##"
        local grid = fake.launcher(4, 2)
        fake.clip(grid, 1, 0, "#FF9A3C")
        fake.state("project.launcher", grid)
        fake.state("project.selection", fake.selection(1, 8, "Utility", fake.clip_selection(101, 1, 4, "#FF9A3C")))
        fake.cc(6, 63, 127)
        fake.note(0, 112, 127)
        fake.cc(6, 63, 0)

        -- A blank slot selected while the sequencer is open stays empty until a step pad.
        fake.state("project.selection", fake.selection(1, 8, "Utility", nil, fake.empty_slot(1, 1)))
        fake.clear()
        fake.note(0, 96, 127)
        local made = fake.last("clip.create")
        assert(made.params.track == 1 and made.params.scene == 1, "the pad makes the blank slot's clip")

        local slot = fake.clip(grid, 1, 1, "#FF9A3C")
        fake.state("project.launcher", grid)
        assert(fake.last("clip.select").params.clip == 102, "the made clip is selected")
        local clip = fake.clip_selection(102, 1, 4, "#FF9A3C")
        clip.scene = 1
        fake.state("project.selection", fake.selection(1, 8, "Utility", clip, slot))
        local added = fake.last("note.add")
        assert(added.params.track == 1 and added.params.clip == 102, "the step goes into the clip")
        assert(added.params.notes[1].time == 0, "the pressed pad is the first step")
        assert(added.params.notes[1].key == 60, "an empty clip starts at C3")
        assert(added.params.notes[1].velocity == 127, "the pad's velocity is kept")
        assert(fake.last("preview.noteOn").params.key == 60, "the step sounds")
        assert(#fake.commands_of("clip.create") == 1, "one clip, not one per state update")
        "##,
    );
}

#[test]
fn deleting_the_sequencers_clip_leaves_its_slot_empty() {
    let fake = started(4, 2, 8);
    fake.run(
        r##"
        local grid = fake.launcher(4, 2)
        fake.state("project.launcher", grid)
        fake.state("project.selection", fake.selection(1, 8, "Utility", nil, fake.empty_slot(1, 0)))
        fake.cc(6, 63, 127)
        fake.note(0, 112, 127)
        fake.cc(6, 63, 0)
        assert(#fake.commands_of("clip.create") == 1, "opening the sequencer makes the clip")

        local slot = fake.clip(grid, 1, 0, "#FF9A3C")
        fake.state("project.launcher", grid)
        fake.state("project.selection", fake.selection(1, 8, "Utility", fake.clip_selection(101, 1, 4, "#FF9A3C"), slot))
        fake.clear()

        -- clip.delete's answer: the slot is empty again and the selection points at it.
        slot.clip = suhina.null
        slot.id = nil
        fake.state("project.launcher", grid)
        fake.state("project.selection", fake.selection(1, 8, "Utility", nil, fake.empty_slot(1, 0)))
        assert(#fake.commands_of("clip.create") == 0, "deleting the clip does not make another")
        "##,
    );
}

/// A step at or past the clip's end writes nothing, and a `note.add` the session refuses is
/// not previewed: the screen says why instead of sounding a note that is not there.
#[test]
fn a_step_past_the_clip_end_writes_nothing_and_a_refused_step_is_not_previewed() {
    let fake = started(4, 2, 8);
    fake.run(
        r##"
        local grid = fake.launcher(4, 2)
        fake.clip(grid, 1, 0, "#FF9A3C")
        fake.state("project.launcher", grid)
        fake.state("project.selection", fake.selection(1, 8, "Utility", fake.clip_selection(101, 1, 4, "#FF9A3C")))
        fake.set_notes(101, {})
        fake.cc(6, 63, 127)
        fake.note(0, 112, 127)
        fake.cc(6, 63, 0)
        fake.cc(0, 105, 127)
        fake.cc(0, 107, 127) -- 1/8
        fake.cc(0, 107, 127) -- 1/4: step 7 is beat 6, past the four-beat clip
        fake.cc(0, 105, 0)
        fake.clear()
        fake.note(0, 102, 127)
        assert(#fake.commands_of("note.add") == 0, "a dark step past the clip writes nothing")
        assert(#fake.commands_of("preview.noteOn") == 0, "and does not sound")

        fake.failures["note.add"] = "note limit"
        fake.clear()
        fake.note(0, 96, 127)
        assert(#fake.commands_of("preview.noteOn") == 0, "a refused note is not previewed")
        local header = "\x00\x20\x29\x02\x14"
        assert(fake.sent(suhina.midi.sysex(header .. "\x06\x21\x01" .. "note limit")), "the screen says why")
        "##,
    );
}

/// A pad pressed on a blank slot keeps the beat and length of the grid it was pressed on; a
/// later grid change only affects presses after it.
#[test]
fn a_pending_step_keeps_the_grid_it_was_pressed_on() {
    let fake = started(4, 2, 8);
    fake.run(
        r##"
        local grid = fake.launcher(4, 2)
        fake.state("project.launcher", grid)
        fake.state("project.selection", fake.selection(1, 8, "Utility", nil, fake.empty_slot(1, 0)))
        fake.cc(6, 63, 127)
        fake.note(0, 112, 127)
        fake.cc(6, 63, 0)
        fake.clear()

        fake.note(0, 97, 127) -- step 2 on the default 1/16 grid: beat 0.25
        fake.cc(0, 105, 127)
        fake.cc(0, 107, 127) -- 1/8
        fake.cc(0, 107, 127) -- 1/4: would make step 2 beat 1
        fake.cc(0, 105, 0)
        assert(#fake.commands_of("clip.create") == 0, "the first creation stays in flight")

        local slot = fake.clip(grid, 1, 0, "#FF9A3C")
        fake.state("project.launcher", grid)
        fake.state("project.selection", fake.selection(1, 8, "Utility", fake.clip_selection(101, 1, 4, "#FF9A3C"), slot))
        local added = fake.last("note.add")
        assert(added.params.notes[1].time == 0.25, "the press keeps its own beat")
        assert(added.params.notes[1].length == 0.25, "and its own length")
        "##,
    );
}

/// Two presses on a blank slot before its selection arrives both wait and are written, and the
/// slot's clip is made once.
#[test]
fn two_presses_on_a_blank_slot_keep_both_steps_and_make_one_clip() {
    let fake = started(4, 2, 8);
    fake.run(
        r##"
        local grid = fake.launcher(4, 2)
        fake.state("project.launcher", grid)
        fake.state("project.selection", fake.selection(1, 8, "Utility", nil, fake.empty_slot(1, 0)))
        fake.cc(6, 63, 127)
        fake.note(0, 112, 127)
        fake.cc(6, 63, 0)
        fake.clear()

        fake.note(0, 96, 127)
        fake.note(0, 97, 127)
        assert(#fake.commands_of("clip.create") == 0, "the creation in flight is kept")

        local slot = fake.clip(grid, 1, 0, "#FF9A3C")
        fake.state("project.launcher", grid)
        fake.state("project.selection", fake.selection(1, 8, "Utility", fake.clip_selection(101, 1, 4, "#FF9A3C"), slot))
        local adds = fake.commands_of("note.add")
        assert(#adds == 2, "both presses are written")
        assert(adds[1].params.notes[1].time == 0 and adds[2].params.notes[1].time == 0.25, "at their own steps")
        "##,
    );
}

/// A take records into an empty slot before its clip exists: its pad pulses red and a press
/// ends the take through `clip.launch`.
#[test]
fn a_recording_slot_pulses_and_its_pad_ends_the_take() {
    let fake = started(4, 2, 8);
    fake.run(
        r##"
        local takes = fake.recording(false)
        takes.takes[1] = { track = 1, into = { scene = 0 } }
        fake.state("record.state", takes)
        assert(fake.sent_note(2, 96) == 5, "the recording slot pulses red without a clip")
        fake.clear()
        fake.note(0, 96, 127)
        local launched = fake.last("clip.launch")
        assert(launched.params.track == 1 and launched.params.scene == 0, "the pad launches, ending the take")
        "##,
    );
}

/// A step picked in one clip is cleared when another is selected, so a held Shift and an
/// encoder turn cannot edit the new clip at the old clip's step.
#[test]
fn a_clip_change_clears_the_selected_step() {
    let fake = started(4, 2, 8);
    fake.run(
        r##"
        local grid = fake.launcher(4, 2)
        fake.clip(grid, 1, 0, "#FF9A3C")
        local other = fake.clip(grid, 2, 0, "#4FC3F7")
        fake.state("project.launcher", grid)
        fake.state("project.selection", fake.selection(1, 8, "Utility", fake.clip_selection(101, 1, 4, "#FF9A3C")))
        fake.set_notes(101, {})
        fake.set_notes(201, {})
        fake.cc(6, 63, 127)
        fake.note(0, 112, 127)
        fake.note(0, 96, 127) -- Shift + step 1 in clip A
        fake.cc(6, 63, 0) -- leaving the editor would clear it anyway
        fake.cc(6, 63, 127)
        fake.note(0, 96, 127) -- select a step again
        fake.clear()
        fake.state("project.selection", fake.selection(2, 8, "Utility", fake.clip_selection(201, 2, 4, "#4FC3F7"), other))
        fake.clear()
        fake.cc(15, 21, 127) -- encoder 1 with Shift still down
        assert(#fake.commands_of("note.setVelocity") == 0, "the old step does not edit the new clip")
        "##,
    );
}

/// A resize counts the room left from the note's own beat, so a nudged note cannot be stored
/// past the clip's end.
#[test]
fn resizing_starts_from_the_notes_own_beat() {
    let fake = started(4, 2, 8);
    fake.run(
        r##"
        local grid = fake.launcher(4, 2)
        fake.clip(grid, 1, 0, "#FF9A3C")
        fake.state("project.launcher", grid)
        fake.state("project.selection", fake.selection(1, 8, "Utility", fake.clip_selection(101, 1, 4, "#FF9A3C")))
        fake.set_notes(101, { { id = 1, time = 3.8, length = 0.2, key = 60, velocity = 100, muted = false } })
        fake.cc(6, 63, 127)
        fake.note(0, 112, 127)
        fake.note(0, 119, 127) -- Shift + step 16, which holds beat 3.8
        fake.cc(6, 63, 0)
        fake.cc(6, 63, 127)
        fake.note(0, 119, 127)
        fake.clear()
        fake.cc(15, 22, 127) -- encoder 2: a whole step long
        local resized = fake.last("note.resize").params.length
        assert(math.abs(resized - 0.2) < 1e-9, "the note stops at the clip's end")
        "##,
    );
}

/// Feedback follows the input that sent the message: two connected controllers each get their
/// own lights.
#[test]
fn feedback_goes_to_the_output_paired_with_the_sending_input() {
    let fake = Fake::new(SCRIPT);
    fake.run(
        r##"
        fake.ports_all({ "Dev A DAW", "Dev B DAW" }, { "Dev A DAW", "Dev B DAW" })
        fake.state("project.launcher", fake.launcher(4, 2))
        fake.state("project.tracks", fake.tracks(4))
        fake.state("project.selection", fake.selection(1, 8, "Utility"))
        fake.state("launcher.state", fake.playback(false, 120, false))
        fake.state("project.info", fake.info(false, true, false))
        fake.clear()

        fake.message_from("Dev B DAW", suhina.midi.cc(6, 30, 1)) -- Mixer mode changes the button lights
        assert(#fake.sends > 0, "the mode report is answered")
        for _, send in ipairs(fake.sends) do
            assert(send.port == "Dev B DAW", "B's feedback goes to B, not " .. tostring(send.port))
        end
        fake.clear()
        fake.message_from("Dev A DAW", suhina.midi.cc(6, 30, 2)) -- Plugin mode
        for _, send in ipairs(fake.sends) do
            assert(send.port == "Dev A DAW", "A's feedback goes to A, not " .. tostring(send.port))
        end
        "##,
    );
}
