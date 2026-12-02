-- SPDX-License-Identifier: CC0-1.0
--
-- The Novation Launch Control 3 as a Suhina surface program, in the controller's DAW mode: DAW
-- Mixer (the upper encoders pan or send, the lower ones set the volume of a bank of eight
-- tracks) and DAW Control (the sixteen encoders turn the selected device's dials), the eight
-- buttons as Solo, Arm, Mute or Select (the Function button cycles them), Track < > and Page
-- up/down for the selection, the banks and the devices, and the screen showing what the
-- controls do.
--
-- Suhina's own, written from public documentation alone (the repository's clean-room rules):
-- Novation's public *Launch Control 3 Programmer's Reference Guide* v1.1 for the DAW mode
-- messages, the colours and the display, and Novation's public *Launch Control 3 User Guide*
-- v1.1 (the "Ableton Live" chapter) for what the controls do in a DAW. See README.md beside this
-- file. Suhina content: CC0-1.0.

local ID = "launch-control-3"
local NAME = "Launch Control 3"

-- Channels, counted from 0 as the bytes carry them: the encoders talk on channel 16, the
-- buttons on channel 1, the feature controls (Shift, the mode report) on channel 7.
local ENCODER_CHANNEL, BUTTON_CHANNEL, FEATURE_CHANNEL = 15, 0, 6

-- The DAW mode switch: note 12 on channel 16, velocity 127 on and 0 off.
local DAW_ON = string.char(0x9F, 0x0C, 0x7F)
local DAW_OFF = string.char(0x9F, 0x0C, 0x00)

-- The feature controls: the mode report and select (CC 30: 1 DAW Mixer, 2 DAW Control), Shift
-- (CC 63), and the two encoder rows' relative switch (CC 69 and 72).
local MODE_CC, SHIFT_CC, RELATIVE_ROW_1, RELATIVE_ROW_2 = 30, 63, 69, 72
local MODE_MIXER, MODE_CONTROL = 1, 2

-- The controls: sixteen encoders (relative CCs 77-92 report a turn, the absolute numbers
-- 13-28 address their lights and screens), eight buttons on CC 37-44, Function on CC 66,
-- Track right / left on CC 102 / 103, Page up / down on CC 106 / 107.
local ENCODERS, BUTTONS = 16, 8
local ENCODER_RELATIVE, ENCODER_ADDRESS, BUTTON_CC = 77, 13, 37
local FUNCTION_CC, TRACK_RIGHT, TRACK_LEFT, PAGE_UP, PAGE_DOWN = 66, 102, 103, 106, 107

-- The screens: the stationary display and each encoder's own pop-up.
local STATIONARY = 0x35
local STATIONARY_LAYOUT, ENCODER_LAYOUT = 0x02, 0x62

-- How many looks after a turn the script keeps counting from its own last value instead of the
-- session's: the session's answer trails a fast turn, and stepping from it would lose clicks.
local SETTLE = 12

-- What the subscriptions last reported.
local grid, strips, selection = nil, nil, nil
local kinds = {}

-- The output port, the mode the controller reports, Shift held, and the buttons' meaning.
local out = nil
local mode = MODE_MIXER
local shift_down = false
local BUTTON_MODES = { "solo", "arm", "mute", "select" }
local button_mode = 1
-- DAW Mixer's upper row: the pan, or one send of each track (the send index from 0).
local upper = "pan"
local send_index = 0
-- DAW Control: the bank of sixteen dials the encoders show.
local bank, bank_device = 0, nil
-- The first of the eight tracks the bank shows, among the Launcher's columns.
local track_offset = 0

-- What each light and screen line last had, so a refresh writes only what changed.
local leds, texts = {}, {}
-- A turn's own running value per control, while the session's answer trails it.
local pending = {}

local function is_nil(value)
    return value == nil or value == suhina.null
end

local function clamp(value, low, high)
    return math.max(low, math.min(high, value))
end

-- Messages --------------------------------------------------------------------------------

local function sysex(...)
    return suhina.midi.sysex(string.char(0x00, 0x20, 0x29, 0x02, 0x16, ...))
end

local function send(bytes)
    if out ~= nil then
        suhina.send(out, bytes)
    end
end

