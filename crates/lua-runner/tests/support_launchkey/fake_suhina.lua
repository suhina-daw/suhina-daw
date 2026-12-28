-- Copyright (C) 2026 The Suhina contributors
-- SPDX-License-Identifier: GPL-3.0-or-later
--
-- A stand-in for the runner's `suhina` table (docs/spec/surface-programs.md › The `suhina`
-- table), for the shipped Launchkey 61 MK4 script's tests: it records the commands and
-- send-backs the script makes, answers reads from a table the test fills, and lets the test
-- deliver a subscription's value by the reading command's id instead of by token.

local fake = {
    commands = {},
    sends = {},
    reads = {},
    notes = {},
    subscriptions = {},
    handlers = {},
    quit_reset = nil,
    failures = {},
}

suhina = { version = "test", null = setmetatable({}, { __name = "null" }) }

local function byte(value)
    assert(type(value) == "number" and value >= 0 and value <= 127 and value == math.floor(value), "a data byte is 0-127, got " .. tostring(value))
    return value
end

local function channel(value)
    assert(type(value) == "number" and value >= 0 and value <= 15, "a channel is 0-15, got " .. tostring(value))
    return value
end

suhina.midi = {
    note_on = function(ch, note, velocity)
        return string.char(0x90 + channel(ch), byte(note), byte(velocity))
    end,
    note_off = function(ch, note, velocity)
        return string.char(0x80 + channel(ch), byte(note), byte(velocity))
    end,
    cc = function(ch, controller, value)
        return string.char(0xB0 + channel(ch), byte(controller), byte(value))
    end,
    program = function(ch, program)
        return string.char(0xC0 + channel(ch), byte(program))
    end,
    pitch_bend = function(ch, value)
        return string.char(0xE0 + channel(ch), value & 0x7F, (value >> 7) & 0x7F)
    end,
    sysex = function(data)
        for i = 1, #data do
            byte(data:byte(i))
        end
        return "\xF0" .. data .. "\xF7"
    end,
    parse = function(bytes)
        local status, a, b = bytes:byte(1, 3)
        if status == nil then
            return nil
        end
        local kind = status & 0xF0
        local ch = status & 0x0F
        if kind == 0x80 and #bytes == 3 then
            return { kind = "note_off", channel = ch, note = a, velocity = b }
        elseif kind == 0x90 and #bytes == 3 then
            return { kind = "note_on", channel = ch, note = a, velocity = b }
        elseif kind == 0xB0 and #bytes == 3 then
            return { kind = "cc", channel = ch, controller = a, value = b }
        elseif kind == 0xE0 and #bytes == 3 then
            return { kind = "pitch_bend", channel = ch, value = a | (b << 7) }
        elseif status == 0xF0 and bytes:byte(#bytes) == 0xF7 then
            return { kind = "sysex", data = bytes:sub(2, #bytes - 1) }
        end
        return nil
    end,
}

function suhina.command(id, params, gesture)
    fake.commands[#fake.commands + 1] = { id = id, params = params or {}, gesture = gesture }
    if fake.failures[id] ~= nil then
        return false, fake.failures[id]
    end
    -- The engine's reading follows the command, as the real one does before the answer: a
    -- relative step can be tested across two clicks.
    local current = fake.reads["launcher.state"]
    if current ~= nil and params ~= nil then
        if id == "transport.setTempo" and type(params.bpm) == "number" then
            current.tempo_bpm = params.bpm
        elseif id == "transport.jump" and type(params.beats) == "number" then
            current.beat = params.beats
        elseif id == "transport.setPosition" and type(params.beats) == "number" then
            current.beat = params.beats
        end
    end
    return true, nil
end

function suhina.read(id, params)
    if id == "note.list" and params ~= nil then
        return fake.notes[params.clip] or {}, nil
    end
    local value = fake.reads[id]
    if value == nil then
        return nil, "no reading for " .. id
    end
    return value, nil
end

local next_token = 0
function suhina.subscribe(id, params)
    next_token = next_token + 1
    fake.subscriptions[next_token] = { id = id, params = params }
    return next_token
end

function suhina.unsubscribe(token)
    fake.subscriptions[token] = nil
end

function suhina.send(port, bytes)
    fake.sends[#fake.sends + 1] = { port = port, bytes = bytes }
    return true
end

function suhina.quit_reset(messages)
    fake.quit_reset = messages
    return true
end

for _, name in ipairs({ "port_message", "state", "ports", "tick" }) do
    suhina["on_" .. name] = function(handler)
        fake.handlers[name] = handler
    end
end

-- The test's side: deliver what Suhina would.

-- Delivers `value` to every live subscription of the reading command `id`.
function fake.state(id, value)
    local delivered = false
    for token, subscription in pairs(fake.subscriptions) do
        if subscription.id == id then
            fake.handlers.state(token, value)
            delivered = true
        end
    end
    assert(delivered, "the script does not subscribe to " .. id)
end

-- Opens the ports, one input and one output.
function fake.ports(input, output)
    fake.handlers.ports({ input }, { output })
end

-- Opens the claimed ports as the host gives them: lists of names.
function fake.ports_all(inputs, outputs)
    fake.handlers.ports(inputs, outputs)
end

-- The controller unplugged: no input or output port is left.
function fake.unplugged()
    fake.handlers.ports({}, {})
end

--- The host's heartbeat: the script's periodic work runs once.
function fake.tick()
    if fake.handlers.tick ~= nil then
        fake.handlers.tick()
    end
end

-- A message from the controller.
function fake.message(bytes, timestamp)
    fake.handlers.port_message(bytes, "in", timestamp or 0)
end

-- A message from a named claimed input.
function fake.message_from(port, bytes, timestamp)
    fake.handlers.port_message(bytes, port, timestamp or 0)
end

function fake.cc(ch, controller, value)
    fake.message(suhina.midi.cc(ch, controller, value))
end

function fake.note(ch, note, velocity)
    fake.message(suhina.midi.note_on(ch, note, velocity))
end

-- A press and its release.
function fake.press(ch, note)
    fake.note(ch, note, 127)
    fake.note(ch, note, 0)
end

-- Forgets what was recorded, so a check sees only what follows.
function fake.clear()
    fake.commands = {}
    fake.sends = {}
end

-- The commands with id `id`, oldest first.
function fake.commands_of(id)
    local found = {}
    for _, command in ipairs(fake.commands) do
        if command.id == id then
            found[#found + 1] = command
        end
    end
    return found
end

-- The last command with id `id`; fails when there is none.
function fake.last(id)
    local found = fake.commands_of(id)
    assert(#found > 0, "no " .. id .. " command was sent")
    return found[#found]
end

-- Whether the script sent exactly these bytes since the last clear.
function fake.sent(bytes)
    for _, send in ipairs(fake.sends) do
        if send.bytes == bytes then
            return true
        end
    end
    return false
end

-- The last value the script sent on a controller, or nil.
function fake.sent_cc(ch, controller)
    local value = nil
    for _, send in ipairs(fake.sends) do
        local status, number, data = send.bytes:byte(1, 3)
        if status == (0xB0 + ch) and number == controller and #send.bytes == 3 then
            value = data
        end
    end
    return value
end

-- The last velocity the script sent on a note, or nil.
function fake.sent_note(ch, note)
    local value = nil
    for _, send in ipairs(fake.sends) do
        local status, number, data = send.bytes:byte(1, 3)
        if status == (0x90 + ch) and number == note and #send.bytes == 3 then
            value = data
        end
    end
    return value
end

-- Readings shaped as the commands answer them, kept small: `n` tracks with ids 1..n and
-- `scenes` scenes with ids 100..100+scenes-1.
function fake.launcher(n, scenes)
    local grid = { scenes = {}, tracks = {} }
    for scene = 0, (scenes or 2) - 1 do
        grid.scenes[#grid.scenes + 1] = { scene = scene, scene_id = 100 + scene, name = "Scene " .. (scene + 1) }
    end
    for track = 1, n do
        local slots = {}
        for scene = 0, (scenes or 2) - 1 do
            slots[#slots + 1] = {
                scene = scene,
                scene_id = 100 + scene,
                clip = suhina.null,
                color = suhina.null,
                stop_button = true,
                enabled = true,
            }
        end
        grid.tracks[#grid.tracks + 1] = { track = track, track_name = "Track " .. track, slots = slots }
    end
    return grid
end

-- Puts a clip in one of `grid`'s slots, for the pad checks.
function fake.clip(grid, track, scene, color)
    local slot = grid.tracks[track].slots[scene + 1]
    slot.track = track
    slot.clip = "Clip " .. track .. "-" .. scene
    slot.id = track * 100 + scene + 1
    slot.kind = "notes"
    slot.color = color or "#00ff00"
    return slot
end

-- The notes of `clip`, as note.list gives them; a test sets them and delivers the state too.
function fake.set_notes(clip, notes)
    fake.notes[clip] = notes
end

function fake.tracks(n)
    local colors = { "#FF9A3C", "#F2D541", "#4FC3F7", "#B38BFF" }
    local strips = {}
    for track = 1, n do
        strips[#strips + 1] = {
            id = track,
            name = "Track " .. track,
            color = colors[(track - 1) % #colors + 1],
            role = "regular",
            volume_db = 0,
            pan = 0,
            mute = false,
            solo = false,
            armed = false,
            plays = "notes",
            sends = {
                { ["return"] = 50, name = "A-Reverb", level_db = -12 },
                { ["return"] = 51, name = "B-Delay", level_db = -12 },
            },
        }
    end
    return strips
end

-- A return track for the Sends page: the return list is the tracks whose role says so.
function fake.return_track(id, name)
    return {
        id = id,
        name = name,
        role = "return",
        volume_db = 0,
        pan = 0,
        mute = false,
        solo = false,
        armed = false,
        plays = "none",
        sends = {},
    }
end

-- A selection of `track` with a device of `count` continuous dials, ids p1..pN, at 0.5, and
-- optionally the selected clip `clip` (its id, length and colour) and Launcher slot `slot`.
function fake.selection(track, count, name, clip, slot)
    local params, dials = {}, {}
    for i = 1, count do
        params[i] = { id = "p" .. i, name = "Param " .. i, kind = "continuous", min = 0, max = 1, value = 0.5, normalized = 0.5 }
        dials[i] = "p" .. i
    end
    return {
        track = track,
        track_name = "Track " .. track,
        clip = clip or suhina.null,
        slot = slot or suhina.null,
        device = {
            path = 0,
            device_id = 7000 + track,
            name = name or "Device",
            kind = "builtin",
            enabled = true,
            params = params,
            dials = dials,
        },
    }
end

-- A selected empty Launcher slot, as project.selection gives it.
function fake.empty_slot(track, scene)
    return { track = track, scene = scene, clip = suhina.null }
end

-- What project.selection gives for a clip: its id, track, kind, length, colour and slot.
function fake.clip_selection(id, track, length, color)
    return {
        id = id,
        track = track,
        name = "Clip",
        kind = "notes",
        length = length or 4,
        color = color or "#00ff00",
        scene = 0,
        index = suhina.null,
    }
end

-- A launcher state: `playing` maps a 1-based track index to { scene = n, queued = n? }.
function fake.playback(running, tempo, metronome, playing)
    local state = {
        running = running,
        tempo_bpm = tempo,
        metronome = metronome,
        beat = 0,
        position = "1.1",
        start_beat = 0,
        time_signature = "4/4",
        follows_tempo_map = true,
        tracks = {},
    }
    for track = 1, 16 do
        local entry = { track = track, playing = suhina.null, queued = suhina.null, plays_arrangement = true }
        local slot = playing and playing[track]
        if slot ~= nil then
            entry.playing = { scene = slot.scene, scene_id = 100 + slot.scene, clip = "Clip" }
            if slot.queued ~= nil then
                entry.queued = { scene = slot.queued, scene_id = 100 + slot.queued, clip = "Clip" }
            end
        end
        state.tracks[track] = entry
    end
    return state
end

function fake.recording(on)
    return { arrangement = on, takes = {} }
end

function fake.info(loop_enabled, can_undo, can_redo, capture_notes)
    return {
        project_id = 1,
        time_signature = "4/4",
        view = "session",
        loop = { enabled = loop_enabled, start = 0, ["end"] = 4 },
        can_undo = can_undo,
        can_redo = can_redo,
        capture_notes = capture_notes or 0,
        last_keys = {},
        last_key_at = 0,
        default_scale = suhina.null,
    }
end

return fake