-- One light: a control's colour as red, green and blue from 0 to 255, by the RGB message. The
-- light takes the control's absolute address, also for an encoder that turns in relative mode.
local function light(address, r, g, b)
    local key = address
    local value = string.format("%d,%d,%d", r, g, b)
    if leds[key] == value then
        return
    end
    leds[key] = value
    send(sysex(0x01, 0x53, address, r >> 1, g >> 1, b >> 1))
end

-- Screen text is printable ASCII, cut to what a line shows.
local function ascii(text)
    text = tostring(text or ""):gsub("[^\32-\126]", "?")
    return text:sub(1, 18)
end

local function show(target, field, text)
    local key = target .. ":" .. field
    text = ascii(text)
    if texts[key] == text then
        return
    end
    texts[key] = text
    send(sysex(0x06, target, field, string.byte(text, 1, -1)))
end

-- Colours ---------------------------------------------------------------------------------

local WHITE = { 255, 255, 255 }
local BLUE = { 0, 80, 255 }
local YELLOW = { 255, 200, 0 }
local RED = { 255, 0, 0 }
local ORANGE = { 255, 100, 0 }
local SEND_COLORS = { { 255, 120, 0 }, { 0, 200, 255 }, { 200, 0, 255 }, { 0, 255, 100 } }

local function scaled(color, amount)
    return math.floor(color[1] * amount + 0.5), math.floor(color[2] * amount + 0.5), math.floor(color[3] * amount + 0.5)
end

local function hex_color(text)
    if type(text) ~= "string" or #text ~= 7 or text:sub(1, 1) ~= "#" then
        return nil
    end
    local r, g, b = tonumber(text:sub(2, 3), 16), tonumber(text:sub(4, 5), 16), tonumber(text:sub(6, 7), 16)
    if r == nil or g == nil or b == nil then
        return nil
    end
    return { r, g, b }
end

-- Tracks ----------------------------------------------------------------------------------

-- The Launcher column behind a button or encoder (0-7), in the bank.
local function column(index)
    if is_nil(grid) then
        return nil
    end
    return grid.tracks[track_offset + index + 1]
end

local function strip_of(index)
    local c = column(index)
    if c == nil or is_nil(strips) then
        return nil
    end
    for _, strip in ipairs(strips) do
        if strip.id == c.track then
            return strip
        end
    end
    return nil
end

-- A track's colour: `project.launcher` gives a clip its own colour or its track's, so the first
-- clip's stands for the track; white when the column has none.
local function track_color(c)
    if c ~= nil and type(c.slots) == "table" then
        for _, slot in ipairs(c.slots) do
            if not is_nil(slot.clip) then
                local color = hex_color(slot.color)
                if color ~= nil then
                    return color
                end
            end
        end
    end
    return WHITE
end

-- The bank follows the selection: a selected track outside the eight shown moves the bank to
-- the eight it is among.
local function follow_selection()
    if is_nil(grid) then
        track_offset = 0
        return
    end
    local most = math.max(0, #grid.tracks - BUTTONS)
    if not is_nil(selection) and not is_nil(selection.track) then
        for index, c in ipairs(grid.tracks) do
            if c.track == selection.track then
                local i = index - 1
                if i < track_offset or i >= track_offset + BUTTONS then
                    track_offset = math.floor(i / BUTTONS) * BUTTONS
                end
                break
            end
        end
    end
    track_offset = clamp(track_offset, 0, most)
end

local function send_count()
    local most = 0
    for index = 0, BUTTONS - 1 do
        local strip = strip_of(index)
        if strip ~= nil and type(strip.sends) == "table" and #strip.sends > most then
            most = #strip.sends
        end
    end
    return most
end

local function send_name(index)
    for i = 0, BUTTONS - 1 do
        local strip = strip_of(i)
        local s = strip ~= nil and type(strip.sends) == "table" and strip.sends[index + 1] or nil
        if s ~= nil and type(s.name) == "string" then
            return s.name
        end
    end
    return "Send " .. string.char(65 + index % 26)
end

-- Levels as a control's position from 0 to 1: the volume from silence (-60 dB) to +6 dB, a send
-- from silence to 0 dB, as the APC40's faders and rings scale them.
local function volume_position(db)
    if type(db) ~= "number" or db <= -60 then
        return 0
    end
    return clamp((db + 60) / 66, 0, 1)
end

local function volume_db(position)
    if position <= 0 then
        return "-inf"
    end
    return math.floor((-60 + position * 66) * 10 + 0.5) / 10
end

local function send_position(db)
    if type(db) ~= "number" or db <= -60 then
        return 0
    end
    return clamp((db + 60) / 60, 0, 1)
end

local function send_db(position)
    if position <= 0 then
        return "-inf"
    end
    return math.floor((-60 + position * 60) * 10 + 0.5) / 10
end

local function db_text(db)
    if type(db) ~= "number" then
        return "-inf dB"
    end
    return string.format("%.1f dB", db)
end

local function pan_text(pan)
    local percent = math.floor(math.abs(pan) * 50 + 0.5)
    if percent == 0 then
        return "C"
    elseif pan < 0 then
        return percent .. "L"
    end
    return percent .. "R"
end

-- The device ------------------------------------------------------------------------------

local function device()
    if is_nil(selection) or is_nil(selection.device) then
        return nil
    end
    return selection.device
end

local function is_dial(param)
    if not is_nil(param.kind) then
        return param.kind == "continuous" or param.kind == "integer"
    end
    return type(param.min) == "number" and type(param.max) == "number"
end

-- The device's dials in its panel's order: the reading's `dials` list when it has one, else its
-- continuous parameters in their own order.
local function dials()
    local d = device()
    if d == nil or is_nil(d.params) then
        return {}
    end
    local list = {}
    if not is_nil(d.dials) and #d.dials > 0 then
        local by_id = {}
        for _, param in ipairs(d.params) do
            by_id[tostring(param.id)] = param
        end
        for _, id in ipairs(d.dials) do
            local param = by_id[tostring(id)]
            if param ~= nil then
                list[#list + 1] = param
            end
        end
        return list
    end
    for _, param in ipairs(d.params) do
        if is_dial(param) then
            list[#list + 1] = param
        end
    end
    return list
end

local function last_bank(list)
    if #list == 0 then
        return 0
    end
    return math.floor((#list - 1) / ENCODERS)
end

-- A new device starts at its first bank.
local function sync_bank()
    local d = device()
    local key = nil
    if d ~= nil then
        key = tostring(selection.track) .. ":" .. tostring(d.path) .. "#" .. tostring(d.device_id)
    end
    if key ~= bank_device then
        bank_device = key
        bank = 0
    end
    bank = clamp(bank, 0, last_bank(dials()))
end

local function param_position(param)
    if type(param.normalized) == "number" then
        return clamp(param.normalized, 0, 1)
    end
    if type(param.min) == "number" and type(param.max) == "number" and type(param.value) == "number" and param.max > param.min then
        return clamp((param.value - param.min) / (param.max - param.min), 0, 1)
    end
    return 0
end

-- Turning ---------------------------------------------------------------------------------

-- The value a turn steps from: its own running value while the session's answer trails it,
-- else what the session reports.
local function base(key, reported)
    local p = pending[key]
    if p ~= nil and p.looks > 0 then
        return p.value
    end
    return reported
end

local function remember(key, value)
    pending[key] = { value = value, looks = SETTLE }
end

local function settle()
    for key, p in pairs(pending) do
        p.looks = p.looks - 1
        if p.looks <= 0 then
            pending[key] = nil
        end
    end
end

-- Lights and screens ------------------------------------------------------------------------

local function mode_text()
    if mode == MODE_CONTROL then
        return "Device"
    elseif mode == MODE_MIXER then
        if upper == "sends" then
            return "Mixer: " .. send_name(send_index)
        end
        return "Mixer: Pan"
    end
    return "Custom"
end

local function refresh_buttons()
    local selected = (not is_nil(selection)) and selection.track or nil
    for index = 0, BUTTONS - 1 do
        local address = BUTTON_CC + index
        local c = column(index)
        local strip = strip_of(index)
        if c == nil then
            light(address, 0, 0, 0)
        else
            local kind = BUTTON_MODES[button_mode]
            if kind == "solo" then
                light(address, scaled(BLUE, (strip ~= nil and strip.solo == true) and 1 or 0.15))
            elseif kind == "arm" then
                light(address, scaled(RED, (strip ~= nil and strip.armed == true) and 1 or 0.15))
            elseif kind == "mute" then
                -- Bright orange while the track is heard, dim yellow while it is muted.
                if strip ~= nil and strip.mute == true then
                    light(address, scaled(YELLOW, 0.15))
                else
                    light(address, scaled(ORANGE, 1))
                end
            else
                light(address, scaled(track_color(c), c.track == selected and 1 or 0.15))
            end
        end
    end
    -- Track and Page light where they lead somewhere.
    local tracks = is_nil(grid) and 0 or #grid.tracks
    local index = nil
    if not is_nil(grid) and not is_nil(selection) then
        for i, c in ipairs(grid.tracks) do
            if c.track == selection.track then
                index = i
            end
        end
    end
    light(TRACK_LEFT, scaled(WHITE, (index ~= nil and index > 1) and 1 or 0))
    light(TRACK_RIGHT, scaled(WHITE, (tracks > 0 and (index == nil or index < tracks)) and 1 or 0))
    local up, down = false, false
    if mode == MODE_CONTROL then
        local list = dials()
        up, down = bank > 0, bank < last_bank(list)
    elseif mode == MODE_MIXER and upper == "sends" then
        up, down = send_index > 0, send_index < send_count() - 1
    end
    light(PAGE_UP, scaled(WHITE, up and 1 or 0))
    light(PAGE_DOWN, scaled(WHITE, down and 1 or 0))
end

local function refresh_encoders()
    if mode == MODE_CONTROL then
        local list = dials()
        for index = 0, ENCODERS - 1 do
            local param = list[bank * ENCODERS + index + 1]
            if param ~= nil then
                light(ENCODER_ADDRESS + index, scaled(WHITE, 0.15 + 0.85 * param_position(param)))
            else
                light(ENCODER_ADDRESS + index, 0, 0, 0)
            end
        end
        return
    end
    if mode ~= MODE_MIXER then
        return
    end
    for index = 0, BUTTONS - 1 do
        local strip = strip_of(index)
        local c = column(index)
        -- The upper row: blue left of centre, dim white at the centre, yellow right of it; or
        -- the send's own colour, brighter for a louder send.
        if strip == nil then
            light(ENCODER_ADDRESS + index, 0, 0, 0)
            light(ENCODER_ADDRESS + 8 + index, 0, 0, 0)
        else
            if upper == "pan" then
                local pan = type(strip.pan) == "number" and strip.pan or 0
                if math.abs(pan) < 0.01 then
                    light(ENCODER_ADDRESS + index, scaled(WHITE, 0.2))
                elseif pan < 0 then
                    light(ENCODER_ADDRESS + index, scaled(BLUE, 0.3 + 0.7 * -pan))
                else
                    light(ENCODER_ADDRESS + index, scaled(YELLOW, 0.3 + 0.7 * pan))
                end
            else
                local s = type(strip.sends) == "table" and strip.sends[send_index + 1] or nil
                if s == nil then
                    light(ENCODER_ADDRESS + index, 0, 0, 0)
                else
                    local color = SEND_COLORS[send_index % #SEND_COLORS + 1]
                    light(ENCODER_ADDRESS + index, scaled(color, 0.15 + 0.85 * send_position(s.level_db)))
                end
            end
            -- The lower row: the track's colour, brighter for a louder track.
            light(ENCODER_ADDRESS + 8 + index, scaled(track_color(c), 0.15 + 0.85 * volume_position(strip.volume_db)))
        end
    end
end

local function refresh_screen()
    show(STATIONARY, 0, mode_text())
    show(STATIONARY, 1, (not is_nil(selection) and not is_nil(selection.track_name)) and selection.track_name or "")
    local d = device()
    if mode == MODE_CONTROL then
        local name = d ~= nil and not is_nil(d.name) and d.name or "No device"
        show(STATIONARY, 2, name .. " " .. (bank + 1) .. "/" .. (last_bank(dials()) + 1))
    else
        show(STATIONARY, 2, "Buttons: " .. BUTTON_MODES[button_mode])
    end
end

local function refresh()
    follow_selection()
    sync_bank()
    refresh_buttons()
    refresh_encoders()
    refresh_screen()
end

-- An encoder's pop-up: what it controls and the value it now has.
local function popup(index, owner, name, value)
    local target = ENCODER_ADDRESS + index
    show(target, 0, owner)
    show(target, 1, name)
    show(target, 2, value)
end

-- Turns -----------------------------------------------------------------------------------

local function turn_mixer(index, delta)
    local row = index < 8 and 1 or 2
    local strip = strip_of(index % 8)
    if strip == nil then
        return
    end
    local id = strip.id
    local owner = not is_nil(strip.name) and strip.name or ""
    if row == 2 then
        local key = "volume " .. id
        local position = clamp(base(key, volume_position(strip.volume_db)) + delta / 127, 0, 1)
        remember(key, position)
        local db = volume_db(position)
        suhina.command("track.setVolume", { tracks = { id }, db = db }, ID .. " volume " .. id)
        popup(index, owner, "Volume", db_text(db))
    elseif upper == "pan" then
        local key = "pan " .. id
        local pan = clamp(base(key, type(strip.pan) == "number" and strip.pan or 0) + delta / 64, -1, 1)
        remember(key, pan)
        suhina.command("track.setPan", { tracks = { id }, pan = pan }, ID .. " pan " .. id)
        popup(index, owner, "Pan", pan_text(pan))
    else
        local s = type(strip.sends) == "table" and strip.sends[send_index + 1] or nil
        if s == nil or is_nil(s["return"]) then
            return
        end
        local key = "send " .. id .. ":" .. send_index
        local position = clamp(base(key, send_position(s.level_db)) + delta / 127, 0, 1)
        remember(key, position)
        local db = send_db(position)
        suhina.command("track.setSend", { track = id, ["return"] = s["return"], level = db }, ID .. " send " .. id)
        popup(index, owner, send_name(send_index), db_text(db))
    end
end

local function turn_device(index, delta)
    local d = device()
    local param = dials()[bank * ENCODERS + index + 1]
    if d == nil or param == nil or type(param.min) ~= "number" or type(param.max) ~= "number" then
        return
    end
    local track = selection.track
    local key = "param " .. tostring(track) .. ":" .. tostring(d.path) .. ":" .. tostring(param.id)
    local position = clamp(base(key, param_position(param)) + delta / 127, 0, 1)
    remember(key, position)
    local args = { track = track, device = d.path, param = tostring(param.id) }
    local text
    if type(param.normalized) == "number" then
        args.normalized = position
        text = math.floor(position * 100 + 0.5) .. "%"
    else
        local value = param.min + position * (param.max - param.min)
        if type(param.steps) == "number" and param.steps > 0 then
            local step = (param.max - param.min) / param.steps
            value = param.min + math.floor((value - param.min) / step + 0.5) * step
        end
        args.value = value
        text = string.format("%.2f", value)
    end
    suhina.command("device.setParam", args, ID .. " device " .. key)
    popup(index, not is_nil(d.name) and d.name or "", not is_nil(param.name) and param.name or "", text)
end

-- Presses ---------------------------------------------------------------------------------

local function press_button(index)
    local c = column(index)
    if c == nil then
        return
    end
    local id = c.track
    local strip = strip_of(index)
    local kind = BUTTON_MODES[button_mode]
    if kind == "solo" then
        suhina.command("track.setSolo", { tracks = { id }, solo = not (strip ~= nil and strip.solo == true) })
    elseif kind == "arm" then
        suhina.command("track.setArm", { track = id, armed = not (strip ~= nil and strip.armed == true) })
    elseif kind == "mute" then
        suhina.command("track.setMute", { tracks = { id }, mute = not (strip ~= nil and strip.mute == true) })
    else
        suhina.command("track.select", { track = id })
    end
end

-- Shift + Track: eight tracks along the Launcher's columns at once.
local function jump_tracks(delta)
    if is_nil(grid) or #grid.tracks == 0 then
        return
    end
    local index = 0
    if not is_nil(selection) then
        for i, c in ipairs(grid.tracks) do
            if c.track == selection.track then
                index = i - 1
            end
        end
    end
    local target = clamp(index + delta, 0, #grid.tracks - 1)
    suhina.command("track.select", { track = grid.tracks[target + 1].track })
end

local function press_page(up)
    if mode == MODE_CONTROL then
        if shift_down then
            suhina.command(up and "device.selectPrevious" or "device.selectNext")
        elseif up and bank > 0 then
            bank = bank - 1
        elseif not up and bank < last_bank(dials()) then
            bank = bank + 1
        end
    elseif mode == MODE_MIXER then
        if shift_down then
            -- Shift + Page down takes the upper row to the sends, Shift + Page up back to pan.
            upper = up and "pan" or "sends"
            if upper == "sends" then
                send_index = clamp(send_index, 0, math.max(0, send_count() - 1))
            end
        elseif upper == "sends" then
            send_index = clamp(send_index + (up and -1 or 1), 0, math.max(0, send_count() - 1))
        end
    end
    refresh()
end

local function control_change(channel, controller, value)
    if channel == ENCODER_CHANNEL and controller >= ENCODER_RELATIVE and controller < ENCODER_RELATIVE + ENCODERS then
        local delta = value - 64
        if delta == 0 then
            return
        end
        local index = controller - ENCODER_RELATIVE
        if mode == MODE_MIXER then
            turn_mixer(index, delta)
        elseif mode == MODE_CONTROL then
            turn_device(index, delta)
        end
    elseif channel == FEATURE_CHANNEL and controller == SHIFT_CC then
        shift_down = value > 0
    elseif channel == FEATURE_CHANNEL and controller == MODE_CC then
        if value ~= mode then
            mode = value
            leds, texts = {}, {}
            refresh()
        end
    elseif channel == BUTTON_CHANNEL and value > 0 then
        if controller >= BUTTON_CC and controller < BUTTON_CC + BUTTONS then
            press_button(controller - BUTTON_CC)
        elseif controller == FUNCTION_CC then
            button_mode = button_mode % #BUTTON_MODES + 1
            refresh()
        elseif controller == TRACK_LEFT then
            if shift_down then
                jump_tracks(-BUTTONS)
            else
                suhina.command("track.selectPrevious")
            end
        elseif controller == TRACK_RIGHT then
            if shift_down then
                jump_tracks(BUTTONS)
            else
                suhina.command("track.selectNext")
            end
        elseif controller == PAGE_UP then
            press_page(true)
        elseif controller == PAGE_DOWN then
            press_page(false)
        end
    end
end

-- Handlers --------------------------------------------------------------------------------

suhina.on_port_message(function(bytes)
    local message = suhina.midi.parse(bytes)
    if message ~= nil and message.kind == "cc" then
        control_change(message.channel, message.controller, message.value)
    end
end)

suhina.on_state(function(token, value)
    local kind = kinds[token]
    if kind == "grid" then
        grid = value
    elseif kind == "strips" then
        strips = value
    elseif kind == "selection" then
        selection = value
    end
    settle()
    refresh()
end)

suhina.on_ports(function(inputs, outputs)
    out = outputs[1]
    leds, texts = {}, {}
    if out ~= nil then
        -- DAW mode, both encoder rows relative, DAW Mixer first, and the screens' layouts.
        send(DAW_ON)
        send(suhina.midi.cc(FEATURE_CHANNEL, RELATIVE_ROW_1, 127))
        send(suhina.midi.cc(FEATURE_CHANNEL, RELATIVE_ROW_2, 127))
        send(suhina.midi.cc(FEATURE_CHANNEL, MODE_CC, MODE_MIXER))
        mode = MODE_MIXER
        send(sysex(0x04, STATIONARY, STATIONARY_LAYOUT))
        for index = 0, ENCODERS - 1 do
            send(sysex(0x04, ENCODER_ADDRESS + index, ENCODER_LAYOUT))
        end
    end
    refresh()
end)

kinds[suhina.subscribe("project.launcher")] = "grid"
kinds[suhina.subscribe("project.tracks")] = "strips"
kinds[suhina.subscribe("project.selection")] = "selection"

-- The quit reset: every light dark, then the controller back out of DAW mode.
local quit_reset = {}
for address = ENCODER_ADDRESS, ENCODER_ADDRESS + ENCODERS - 1 do
    quit_reset[#quit_reset + 1] = sysex(0x01, 0x53, address, 0, 0, 0)
end
for _, address in ipairs({ 37, 38, 39, 40, 41, 42, 43, 44, TRACK_LEFT, TRACK_RIGHT, PAGE_UP, PAGE_DOWN }) do
    quit_reset[#quit_reset + 1] = sysex(0x01, 0x53, address, 0, 0, 0)
end
quit_reset[#quit_reset + 1] = DAW_OFF
suhina.quit_reset(quit_reset)
