-- The Launchkey 61 MK4 as a Suhina surface program: the 2x8 pad grid as a clip launcher or the
-- selected clip's 16-step sequencer, the pad bank and Scene Launch buttons, the Function
-- button's lower-row pages, the eight faders and their buttons, the ninth fader and its button,
-- the Track buttons and Shift banking, the eight encoders in Plugin, Mixer, Sends and Transport
-- modes, the transport and workflow buttons, and feedback on every LED.
--
-- Suhina's own, written from public documentation alone (the repository's clean-room rules):
-- Novation's public *Launchkey MK4 Programmer's Reference Guide*, Version 3.0, for the DAW mode
-- handshake, the Control Change map, the pad notes and color channels, the color palette and
-- the mode reports; and the public *Launchkey 61 User Guide* for the layout and the meanings of
-- the controls. See README.md beside this file. Suhina content: CC0-1.0.
-- SPDX-License-Identifier: CC0-1.0

local TRACKS = 8
local SCENES = 2

-- The pad notes of the DAW layout: the upper row 96-103, the lower 112-119, on MIDI channel 1
-- (the protocol document's Figure 3/4). A pad's color is the same note on channel 1 for a
-- stationary color, channel 2 for a flashing one and channel 3 for a pulsing one.
local PAD_TOP = 96
local PAD_BOTTOM = 112
local PAD_STATIC, PAD_FLASH, PAD_PULSE = 0, 1, 2

-- MIDI channels, zero-based: the controller's buttons report on channel 1 (status B0h, the same
-- channel their LEDs take); the encoders and faders on channel 16 (status BFh); the Shift button
-- and the mode reports on channel 7 (status B6h).
local CHANNEL_BUTTONS = 0
local CHANNEL_ANALOG = 15
local CHANNEL_FEATURE = 6
local CHANNEL_LED = 0

-- The faders, their buttons and the encoders, as the protocol document numbers them on the DAW
-- port. The ninth fader and its button are the main output and the fader-button mode.
local FADER_FIRST = 5
local FADER_MAIN = 13
local FADER_BUTTON_FIRST = 37
local FADER_BUTTON_MAIN = 45
local ENCODER_FIRST = 21
local ENCODER_LAST = 28
-- In Transport mode the encoders report relatively on CC 85-92.
local TRANSPORT_FIRST = 85
local TRANSPORT_LAST = 92

-- The buttons' Control Changes (the protocol document, Figure 3/4). Shift, pad mode, encoder
-- mode and fader mode come on channel 7 as feature changes.
local SHIFT_CC = 63
local PAD_MODE_CC = 29
local ENCODER_MODE_CC = 30
local FADER_MODE_CC = 31
local PLAY, STOP, RECORD, LOOP = 115, 116, 117, 118
local CAPTURE, QUANTISE, METRONOME, UNDO = 74, 75, 76, 77
local TRACK_PREVIOUS, TRACK_NEXT = 103, 102
-- While Shift is held, the Launchkey sends these instead of 103/102.
local TRACK_PREVIOUS_SHIFTED, TRACK_NEXT_SHIFTED = 109, 108
local ENCODER_UP, ENCODER_DOWN = 51, 52
local PAD_UP, PAD_DOWN = 106, 107
local SCENE_LAUNCH, FUNCTION = 104, 105

-- The modes' values in the protocol document.
local PAD_DAW = 2
local ENCODER_MIXER, ENCODER_PLUGIN, ENCODER_SENDS, ENCODER_TRANSPORT = 1, 2, 4, 5
local FADER_VOLUME = 1

-- Enable and disable DAW mode: note 12 on channel 16, as the document prescribes. The mode
-- lasts until the device is powered off, so it goes out whenever the DAW ports are (re)opened,
-- and the quit reset leaves it before the output closes.
local DAW_MODE_ON = string.char(0x9F, 0x0C, 0x7F)
local DAW_MODE_OFF = string.char(0x9F, 0x0C, 0x00)

-- The color palette's indices (the protocol document's color table): off, the greys, white,
-- reds, orange, yellows, green and blue, in the bright and dim variants the surface uses.
local OFF, WHITE_DIM, DIM, WHITE = 0, 1, 2, 3
local RED, DIM_RED = 5, 7
local ORANGE = 9
local YELLOW, DIM_YELLOW = 13, 15
local GREEN = 21
local CYAN = 37
local BLUE, DIM_BLUE = 41, 43
local PURPLE = 49

-- The lower pad row's pages, cycled by Function: clip launching, stop, mute and solo.
local PAGE_CLIP, PAGE_STOP, PAGE_MUTE, PAGE_SOLO = "clip", "stop", "mute", "solo"

-- The pads' two views: the clip launcher ("clip"), and the selected clip's 16-step sequencer
-- ("sequencer") that Shift + the DAW pad (the bottom-left pad, pad 9) switches to and back. The sequencer's
-- state and step size live together in one table, so the script stays under Lua's local limit.
local seq = {
    mode = "clip",
    current = nil,
    notes = nil,
    page = 0,
    token = nil,
    requested = nil,
    viewed = nil,
    last_toggle_at = nil,
    -- The step Shift + a pad selected for the note editor, the step copied with Function, and
    -- whether the Scene Launch button is showing the clip select page.
    edit_step = nil,
    copied = nil,
    selecting = false,
    -- The step grid's place in `GRIDS`: 1/16 first, then 1/8, 1/4 and 1/2, and whether
    -- Function is held for the duplicate and grid commands.
    grid = 1,
    function_down = false,
    -- Ticks left to repaint the Drum page after it opens, for a reading that arrived late.
    drum_repaint = 0,
    -- The project scale last sent to the device, so an unchanged one is not sent again.
    scale_key = nil,
    -- The Drum layout: the mode values the device reports, the MIDI channel the DAW-controlled
    -- pads report on, and the LED indices of their two rows (Programmer's Reference, page 12).
    PAD_DRUM = 1,
    PAD_DRUM_DAW = 15,
    DRUM_CHANNEL = 9,
    DRUM_TOP = { 0x28, 0x29, 0x2A, 0x2B, 0x30, 0x31, 0x32, 0x33 },
    DRUM_BOTTOM = { 0x24, 0x25, 0x26, 0x27, 0x2C, 0x2D, 0x2E, 0x2F },
    -- The same physical pads' DAW LED indices, for the custom-RGB SysEx where the device
    -- addresses the pads that way in either layout.
    DRUM_DAW = {
        [0x28] = 96, [0x29] = 97, [0x2A] = 98, [0x2B] = 99,
        [0x30] = 100, [0x31] = 101, [0x32] = 102, [0x33] = 103,
        [0x24] = 112, [0x25] = 113, [0x26] = 114, [0x27] = 115,
        [0x2C] = 116, [0x2D] = 117, [0x2E] = 118, [0x2F] = 119,
    },
    -- The palette's teal, magenta and pink, beside the greys and brights the module names.
    TEAL = 22,
    MAGENTA = 53,
    PINK = 54,
    -- The device's scale roots and the seven types whose values the user guide's first column
    -- gives; the device's scale switch itself is left to the player.
    SCALE_ROOTS = {
        C = 0, ["C#"] = 1, D = 2, ["D#"] = 3, E = 4, F = 5,
        ["F#"] = 6, G = 7, ["G#"] = 8, A = 9, ["A#"] = 10, B = 11,
    },
    SCALE_TYPES = {
        major = 1, minor = 2, dorian = 3, mixolydian = 4,
        lydian = 5, phrygian = 6, locrian = 7,
    },
    slot_key = nil,
    creating = nil,
    create_failed = nil,
    create_on_open = nil,
    -- The step a pad asked for while its blank slot was making a clip: once the clip is
    -- selected, the step is written into it.
    pending = nil,
    STEPS = 16,
    STEP_BEATS = 0.25,
    DEFAULT_KEY = 60,
    -- The device's two name fields for its own pad-mode display: the DAW layout's and the
    -- Drum layout's (the protocol's targets 22h and 23h).
    SCREEN_PAD_NAME = 0x22,
    SCREEN_DRUM_NAME = 0x23,
}
seq.STEP_PAGE_BEATS = seq.STEPS * seq.STEP_BEATS
-- The step sizes Function + Pad Down cycles through, in content beats.
seq.GRIDS = { { beats = 0.25, name = "1/16" }, { beats = 0.5, name = "1/8" }, { beats = 1, name = "1/4" }, { beats = 2, name = "1/2" } }

-- The Transport encoder mode's last readouts: the zoom's direction and the marker it jumped
-- to. They stay on the encoder screens until the next turn.
local transport = {
    zoom_h = "", zoom_v = "", marker = "", last_stop_at = nil, device_popup = false,
    -- The selected track the window last followed, so a grid update from another edit does not
    -- pull a manually banked window back to the selection.
    followed_track = nil, followed_index = nil,
    -- The scrub's own place: a seek is queued before the monitor shows it, so a second detent
    -- that still reads the old beat continues from the first one's target.
    scrub_seen = nil, scrub_pending = nil,
}

-- The screen's SysEx: a two-line name/value display on the stationary screen (which returns
-- after a control's temporary display) and on the global temporary screen (shown on a
-- selection change).
local SCREEN_STATIONARY = 0x20
local SCREEN_GLOBAL = 0x21
local SCREEN_CONFIGURE = 0x04
local SCREEN_TEXT = 0x06
local SCREEN_NAME_VALUE = 0x01
local SCREEN_THREE_LINE = 0x02
local SCREEN_AUTO = 0x60
local SCREEN_TRIGGER = 0x7F
local SCREEN_CANCEL = 0x00
-- The contextual displays of the eight encoders: a CC's own index is its temp display.
local ENCODER_SCREEN_FIRST = 0x15
local ENCODER_SCREEN_LAST = 0x1C

-- What the subscriptions last reported.
local grid, state, strips, selection, record_state, info = nil, nil, nil, nil, nil, nil

-- The first track and scene the 2x8 window shows. The pad grid, the faders and the encoders all
-- follow the track bank; Shift + Track moves it by eight, and the selection keeps its track in
-- view. Pad Bank moves the scene window by two.
local track_offset, scene_offset = 0, 0
-- The controller's ports and the window: whether its DAW ports are open (the outline goes
-- while it is unplugged), the output feedback goes to, the window last reported so a box
-- follows it without a command on every look, and the claimed names, so feedback can go to the
-- output paired with the input that sent a message when two devices are connected.
local surface = { open = false, out = nil, reported = nil, project = nil, inputs = {}, outputs = {} }

-- The output that belongs to an input port: the same name for the DAW pair, or the
-- MIDIIN2/MIDIOUT2 and In/Out pairings the manifest names; the first output when there is no
-- match.
local function paired_output(port)
    if type(port) ~= "string" then
        return surface.outputs[1]
    end
    local lower = port:lower()
    local wanted = {
        lower,
        lower:gsub("midiin", "midiout", 1),
        lower:gsub("in$", "out"),
        lower:gsub("input$", "output"),
    }
    for _, name in ipairs(surface.outputs) do
        local other = name:lower()
        for _, candidate in ipairs(wanted) do
            if other == candidate then
                return name
            end
        end
    end
    return surface.outputs[1]
end

-- The device's modes, as its reports give them. They start at the values the DAW mode sets on
-- the device; a user's change on the surface arrives on channel 7.
local pad_mode = PAD_DAW
local encoder_mode = "plugin"
local fader_mode = "volume"
-- The lower row's page, the encoder mode's page, and the current send in Sends mode.
local page = PAGE_CLIP
local mixer_page = 0
local send_index = 0
-- What the pads' sequencer shows is in `seq` above: the mode, the clip (id, track, length and
-- color), the note list the subscription last gave, the first step of the page, and the tokens
-- and guards around them.
-- The bank of eight device dials the encoders show.
local bank = 0
local bank_device = nil
-- Whether the fader buttons arm tracks or select them.
local fader_mode_buttons = "arm"
-- Shift is held while its button is down; Function's is in `seq` with the sequencer's state.
local shift_down = false

-- What each LED last had, so a refresh writes only what changed: pads by note, buttons by
-- controller.
local leds = {}
-- The screen's last name and value, so a refresh writes the text only when it changes; the
-- selected track it last popped up for; and the per-encoder three-line screens by target.
local screen_cache = nil
local screen_selected_track = nil
local screen_encoder_cache = {}

-- The subscriptions, by the token each returned.
local kinds = {}

-- Defined with the state handlers below, and named here because the mode and button handlers
-- call them before their bodies appear.
local refresh

-- JSON null crosses as suhina.null, which is neither nil nor false.
local function is_nil(value)
    return value == nil or value == suhina.null
end

local function send(bytes)
    if surface.out ~= nil then
        suhina.send(surface.out, bytes)
    end
end

-- A pad's LED: the color is the note on the channel its mode names. A change of mode first
-- clears the old channel, so a pulsing pad does not keep a stationary color underneath.
local function pad_led(note, mode, color)
    local key = "p" .. note
    local previous = leds[key]
    if previous ~= nil and previous.mode ~= mode then
        send(suhina.midi.note_on(previous.mode, note, 0))
    end
    local was_rgb = previous ~= nil and previous.rgb ~= nil
    if previous == nil or previous.mode ~= mode or previous.color ~= color or was_rgb then
        send(suhina.midi.note_on(mode, note, color))
        leds[key] = { mode = mode, color = color }
    end
end

-- A pad's exact RGB color through the protocol's custom-color SysEx. The device's palette is
-- 128 fixed LEDs; a DAW track's color is not one of them, so an available clip's pad takes the
-- exact color, and the pulse/flash states keep the palette's green, yellow or red over it.
local function pad_rgb(note, r, g, b)
    local key = "p" .. note
    local previous = leds[key]
    local r7 = math.floor(r * 127 / 255 + 0.5)
    local g7 = math.floor(g * 127 / 255 + 0.5)
    local b7 = math.floor(b * 127 / 255 + 0.5)
    local rgb = r7 .. ":" .. g7 .. ":" .. b7
    if previous ~= nil and previous.rgb == rgb then
        return
    end
    -- A pulsing or flashing color would keep animating over the new static color.
    if previous ~= nil and previous.mode ~= PAD_STATIC then
        send(suhina.midi.note_on(previous.mode, note, 0))
    end
    send(suhina.midi.sysex(string.char(0x00, 0x20, 0x29, 0x02, 0x14, 0x01, 0x43, note, r7, g7, b7)))
    leds[key] = { mode = PAD_STATIC, color = 0, rgb = rgb }
end

-- A button's LED: a color from the palette, at its Control Change on channel 1.
local function button_led(controller, color)
    local key = "c" .. controller
    if leds[key] == color then
        return
    end
    leds[key] = color
    send(suhina.midi.cc(CHANNEL_LED, controller, color))
end

-- The Launchkey's screen: a configure or trigger command, or a text field. The two-line
-- name/value arrangement is all the track display needs.
local function screen_message(command, target, value, text)
    local data = string.char(0x00, 0x20, 0x29, 0x02, 0x14, command, target, value)
    if text ~= nil then
        data = data .. text
    end
    return suhina.midi.sysex(data)
end

local function screen_configure(target, arrangement, auto)
    local config = arrangement
    if auto ~= false then
        config = SCREEN_AUTO | arrangement
    end
    send(screen_message(SCREEN_CONFIGURE, target, config, nil))
end

local function screen_set(target, field, text)
    send(screen_message(SCREEN_TEXT, target, field, text))
end

local function screen_trigger(target)
    send(screen_message(SCREEN_CONFIGURE, target, SCREEN_TRIGGER, nil))
end

-- Printable ASCII within the screen's field width; a non-ASCII byte is left out rather than
-- shown as a broken glyph.
local function screen_text(text, cap)
    if type(text) ~= "string" then
        return ""
    end
    local out = {}
    for index = 1, #text do
        local byte = text:byte(index)
        if byte >= 0x20 and byte <= 0x7E then
            out[#out + 1] = string.char(byte)
        elseif byte == 0x09 then
            out[#out + 1] = " "
        end
        if #out >= cap then
            break
        end
    end
    return table.concat(out)
end

-- A short notice on the global screen: a page change, or why a press did nothing.
function transport.say(title, text)
    screen_set(SCREEN_GLOBAL, 0, screen_text(title, 16))
    screen_set(SCREEN_GLOBAL, 1, screen_text(text, 16))
    screen_trigger(SCREEN_GLOBAL)
end

function transport.error(text)
    transport.say("Suhina", tostring(text or "failed"))
end

-- The names a panel and a screen share, shortened to the row the device gives them.
local PARAM_ABBREVIATIONS = {
    frequency = "Freq",
    resonance = "Reso",
    threshold = "Thresh",
    release = "Rel",
    attack = "Att",
    amount = "Amt",
    feedback = "Fdbk",
    sustain = "Sust",
    saturation = "Sat",
    temperature = "Temp",
    algorithm = "Algo",
    harmonics = "Harm",
    character = "Char",
    balance = "Bal",
    volume = "Vol",
    compressor = "Comp",
    equalizer = "EQ",
    highpass = "HP",
    lowpass = "LP",
}

local function param_name(param)
    local name = param.name
    if type(name) ~= "string" or name == "" then
        name = tostring(param.id)
    end
    local short = PARAM_ABBREVIATIONS[name:lower()]
    if short ~= nil then
        return short
    end
    return screen_text(name, 16)
end

local function param_value(param)
    local value = param.value
    if type(value) ~= "number" then
        return ""
    end
    local unit = param.unit
    if type(unit) ~= "string" then
        unit = ""
    end
    if unit == "Hz" then
        if math.abs(value) >= 1000 then
            return string.format("%.1f kHz", value / 1000)
        end
        return string.format("%.0f Hz", value)
    elseif unit == "dB" then
        return string.format("%.1f dB", value)
    elseif unit == "%" then
        return string.format("%.0f%%", value)
    elseif unit == "s" then
        if math.abs(value) < 1 then
            return string.format("%.0f ms", value * 1000)
        end
        return string.format("%.2f s", value)
    elseif unit ~= "" then
        return string.format("%.2f %s", value, unit)
    end
    return string.format("%.2f", value)
end

local function db_text(db)
    if type(db) ~= "number" or db <= -150 then
        return "-inf dB"
    end
    return string.format("%.1f dB", db)
end

local function pan_text(pan)
    if type(pan) ~= "number" then
        return ""
    end
    return string.format("%.2f", pan)
end

-- One encoder's three-line contextual screen: the track's name, the parameter's short name and
-- its value. The device shows it when the encoder turns (the display's auto trigger).
local function screen_encoder(index, title, name, value)
    local target = ENCODER_SCREEN_FIRST + index
    title = screen_text(title, 16)
    name = screen_text(name, 16)
    value = screen_text(value, 16)
    local key = title .. "\0" .. name .. "\0" .. value
    if screen_encoder_cache[target] == key then
        return
    end
    screen_encoder_cache[target] = key
    screen_set(target, 0, title)
    screen_set(target, 1, name)
    screen_set(target, 2, value)
end

-- The window's first track and scene, and the grid's limits.
local function max_track_offset()
    if is_nil(grid) then
        return 0
    end
    return math.max(0, #grid.tracks - TRACKS)
end

local function max_scene_offset()
    if is_nil(grid) then
        return 0
    end
    return math.max(0, #grid.scenes - SCENES)
end

local function clamp_window()
    track_offset = math.max(0, math.min(track_offset, max_track_offset()))
    scene_offset = math.max(0, math.min(scene_offset, max_scene_offset()))
end

-- The project track and scene behind a column or pad.
local function column_at(track)
    if is_nil(grid) then
        return nil
    end
    return grid.tracks[track_offset + track + 1]
end

local function track_id(track)
    local column = column_at(track)
    if column == nil or is_nil(column.track) then
        return nil
    end
    return column.track
end

local function window_scene(scene)
    return scene_offset + scene
end

local function slot_at(track, scene)
    local column = column_at(track)
    if column == nil then
        return nil
    end
    return column.slots[window_scene(scene) + 1]
end

local function scene_row(scene)
    if is_nil(grid) then
        return nil
    end
    return grid.scenes[window_scene(scene) + 1]
end

-- The launcher state of a column, by the track's id (the columns and the state list follow the
-- same order, but a group or a moved track must not put another track under a pad).
local function state_at(track)
    if is_nil(state) or is_nil(state.tracks) then
        return nil
    end
    local id = track_id(track)
    local entry = state.tracks[track_offset + track + 1]
    if id == nil then
        return entry
    end
    if entry ~= nil and (is_nil(entry.track) or entry.track == id) then
        return entry
    end
    for index = 1, #state.tracks do
        if state.tracks[index].track == id then
            return state.tracks[index]
        end
    end
    return nil
end

local function playing_scene(track)
    local entry = state_at(track)
    if entry == nil or is_nil(entry.playing) then
        return nil
    end
    return entry.playing.scene
end

local function queued_scene(track)
    local entry = state_at(track)
    if entry == nil or is_nil(entry.queued) or type(entry.queued) ~= "table" then
        return nil
    end
    return entry.queued.scene
end

-- The playing and queued scene of a track by its id, wherever the bank is: the sequencer's
-- selected clip need not be in the eight-track window's first column.
function seq.state_entry(id)
    if id == nil or is_nil(state) or is_nil(state.tracks) then
        return nil
    end
    for index = 1, #state.tracks do
        if state.tracks[index].track == id then
            return state.tracks[index]
        end
    end
    return nil
end

function seq.playing_scene(id)
    local entry = seq.state_entry(id)
    if entry == nil or is_nil(entry.playing) then
        return nil
    end
    return entry.playing.scene
end

function seq.queued_scene(id)
    local entry = seq.state_entry(id)
    if entry == nil or is_nil(entry.queued) or type(entry.queued) ~= "table" then
        return nil
    end
    return entry.queued.scene
end

local function scene_playing(scene)
    local target = window_scene(scene)
    if is_nil(state) or is_nil(state.tracks) then
        return false
    end
    for _, entry in ipairs(state.tracks) do
        if not is_nil(entry.playing) and entry.playing.scene == target then
            return true
        end
    end
    return false
end

local function scene_has_clips(scene)
    if is_nil(grid) then
        return false
    end
    local target = window_scene(scene)
    for _, column in ipairs(grid.tracks) do
        local slot = column.slots[target + 1]
        if slot ~= nil and not is_nil(slot.clip) then
            return true
        end
    end
    return false
end

local function strip_by_id(id)
    if id == nil or is_nil(strips) then
        return nil
    end
    for index = 1, #strips do
        if strips[index].id == id then
            return strips[index]
        end
    end
    return nil
end

local function strip_of(track)
    return strip_by_id(track_id(track))
end

-- Whether the take in a Launcher slot is recording, by the slot's own scene number: the
-- selection gives that, while a pad press is in the window's scenes.
function transport.slot_take(track, scene)
    if record_state == nil or type(record_state.takes) ~= "table" then
        return false
    end
    for _, take in ipairs(record_state.takes) do
        if take.track == track and type(take.into) == "table" and take.into.scene == scene then
            return true
        end
    end
    return false
end

-- Whether a slot's take is recording, so the pad pulses red and a second press ends it.
local function slot_recording(track, scene)
    local id = track_id(track)
    if id == nil or record_state == nil or type(record_state.takes) ~= "table" then
        return false
    end
    local target = window_scene(scene)
    for _, take in ipairs(record_state.takes) do
        if take.track == id and type(take.into) == "table" and take.into.scene == target then
            return true
        end
    end
    return false
end

-- A #rrggbb color as its three 0-255 numbers, or nil for anything else.
local function color_rgb(text)
    if type(text) ~= "string" or #text ~= 7 or text:sub(1, 1) ~= "#" then
        return nil
    end
    local r = tonumber(text:sub(2, 3), 16)
    local g = tonumber(text:sub(4, 5), 16)
    local b = tonumber(text:sub(6, 7), 16)
    if r == nil or g == nil or b == nil then
        return nil
    end
    return r, g, b
end

-- A #rrggbb color snapped to one of the palette's families, for a pad whose custom color the
-- device cannot take (a color it does not read, or a disabled slot).
local function nearest_color(text)
    local r, g, b = color_rgb(text)
    if r == nil then
        return DIM
    end
    local brightest = math.max(r, g, b)
    if brightest < 32 then
        return DIM
    end
    -- Orange and yellow come before red: an orange has a lot of green beside its red, while
    -- the palette's red does not. Pink, purple and teal sit on the same "more than one channel"
    -- boundary as blue and cyan, and are checked before them.
    if r > b * 1.4 and g > b * 1.2 then
        if g > r * 0.85 then
            return YELLOW
        end
        return ORANGE
    elseif b > g * 1.15 and r > b * 1.2 and r > g * 1.3 then
        return seq.PINK
    elseif r > g * 1.4 and r > b * 1.4 then
        return RED
    elseif g > r * 1.2 and b > r * 1.2 then
        if b > g * 1.1 then
            return CYAN
        elseif g > b * 1.3 then
            return GREEN
        end
        return seq.TEAL
    elseif g > r * 1.3 and g > b * 1.3 then
        return GREEN
    elseif r > g * 1.15 and b > g * 1.2 then
        if r > b * 0.85 and b > r * 0.85 then
            return seq.MAGENTA
        end
        return PURPLE
    elseif b > r * 1.3 and b > g * 1.3 then
        return BLUE
    end
    return WHITE
end

-- The palette matcher, named for the tests that check the color families.
seq.nearest_color = nearest_color

-- The lower row's pads: their page's meaning and color.
local function lower_pad(track, note)
    local id = track_id(track)
    if id == nil then
        pad_led(note, PAD_STATIC, OFF)
        return
    end
    local strip = strip_of(track)
    if page == PAGE_STOP then
        pad_led(note, PAD_STATIC, playing_scene(track) ~= nil and RED or DIM_RED)
    elseif page == PAGE_MUTE then
        pad_led(note, PAD_STATIC, (strip ~= nil and strip.mute == true) and DIM_YELLOW or YELLOW)
    elseif page == PAGE_SOLO then
        pad_led(note, PAD_STATIC, (strip ~= nil and strip.solo == true) and BLUE or DIM_BLUE)
    end
end

local function clip_pad(track, scene, note)
    local slot = slot_at(track, scene)
    -- A take records into the slot before its clip exists: its pulse comes first, and an
    -- empty slot with no take stays dark.
    if slot_recording(track, scene) then
        pad_led(note, PAD_PULSE, RED)
        return
    end
    if slot == nil or is_nil(slot.clip) then
        pad_led(note, PAD_STATIC, OFF)
        return
    end
    local target = window_scene(scene)
    if playing_scene(track) == target then
        pad_led(note, PAD_PULSE, GREEN)
    elseif queued_scene(track) == target then
        -- A queued clip blinks on the beat: bright on even beats, dark on odd ones, so the
        -- flash lines up with what is heard rather than the device's own rate.
        local beat = (not is_nil(state) and type(state.beat) == "number") and state.beat or 0
        pad_led(note, PAD_STATIC, (math.floor(beat) % 2 == 0) and GREEN or OFF)
    elseif slot.enabled == false then
        pad_led(note, PAD_STATIC, DIM)
    else
        local r, g, b = color_rgb(slot.color)
        if r ~= nil then
            pad_rgb(note, r, g, b)
        else
            pad_led(note, PAD_STATIC, nearest_color(slot.color))
        end
    end
end

local function clear_pads()
    for track = 0, TRACKS - 1 do
        pad_led(PAD_TOP + track, PAD_STATIC, OFF)
        pad_led(PAD_BOTTOM + track, PAD_STATIC, OFF)
    end
end

-- Every pad on all three color channels, for a port opening: the device may still carry a
-- pulsing or flashing light from the process before, and a static write does not clear those
-- channels.
local function reset_pads()
    for track = 0, TRACKS - 1 do
        for mode = PAD_STATIC, PAD_PULSE do
            send(suhina.midi.note_on(mode, PAD_TOP + track, 0))
            send(suhina.midi.note_on(mode, PAD_BOTTOM + track, 0))
        end
    end
end

local function draw_pads()
    if seq.drum_mode() then
        -- The DAW layout's own lights are cleared once, when the mode changes; a refresh
        -- must not clear them, or a color the caches already sent would not come back.
        seq.draw_drum()
        return
    end
    if pad_mode ~= PAD_DAW then
        -- The device has another layout: the pads are the device's, not the launcher's.
        clear_pads()
        return
    end
    if seq.mode == "sequencer" then
        if seq.selecting then
            seq.draw_select()
        else
            seq.draw()
        end
        return
    end
    if is_nil(grid) then
        return
    end
    for track = 0, TRACKS - 1 do
        local column = column_at(track)
        if column == nil then
            pad_led(PAD_TOP + track, PAD_STATIC, OFF)
            pad_led(PAD_BOTTOM + track, PAD_STATIC, OFF)
        else
            clip_pad(track, 0, PAD_TOP + track)
            if page == PAGE_CLIP then
                clip_pad(track, 1, PAD_BOTTOM + track)
            else
                lower_pad(track, PAD_BOTTOM + track)
            end
        end
    end
end

-- The device section: the selected track's device and its panel dials.
local function selected_device()
    if is_nil(selection) or is_nil(selection.device) then
        return nil
    end
    return selection.device
end

local function device_dials()
    local device = selected_device()
    if device == nil or is_nil(device.params) then
        return nil
    end
    local by_id = {}
    for _, param in ipairs(device.params) do
        by_id[tostring(param.id)] = param
    end
    local dials, seen = {}, {}
    local function add(param)
        local id = tostring(param.id)
        if not seen[id] then
            seen[id] = true
            dials[#dials + 1] = param
        end
    end
    if not is_nil(device.dials) and #device.dials > 0 then
        for _, id in ipairs(device.dials) do
            local param = by_id[tostring(id)]
            if param ~= nil then
                add(param)
            end
        end
    else
        -- An `.sd` or older reading names its controls rather than its dials; a switch or a
        -- choice is a control too.
        local controls = {
            knob = true,
            log_knob = true,
            slider = true,
            log_slider = true,
            number = true,
            vertical_slider = true,
            integer = true,
            toggle = true,
            choice = true,
        }
        for _, param in ipairs(device.params) do
            local continuous = (not is_nil(param.kind) and (param.kind == "continuous" or param.kind == "integer"))
                or (not is_nil(param.control) and controls[param.control] == true)
                or (is_nil(param.kind) and is_nil(param.control) and type(param.min) == "number" and type(param.max) == "number")
            if continuous then
                add(param)
            end
        end
    end
    -- Switches and lists come after the dials, so a device's sliders keep the first pages; a
    -- reading that has no switch list still names its toggles and choices in `params`.
    if not is_nil(device.switches) then
        for _, id in ipairs(device.switches) do
            local param = by_id[tostring(id)]
            if param ~= nil then
                add(param)
            end
        end
    else
        for _, param in ipairs(device.params) do
            if param.kind == "toggle" or param.kind == "choice" then
                add(param)
            end
        end
    end
    return dials
end

local function device_identity(device, track)
    if device == nil then
        return nil
    end
    local key = tostring(track) .. ":" .. tostring(device.path)
    if not is_nil(device.device_id) then
        key = key .. "#" .. tostring(device.device_id)
    end
    return key
end

local function last_bank(dials)
    if dials == nil or #dials == 0 then
        return 0
    end
    return math.floor((#dials - 1) / TRACKS)
end

local function sync_bank()
    local device = selected_device()
    local key = device_identity(device, selection ~= nil and selection.track or nil)
    if key ~= bank_device then
        bank_device = key
        bank = 0
    end
    local last = last_bank(device_dials())
    if bank > last then
        bank = last
    end
end

local function stepped_value(param, value)
    if type(param.steps) == "number" and param.steps > 0 then
        local step = (param.max - param.min) / param.steps
        if step > 0 then
            value = param.min + math.floor((value - param.min) / step + 0.5) * step
        end
    end
    return math.max(param.min, math.min(param.max, value))
end

-- The returns the Sends page can choose, and one visible track's send to the open return.
local function send_count()
    local count = 0
    for _, strip in ipairs(type(strips) == "table" and strips or {}) do
        if strip.role == "return" then
            count = count + 1
        end
    end
    return count
end

function transport.return_at(index)
    local seen = 0
    for _, strip in ipairs(type(strips) == "table" and strips or {}) do
        if strip.role == "return" then
            if seen == index then
                return strip
            end
            seen = seen + 1
        end
    end
    return nil
end

local function send_of(track)
    local ret = transport.return_at(send_index)
    if ret == nil then
        return nil
    end
    local strip = strip_of(track)
    local sends = (strip ~= nil) and strip.sends or nil
    if type(sends) ~= "table" then
        return nil
    end
    for _, send in ipairs(sends) do
        if send["return"] == ret.id then
            return send
        end
    end
    return nil
end

-- The selection's index in the Launcher's columns, and the window following it.
local function selection_index()
    if is_nil(selection) or is_nil(selection.track) or is_nil(grid) then
        return nil
    end
    for index = 1, #grid.tracks do
        if grid.tracks[index].track == selection.track then
            return index - 1
        end
    end
    return nil
end

local function follow_selection()
    local index = selection_index()
    if index == nil then
        return
    end
    if selection.track == transport.followed_track and index == transport.followed_index then
        return
    end
    transport.followed_track, transport.followed_index = selection.track, index
    if index < track_offset then
        track_offset = index
    elseif index >= track_offset + TRACKS then
        track_offset = index - TRACKS + 1
    end
    clamp_window()
end

-- The selected clip, as `project.selection` gives it: id, track, kind, length, color and the
-- slot or arrangement index it sits at.
function seq.selected()
    if is_nil(selection) or is_nil(selection.clip) then
        return nil
    end
    return selection.clip
end

-- The first clip in the Launcher's column of `track`, when it has one: what the sequencer edits
-- when the track has no clip selected yet.
-- The selected Launcher slot, empty or filled, as `project.selection` gives it.
function seq.slot()
    if is_nil(selection) or is_nil(selection.slot) then
        return nil
    end
    local slot = selection.slot
    if is_nil(slot.track) or is_nil(slot.scene) then
        return nil
    end
    return slot
end

-- The clip in a Launcher slot now, after a clip.create or an edit elsewhere, when it has one.
function seq.clip_in_slot(track, scene)
    if is_nil(grid) then
        return nil
    end
    for _, column in ipairs(grid.tracks) do
        if column.track == track then
            local slot = column.slots[scene + 1]
            if slot ~= nil and not is_nil(slot.clip) and not is_nil(slot.id) then
                return slot
            end
        end
    end
    return nil
end

function seq.first_clip(track)
    if is_nil(grid) then
        return nil
    end
    for _, column in ipairs(grid.tracks) do
        if column.track == track then
            for _, slot in ipairs(column.slots) do
                if not is_nil(slot.clip) and not is_nil(slot.id) then
                    return { id = slot.id, track = track }
                end
            end
        end
    end
    return nil
end

function seq.length()
    local clip = seq.selected()
    if clip ~= nil and type(clip.length) == "number" then
        return clip.length
    end
    return 0
end

-- The last page of 16 steps the clip has; a clip of one bar has page 0 alone.
function seq.max_page()
    if seq.length() <= 0 then
        return 0
    end
    return math.max(0, math.ceil(seq.length() / seq.STEP_PAGE_BEATS) - 1)
end

-- The step behind a pad, or nil for a note that is not a pad.
function seq.step(note)
    local row = nil
    if note >= PAD_TOP and note <= PAD_TOP + TRACKS - 1 then
        row = note - PAD_TOP
    elseif note >= PAD_BOTTOM and note <= PAD_BOTTOM + TRACKS - 1 then
        row = note - PAD_BOTTOM + TRACKS
    end
    if row == nil then
        return nil
    end
    return seq.page * seq.STEPS + row
end

-- The notes that start in a span of beats, `start` up to but not including `stop`.
function seq.notes_in(notes, start, stop)
    local found = {}
    for _, note in ipairs(notes) do
        if type(note.time) == "number" and note.time >= start and note.time < stop then
            found[#found + 1] = note
        end
    end
    return found
end

-- The notes that start in a step: the step is lit while one is, and pressing it takes them out.
function seq.step_notes(notes, step)
    local start = step * seq.STEP_BEATS
    return seq.notes_in(notes, start, start + seq.STEP_BEATS)
end

-- The key a new step takes: the nearest note's, so a melody written on one key continues on it,
-- and C3 for a clip with no notes yet.
function seq.key(notes, step)
    local start = step * seq.STEP_BEATS
    local key, distance = nil, nil
    for _, note in ipairs(notes) do
        if type(note.time) == "number" and type(note.key) == "number" then
            local gap = math.abs(note.time - start)
            if distance == nil or gap < distance then
                key, distance = note.key, gap
            end
        end
    end
    return key or seq.DEFAULT_KEY
end

-- The selected clip's color, or the Launcher slot's, snapped from #rrggbb to the three numbers
-- the pads' custom color takes.
function seq.color()
    local clip = seq.selected()
    if clip == nil then
        return nil
    end
    local color = clip.color
    if (color == nil or is_nil(color)) and not is_nil(grid) then
        for _, column in ipairs(grid.tracks) do
            if column.track == clip.track then
                for _, slot in ipairs(column.slots) do
                    if clip.scene ~= nil and not is_nil(clip.scene) and slot.scene == clip.scene then
                        color = slot.color
                    end
                end
            end
        end
    end
    return color_rgb(color)
end

-- The 16-step editor: a lit pad is a step with a note, its color the clip's. Empty steps are
-- dark; the Pad Up and Down buttons page through a clip longer than a bar.
function seq.draw()
    local clip = seq.selected()
    if clip == nil or clip.kind ~= "notes" then
        clear_pads()
        return
    end
    local notes = type(seq.notes) == "table" and seq.notes or {}
    local r, g, b = seq.color()
    local length = seq.length()
    for row = 0, seq.STEPS - 1 do
        local note = (row < TRACKS) and (PAD_TOP + row) or (PAD_BOTTOM + row - TRACKS)
        local step = seq.page * seq.STEPS + row
        if length > 0 and step * seq.STEP_BEATS >= length then
            pad_led(note, PAD_STATIC, OFF)
        elseif #seq.step_notes(notes, step) > 0 then
            if r ~= nil then
                pad_rgb(note, r, g, b)
            else
                pad_led(note, PAD_STATIC, WHITE)
            end
        else
            pad_led(note, PAD_STATIC, OFF)
        end
    end
end

-- The screen's answer to Shift + the DAW pad: which of the two pad views is showing.
function seq.show_mode()
    local name = seq.mode == "sequencer" and "Sequencer" or "Clip"
    screen_set(SCREEN_GLOBAL, 0, "Pad Mode")
    screen_set(SCREEN_GLOBAL, 1, name)
    screen_trigger(SCREEN_GLOBAL)
    -- The device's own pad-mode display takes the same name, so it reads right when the
    -- device brings that screen up itself.
    screen_set(seq.SCREEN_PAD_NAME, 0, name)
end

-- The name of a pad-mode report value (the protocol's CC 29 table).
function seq.pad_mode_name(value)
    if value == 1 or value == 15 then
        return "Drum"
    elseif value == 2 then
        return "DAW"
    elseif value == 4 then
        return "User Chord"
    elseif value >= 5 and value <= 8 then
        return "Custom " .. tostring(value - 4)
    elseif value == 13 then
        return "Arp Pattern"
    elseif value == 14 then
        return "Chord Map"
    end
    return "Mode " .. tostring(value)
end

-- Keeps the sequencer's clip, notes subscription and piano roll in step with the selection. A
-- track with no clip selected takes its first clip, so the pads have something to edit.
function seq.sync()
    if seq.mode ~= "sequencer" then
        if seq.token ~= nil then
            suhina.unsubscribe(seq.token)
            kinds[seq.token] = nil
            seq.token = nil
        end
        seq.current = nil
        seq.notes = nil
        seq.requested = nil
        seq.viewed = nil
        seq.slot_key, seq.creating, seq.create_failed = nil, nil, nil
        seq.pending = nil
        return
    end
    -- A pad pressed for a blank slot waits only while that slot is the selection.
    local pending_at = seq.slot()
    if seq.pending ~= nil
        and (pending_at == nil or seq.pending.track ~= pending_at.track or seq.pending.scene ~= pending_at.scene) then
        seq.pending = nil
    end
    local clip = seq.selected()
    if clip ~= nil and clip.kind == "notes" then
        seq.requested = nil
        seq.slot_key, seq.creating, seq.create_failed = nil, nil, nil
        if seq.current == nil or seq.current.id ~= clip.id then
            if seq.token ~= nil then
                suhina.unsubscribe(seq.token)
                kinds[seq.token] = nil
            end
            -- A step picked in another clip must not carry its index into this one.
            seq.edit_step = nil
            seq.current = { id = clip.id, track = clip.track, length = clip.length, color = clip.color }
            seq.notes = nil
            seq.token = suhina.subscribe("note.list", { track = clip.track, clip = clip.id })
            kinds[seq.token] = "notes"
            seq.page = 0
        else
            seq.current.length = clip.length
            seq.current.color = clip.color
        end
        seq.page = math.min(seq.page, seq.max_page())
        if seq.viewed ~= clip.id then
            seq.viewed = clip.id
            suhina.command("view.clip", {})
        end
        -- Pads pressed on the blank slot that just got this clip: write their steps in now, on
        -- the beats and lengths their own grid gave them, even if the grid changed meanwhile.
        if seq.pending ~= nil and seq.pending.track == clip.track and seq.pending.scene == clip.scene then
            local pending = seq.pending
            seq.pending = nil
            for _, press in ipairs(pending.steps) do
                seq.toggle(press.step, press.velocity, press.at, press.beat, press.length)
            end
        end
        return
    end
    local slot = seq.slot()
    -- A clip this sequencer asked for is selected once the launcher update carries it. The
    -- selection does not adopt a clip after the slot's own clip was deleted, so undo cannot
    -- bring the selection back; the create in flight is what makes the new clip selectable.
    if clip == nil and slot ~= nil then
        local creating_key = tostring(slot.track) .. ":" .. tostring(slot.scene)
        local found = seq.clip_in_slot(slot.track, slot.scene)
        if seq.creating == creating_key and found ~= nil and found.kind == "notes" then
            seq.create_on_open = nil
            seq.slot_key, seq.creating, seq.create_failed = nil, nil, nil
            suhina.command("clip.select", { track = slot.track, clip = found.id })
            return
        end
    end
    -- An empty Launcher slot is a place to write only when the sequencer was opened on it:
    -- `set_mode` marked that slot, and its clip is made once, then selected when the launcher
    -- update carries its id. Selecting a blank slot later leaves it empty (deleting the clip
    -- leaves it empty too), and only a notes track gets one.
    if slot ~= nil and is_nil(slot.clip) then
        local found = seq.clip_in_slot(slot.track, slot.scene)
        if found ~= nil then
            seq.create_on_open = nil
            seq.slot_key, seq.creating, seq.create_failed = nil, nil, nil
            suhina.command("clip.select", { track = slot.track, clip = found.id })
            return
        end
        local key = tostring(slot.track) .. ":" .. tostring(slot.scene)
        if seq.create_on_open ~= key then
            seq.slot_key, seq.creating, seq.create_failed = nil, nil, nil
            if seq.token ~= nil then
                suhina.unsubscribe(seq.token)
                kinds[seq.token] = nil
                seq.token = nil
            end
            seq.current = nil
            seq.notes = nil
            return
        end
        seq.create_on_open = nil
        if seq.slot_key ~= key then
            seq.slot_key = key
            seq.creating, seq.create_failed = nil, nil
        end
        if seq.creating ~= key and seq.create_failed ~= key then
            local strip = strip_by_id(slot.track)
            if strip ~= nil and not is_nil(strip.plays) and strip.plays ~= "notes" then
                seq.create_failed = key
                seq.pending = nil
                return
            end
            seq.creating = key
            local ok = suhina.command("clip.create", { track = slot.track, scene = slot.scene })
            if not ok then
                seq.creating = nil
                seq.create_failed = key
                seq.pending = nil
            end
        elseif seq.create_failed == key then
            -- The slot cannot be written: the steps pressed for it have nowhere to go.
            seq.pending = nil
        end
        return
    end
    -- With no slot or clip selected, take the selected track's first clip, once, and let the
    -- selection subscription bring it back. A selected slot with a clip but no clip selection
    -- (its clip was moved away and another swapped in) stays as it is.
    if clip == nil and slot == nil and not is_nil(selection) and not is_nil(selection.track) then
        local found = seq.first_clip(selection.track)
        if found ~= nil and seq.requested ~= found.id then
            seq.requested = found.id
            suhina.command("clip.select", { track = found.track, clip = found.id })
            return
        end
    end
    if seq.token ~= nil then
        suhina.unsubscribe(seq.token)
        kinds[seq.token] = nil
        seq.token = nil
    end
    seq.current = nil
    seq.notes = nil
end

-- Shift + the DAW pad (the bottom-left pad, pad 9) turns the pads between the clip launcher and
-- the selected clip's step editor. The device reports the DAW pad as the pad-mode report when it
-- is already in DAW mode, and some firmware sends the pad's own note too: either path lands here,
-- and one press within a sixth of a second toggles once.
function seq.toggle_mode(timestamp)
    if timestamp ~= nil and timestamp > 0 and seq.last_toggle_at ~= nil and seq.last_toggle_at > 0
        and timestamp >= seq.last_toggle_at and timestamp - seq.last_toggle_at < 150000 then
        return
    end
    if timestamp ~= nil then
        seq.last_toggle_at = timestamp
    end
    seq.set_mode(seq.mode == "sequencer" and "clip" or "sequencer")
end

function seq.set_mode(mode)
    if seq.mode == mode then
        return
    end
    seq.mode = mode
    seq.page = 0
    seq.edit_step = nil
    seq.copied = nil
    seq.selecting = false
    seq.requested = nil
    seq.viewed = nil
    -- Opening the sequencer on an empty selected slot gives it a clip to write in. A slot
    -- clicked later stays empty: the sequencer does not fill every blank slot the pointer
    -- touches, and deleting that clip does not bring it back.
    seq.create_on_open = nil
    if mode == "sequencer" then
        local slot = seq.slot()
        if slot ~= nil and is_nil(slot.clip) then
            seq.create_on_open = tostring(slot.track) .. ":" .. tostring(slot.scene)
        end
    end
    seq.sync()
    refresh()
    seq.show_mode()
end

-- The keys a new step takes when the keyboard played since the previous step press: the last
-- chord the MIDI inputs heard, however long its keys have been let go. nil keeps the nearest
-- note's key, so pads alone continue the line already in the clip.
function seq.entry_keys(at)
    local project = nil
    local read, error = suhina.read("project.info", {})
    if error == nil and type(read) == "table" then
        project = read
    elseif not is_nil(info) then
        project = info
    end
    if project == nil then
        return nil
    end
    local keys, when = project.last_keys, project.last_key_at
    if type(keys) ~= "table" or #keys == 0 or type(when) ~= "number" or when <= 0 then
        return nil
    end
    if type(at) == "number" and at > 0 and when > at then
        return nil
    end
    return keys
end

-- A step press: take out every note that starts there, or add the last played chord (or one
-- note at the nearest existing note's key, C3 on an empty clip) for the selected track's
-- instrument. A press beyond a clip's end writes nothing, as its dark pad says; a pending
-- press keeps the beat and length of the grid it was made on.
function seq.toggle(step, velocity, at, beat, note_length)
    velocity = math.max(1, math.min(127, math.floor((velocity or 100) + 0.5)))
    local clip = seq.selected()
    if clip == nil or clip.kind ~= "notes" then
        -- A pad on a blank selected slot is the request to write: make the clip once, then put
        -- every step pressed meanwhile in as soon as its selection arrives.
        if clip == nil then
            local slot = seq.slot()
            if slot ~= nil and is_nil(slot.clip) then
                if seq.pending == nil
                    or seq.pending.track ~= slot.track
                    or seq.pending.scene ~= slot.scene then
                    seq.pending = { track = slot.track, scene = slot.scene, steps = {} }
                end
                seq.pending.steps[#seq.pending.steps + 1] = {
                    step = step,
                    beat = beat or step * seq.STEP_BEATS,
                    length = note_length or seq.STEP_BEATS,
                    velocity = velocity,
                    at = at,
                }
                seq.create_on_open = tostring(slot.track) .. ":" .. tostring(slot.scene)
                -- The creation in flight keeps its slot; a second press does not replace it.
                if seq.creating ~= seq.create_on_open then
                    seq.create_failed = nil
                    seq.creating = nil
                end
                seq.sync()
            end
        end
        return
    end
    local start = beat or step * seq.STEP_BEATS
    local length = note_length or seq.STEP_BEATS
    if type(clip.length) == "number" and clip.length > 0 then
        if start >= clip.length then
            return
        end
        length = math.min(length, clip.length - start)
    end
    local params = { track = clip.track, clip = clip.id }
    local current, error = suhina.read("note.list", params)
    if error ~= nil then
        return
    end
    if type(current) ~= "table" then
        current = {}
    end
    local in_step = seq.notes_in(current, start, start + length)
    if #in_step > 0 then
        local notes = {}
        for _, note in ipairs(in_step) do
            notes[#notes + 1] = { id = note.id }
        end
        suhina.command("note.delete", { track = clip.track, clip = clip.id, notes = notes })
    else
        local keys = seq.entry_keys(at)
        if keys == nil then
            keys = { seq.key(current, step) }
        end
        local notes = {}
        for _, key in ipairs(keys) do
            notes[#notes + 1] = {
                time = start,
                length = length,
                key = key,
                velocity = velocity,
            }
        end
        local ok, failure = suhina.command("note.add", {
            track = clip.track,
            clip = clip.id,
            notes = notes,
            replace = true,
        })
        if not ok then
            transport.error(failure)
            return
        end
        -- Sound the step through the selected track's instrument, as the piano roll's keys do.
        for _, note in ipairs(notes) do
            suhina.command("preview.noteOn", {
                track = clip.track,
                key = note.key,
                velocity = velocity,
                length = length,
            })
        end
    end
end

-- Shift + a step selects it for the note editor instead of toggling it: encoders 1-4 change
-- its velocity, length, fine length and nudge while Shift stays down, and Shift + Pad Up/Down
-- moves the selected step. Releasing Shift leaves the editor.
function seq.edit(step)
    local last = math.max(0, seq.max_page() * seq.STEPS + seq.STEPS - 1)
    seq.edit_step = math.max(0, math.min(last, step))
    seq.page = math.max(0, math.min(seq.max_page(), math.floor(seq.edit_step / seq.STEPS)))
    transport.say("Step " .. tostring(seq.edit_step + 1), "Note Edit")
    refresh()
end

-- Moves the selected step by one, carrying the pads to its page.
function seq.edit_move(direction)
    local step = seq.edit_step
    if step == nil then
        step = seq.page * seq.STEPS
    end
    seq.edit(step + direction)
end

-- Sets every note that starts in the selected step to `length` beats, stopping at the next
-- note's start and at the clip's end, each measured from the note's own (possibly nudged)
-- start, so no note is stored past the clip. False when the room left is shorter than the
-- editor's smallest length: nothing changes then.
function seq.resize_step(clip, current, in_step, length)
    local step = seq.edit_step
    if step == nil or #in_step == 0 then
        return false
    end
    local start = step * seq.STEP_BEATS
    local room = nil
    for _, note in ipairs(in_step) do
        local own = type(note.time) == "number" and note.time or start
        local limit = nil
        for _, other in ipairs(current) do
            if type(other.time) == "number" and other.time > own + 0.000001 then
                local gap = other.time - own
                if limit == nil or gap < limit then
                    limit = gap
                end
            end
        end
        if type(clip.length) == "number" and clip.length > 0 then
            local gap = clip.length - own
            if limit == nil or gap < limit then
                limit = gap
            end
        end
        if limit ~= nil and (room == nil or limit < room) then
            room = limit
        end
    end
    if room ~= nil and length > room then
        length = room
    end
    if length < seq.STEP_BEATS / 10 then
        return false
    end
    local notes = {}
    for _, note in ipairs(in_step) do
        notes[#notes + 1] = { id = note.id }
    end
    suhina.command("note.resize", {
        track = clip.track,
        clip = clip.id,
        notes = notes,
        length = length,
    })
    return true
end

-- Moves every note that starts in the selected step by a fraction of a step, kept inside the
-- clip's start and end.
function seq.nudge_step(clip, in_step, fraction)
    local first, last = nil, nil
    for _, note in ipairs(in_step) do
        if type(note.time) == "number" then
            local note_end = note.time + (type(note.length) == "number" and note.length or seq.STEP_BEATS)
            if first == nil or note.time < first then
                first = note.time
            end
            if last == nil or note_end > last then
                last = note_end
            end
        end
    end
    if first == nil then
        return
    end
    local beats = fraction * seq.STEP_BEATS
    if first + beats < 0 then
        beats = -first
    end
    if type(clip.length) == "number" and clip.length > 0 and last + beats > clip.length then
        beats = clip.length - last
    end
    local notes = {}
    for _, note in ipairs(in_step) do
        notes[#notes + 1] = { id = note.id }
    end
    suhina.command("note.move", {
        track = clip.track,
        clip = clip.id,
        notes = notes,
        beats = beats,
    })
end

-- Encoders 1-4 while a step is selected: velocity, length in steps, fine length in tenths of a
-- step, and nudge from -20% to +70% of a step, as the device's note editor names them.
function seq.edit_note(index, value)
    local step = seq.edit_step
    local clip = seq.selected()
    if step == nil or clip == nil or clip.kind ~= "notes" then
        return
    end
    local current, error = suhina.read("note.list", { track = clip.track, clip = clip.id })
    if error ~= nil or type(current) ~= "table" then
        return
    end
    local in_step = seq.step_notes(current, step)
    if #in_step == 0 then
        transport.say("Step " .. tostring(step + 1), "No notes")
        return
    end
    local notes = {}
    for _, note in ipairs(in_step) do
        notes[#notes + 1] = { id = note.id }
    end
    if index == 0 then
        local velocity = math.max(1, math.min(127, math.floor(value + 0.5)))
        suhina.command("note.setVelocity", {
            track = clip.track,
            clip = clip.id,
            notes = notes,
            velocity = velocity,
        })
        transport.say("Velocity", tostring(velocity))
    elseif index == 1 then
        local steps = math.max(1, math.min(seq.STEPS, math.floor(value * seq.STEPS / 127 + 0.5)))
        if seq.resize_step(clip, current, in_step, steps * seq.STEP_BEATS) then
            transport.say("Length", tostring(steps) .. "/16")
        else
            transport.say("Length", "No room")
        end
    elseif index == 2 then
        local tenths = 1 + math.floor(value * 15 / 127 + 0.5)
        if seq.resize_step(clip, current, in_step, tenths * seq.STEP_BEATS / 10) then
            transport.say("Fine", string.format("%d.%d steps", math.floor(tenths / 10), tenths % 10))
        else
            transport.say("Fine", "No room")
        end
    elseif index == 3 then
        local fraction = -0.2 + (value / 127) * 0.9
        seq.nudge_step(clip, in_step, fraction)
        transport.say("Nudge", string.format("%+d%%", math.floor(fraction * 100 + 0.5)))
    end
end

-- Function + a step: the first press copies the notes that start there, the presses after it
-- paste them at their step, keeping each note's place inside the step, its length, key and
-- velocity. Function's release ends the copy.
function seq.duplicate(step)
    local clip = seq.selected()
    if clip == nil or clip.kind ~= "notes" then
        return
    end
    if seq.copied == nil then
        local current, error = suhina.read("note.list", { track = clip.track, clip = clip.id })
        if error ~= nil or type(current) ~= "table" then
            return
        end
        local in_step = seq.step_notes(current, step)
        if #in_step == 0 then
            transport.say("Duplicate", "No notes")
            return
        end
        local start = step * seq.STEP_BEATS
        local notes = {}
        for _, note in ipairs(in_step) do
            notes[#notes + 1] = {
                time = note.time - start,
                length = note.length,
                key = note.key,
                velocity = note.velocity,
            }
        end
        seq.copied = { notes = notes }
        transport.say("Duplicate", "Copied")
        return
    end
    local start = step * seq.STEP_BEATS
    local notes = {}
    for _, note in ipairs(seq.copied.notes) do
        local time = start + note.time
        -- A paste past the clip's end writes nothing there, as a dark step pad says.
        if type(clip.length) ~= "number" or clip.length <= 0 or time < clip.length then
            local length = note.length
            if type(clip.length) == "number" and clip.length > 0 then
                length = math.min(length, clip.length - time)
            end
            notes[#notes + 1] = {
                time = time,
                length = length,
                key = note.key,
                velocity = note.velocity,
            }
        end
    end
    if #notes == 0 then
        transport.say("Duplicate", "Outside clip")
        return
    end
    local ok, failure = suhina.command("note.add", {
        track = clip.track,
        clip = clip.id,
        notes = notes,
        replace = true,
    })
    if not ok then
        transport.error(failure)
        return
    end
    transport.say("Duplicate", "Pasted")
end

-- The Scene Launch button's clip select page: the 2x8 window's clips in their colors, empty
-- slots red, and a pad picks the clip to sequence.
function seq.draw_select()
    for track = 0, TRACKS - 1 do
        local id = track_id(track)
        for scene = 0, 1 do
            local note = (scene == 0) and (PAD_TOP + track) or (PAD_BOTTOM + track)
            local slot = id ~= nil and slot_at(track, scene) or nil
            if slot == nil or is_nil(slot.clip) then
                pad_led(note, PAD_STATIC, id ~= nil and RED or OFF)
            else
                local r, g, b = color_rgb(slot.color)
                if r ~= nil then
                    pad_rgb(note, r, g, b)
                else
                    pad_led(note, PAD_STATIC, nearest_color(slot.color))
                end
            end
        end
    end
end

-- A pad on the clip select page: a notes clip becomes the sequencer's, an empty slot is
-- selected so a step can make its clip, and an audio clip is left alone.
function seq.select_pad(note)
    local track, scene
    if note >= PAD_TOP and note <= PAD_TOP + TRACKS - 1 then
        track, scene = note - PAD_TOP, 0
    elseif note >= PAD_BOTTOM and note <= PAD_BOTTOM + TRACKS - 1 then
        track, scene = note - PAD_BOTTOM, 1
    else
        return
    end
    local id = track_id(track)
    if id == nil then
        return
    end
    local slot = slot_at(track, scene)
    if slot == nil then
        return
    end
    if not is_nil(slot.clip) then
        if slot.kind == "audio" or is_nil(slot.id) then
            return
        end
        suhina.command("clip.select", { track = id, clip = slot.id })
    else
        suhina.command("slot.select", { track = id, scene = window_scene(scene) })
    end
    seq.selecting = false
    seq.show_mode()
    refresh()
end

-- Sends the project's scale root and type to the device, so Chord Map and Arp use the
-- project's key. The device's scale switch stays where the player left it; a mode outside the
-- first seven is left to the device until its protocol values are confirmed.
function seq.sync_scale()
    local scale = (not is_nil(info) and not is_nil(info.default_scale)) and info.default_scale or nil
    if type(scale) ~= "table" then
        return
    end
    local root = seq.SCALE_ROOTS[scale.root]
    local mode = seq.SCALE_TYPES[scale.mode]
    if root == nil or mode == nil then
        return
    end
    local key = tostring(root) .. ":" .. tostring(mode)
    if key == seq.scale_key then
        return
    end
    seq.scale_key = key
    send(suhina.midi.cc(CHANNEL_FEATURE, 61, root))
    send(suhina.midi.cc(CHANNEL_FEATURE, 62, mode))
end

-- Whether the pads are in the Drum layout, standalone or DAW-controlled.
function seq.drum_mode()
    return pad_mode == seq.PAD_DRUM or pad_mode == seq.PAD_DRUM_DAW
end

-- The selected track's color as text, and as the three numbers a pad takes, or nil.
function seq.track_color()
    if is_nil(selection) or is_nil(selection.track) then
        return nil
    end
    local strip = strip_by_id(selection.track)
    return strip ~= nil and strip.color or nil
end

function seq.track_color_rgb()
    return color_rgb(seq.track_color())
end

-- The color the Drum pads take: the selected track's, or the first armed track's when no
-- track with a color is selected (the pads play the armed track either way).
function seq.drum_track_color()
    local text = seq.track_color()
    if text ~= nil and not is_nil(text) then
        return text
    end
    for _, strip in ipairs(type(strips) == "table" and strips or {}) do
        if strip.armed == true and type(strip.color) == "string" then
            return strip.color
        end
    end
    return nil
end

-- Forgets every Drum color, so the next paint writes all sixteen pads even when a color
-- matches the one before.
function seq.forget_drum_colors()
    for index = 1, 8 do
        for _, note in ipairs({ seq.DRUM_TOP[index], seq.DRUM_BOTTOM[index] }) do
            leds["d" .. note] = nil
            leds["p" .. note] = nil
            local daw = seq.DRUM_DAW[note]
            if daw ~= nil then
                leds["p" .. daw] = nil
            end
        end
    end
end

-- One Drum pad in the selected track's color. The Drum channels take a palette color by
-- note velocity (channel 10 is the stationary color), and the custom-RGB SysEx is sent too,
-- for the exact color where the device takes it.
function seq.drum_color(note)
    local text = seq.drum_track_color()
    local palette = nearest_color(text)
    local key = "d" .. note
    local previous = leds[key]
    if previous == nil or previous.color ~= palette then
        send(suhina.midi.note_on(seq.DRUM_CHANNEL, note, palette))
        leds[key] = { mode = PAD_STATIC, color = palette }
    end
    local r, g, b = color_rgb(text)
    local daw = seq.DRUM_DAW[note]
    if r ~= nil then
        pad_rgb(note, r, g, b)
        if daw ~= nil then
            pad_rgb(daw, r, g, b)
        end
    else
        pad_led(note, PAD_STATIC, DIM)
    end
end

-- The Drum layout's sixteen pads, all in the selected track's color.
function seq.draw_drum()
    for index = 1, 8 do
        seq.drum_color(seq.DRUM_TOP[index])
        seq.drum_color(seq.DRUM_BOTTOM[index])
    end
end

-- A DAW Drum pad press: forward the note into the playing project, so the armed track's
-- instrument sounds and records it, and light the pad while it sounds. The device reports the
-- pads on channel 10 with the same note numbers as their LED indices.
function seq.drum_press(note, velocity)
    if velocity > 0 then
        suhina.command("midi.play", {
            kind = "noteOn",
            key = note,
            velocity = velocity,
            channel = seq.DRUM_CHANNEL,
        })
        send(suhina.midi.note_on(seq.DRUM_CHANNEL, note, WHITE))
        leds["d" .. note] = { mode = PAD_STATIC, color = WHITE }
        pad_rgb(note, 255, 255, 255)
        local daw = seq.DRUM_DAW[note]
        if daw ~= nil then
            pad_rgb(daw, 255, 255, 255)
        end
    else
        suhina.command("midi.play", {
            kind = "noteOff",
            key = note,
            channel = seq.DRUM_CHANNEL,
        })
        seq.drum_color(note)
    end
end

-- Function + Pad Up: the selected clip plays twice as long, its loop grows with it, and its
-- notes play again in the second half, as one undo step.
function seq.double_content()
    local clip = seq.selected()
    if clip == nil or clip.kind ~= "notes" then
        return
    end
    local ok, failure = suhina.command("clip.double", { track = clip.track, clip = clip.id })
    if not ok then
        transport.error(failure)
        return
    end
    transport.say("Clip", "Doubled")
    refresh()
end

-- Function + Pad Down: the pads step by 1/16, 1/8, 1/4 or 1/2 of a beat, the page showing
-- sixteen of them.
function seq.cycle_grid()
    seq.grid = (seq.grid % #seq.GRIDS) + 1
    local grid = seq.GRIDS[seq.grid]
    seq.STEP_BEATS = grid.beats
    seq.STEP_PAGE_BEATS = seq.STEPS * grid.beats
    seq.page = 0
    seq.edit_step = nil
    transport.say("Grid", grid.name)
    refresh()
end

-- The values the faders and encoders set, from a 0-127 control position.
local function fader_db(value)
    if value <= 0 then
        return "-inf"
    end
    return math.floor((-60 + (value / 127) * 66) * 10 + 0.5) / 10
end

local function send_db(value)
    if value <= 0 then
        return "-inf"
    end
    return math.floor((-60 + (value / 127) * 60) * 10 + 0.5) / 10
end

local function pan_value(value)
    local pan = (value - 64) / 63.5
    return math.max(-1, math.min(1, pan))
end

-- The tempo the engine plays, read back after the previous click's command was answered. A
-- subscription can trail a burst or an edit elsewhere; the reading is the one base a relative
-- step must use, so values that repeat while feedback arrives cannot lose a step.
local function read_state()
    local value, error = suhina.read("launcher.state", {})
    if error == nil and type(value) == "table" then
        return value
    end
    return nil
end

local function current_tempo()
    local value = read_state()
    if value ~= nil and type(value.tempo_bpm) == "number" then
        return value.tempo_bpm
    end
    if state ~= nil and type(state.tempo_bpm) == "number" then
        return state.tempo_bpm
    end
    return 120
end

local function set_tempo(bpm, gesture)
    bpm = math.max(20, math.min(999, math.floor(bpm * 100 + 0.5) / 100))
    suhina.command("transport.setTempo", { bpm = bpm }, gesture)
end

-- The mode names behind the device's report values.
local function encoder_name(value)
    if value == ENCODER_MIXER then
        return "mixer"
    elseif value == ENCODER_PLUGIN then
        return "plugin"
    elseif value == ENCODER_SENDS then
        return "sends"
    elseif value == ENCODER_TRANSPORT then
        return "transport"
    end
    return "custom"
end

local function set_encoder_mode(value)
    local name = encoder_name(value)
    if name == encoder_mode then
        return
    end
    encoder_mode = name
    bank = 0
    mixer_page = 0
    send_index = 0
    local display = (name == "plugin" and "Plugin")
        or (name == "mixer" and "Mixer")
        or (name == "sends" and "Sends")
        or (name == "transport" and "Transport")
        or "Custom"
    transport.say("Encoder mode", display)
    refresh()
end

local function set_fader_mode(value)
    local name = (value == FADER_VOLUME) and "volume" or "custom"
    if name ~= fader_mode then
        fader_mode = name
        refresh()
    end
end

-- A fader or the fader button above it.
local function fader(controller, value)
    if fader_mode ~= "volume" then
        return
    end
    local db = fader_db(value)
    local text = (db == "-inf") and "Vol -inf" or string.format("Vol %.1f dB", db)
    if controller == FADER_MAIN then
        suhina.command("mixer.setMainVolume", { db = db }, "launchkey-61-mk4 main volume")
        transport.say("Main", text)
        return
    end
    local track = controller - FADER_FIRST
    local id = track_id(track)
    if id == nil then
        return
    end
    suhina.command(
        "track.setVolume",
        { tracks = { id }, db = db },
        "launchkey-61-mk4 volume " .. id
    )
    local strip = strip_of(track)
    transport.say(strip ~= nil and strip.name or "Track", text)
end

-- An encoder's absolute position in Plugin, Mixer and Sends modes.
local function plugin_encoder(index, value)
    local device = selected_device()
    local dials = device_dials()
    if device == nil or dials == nil then
        return
    end
    local param = dials[bank * TRACKS + index + 1]
    if param == nil or type(param.min) ~= "number" or type(param.max) ~= "number" then
        return
    end
    -- A plug-in's parameter id is a whole number and `device.setParam` reads it as text: a Lua
    -- number that prints as `0.0` would be refused, so print it as an integer.
    local id = param.id
    if type(id) == "number" then
        id = string.format("%d", math.floor(id + 0.5))
    else
        id = tostring(id)
    end
    local args = {
        track = selection.track,
        device = device.path,
        param = id,
    }
    -- Only a built-in, `.sd` or Faust device takes a normalized position. A plug-in's panel
    -- gives its value in the plug-in's own range, and `device.setParam` refuses normalized for
    -- it.
    local builtin = device.kind == "builtin" or device.kind == "sd" or device.kind == "faust"
    if param.kind == "toggle" then
        -- A knob has no on or off halfway: past the middle it is on, below it off.
        local on = value >= 64
        if builtin then
            args.normalized = on and 1 or 0
        else
            args.value = on and param.max or param.min
        end
    elseif builtin and type(param.normalized) == "number" then
        args.normalized = value / 127
    else
        args.value = stepped_value(param, param.min + (value / 127) * (param.max - param.min))
    end
    local ok, error = suhina.command(
        "device.setParam",
        args,
        "launchkey-61-mk4 device " .. tostring(selection.track) .. ":" .. tostring(device.path) .. ":" .. id
    )
    if not ok then
        screen_encoder(index, "Suhina", "Error", screen_text(tostring(error or "failed"), 16))
        transport.error(error)
    end
end

local function mixer_encoder(index, value)
    local id = track_id(index)
    if id == nil then
        return
    end
    if mixer_page == 0 then
        suhina.command(
            "track.setVolume",
            { tracks = { id }, db = fader_db(value) },
            "launchkey-61-mk4 mixer volume " .. id
        )
    else
        suhina.command(
            "track.setPan",
            { tracks = { id }, pan = pan_value(value) },
            "launchkey-61-mk4 mixer pan " .. id
        )
    end
end

local function sends_encoder(index, value)
    local id = track_id(index)
    local ret = transport.return_at(send_index)
    if id == nil or ret == nil then
        return
    end
    -- A track with no send to this return yet gets one: the command makes it, at the level the
    -- encoder was turned to. The return is in the gesture key, so turning another send is
    -- another undo step.
    suhina.command(
        "track.setSend",
        { track = id, ["return"] = ret.id, level = send_db(value) },
        "launchkey-61-mk4 send " .. id .. ":" .. tostring(ret.id)
    )
end

-- Bars and beats for the Transport screens: the project's time signature, or 4/4 before it
-- arrives. They live on `transport` rather than as more chunk locals, as the script is at Lua's
-- local limit.
function transport.bar_beats()
    local text = (not is_nil(info) and type(info.time_signature) == "string") and info.time_signature or "4/4"
    local numerator, denominator = text:match("^(%d+)/(%d+)$")
    numerator, denominator = tonumber(numerator), tonumber(denominator)
    if numerator == nil or denominator == nil or numerator == 0 or denominator == 0 then
        return 4
    end
    return numerator * 4 / denominator
end

function transport.beat_text(beat)
    if type(beat) ~= "number" then
        return ""
    end
    local bar = math.floor(beat / transport.bar_beats()) + 1
    local in_bar = beat - (bar - 1) * transport.bar_beats()
    return string.format("%d.%d", bar, math.floor(in_bar) + 1)
end

-- The loop region as it is now. The subscribed reading can trail a burst of turns, so the
-- encoder reads the project before it moves the point.
function transport.loop()
    local value, error = suhina.read("project.info", {})
    local project = (error == nil and type(value) == "table") and value or info
    if is_nil(project) or is_nil(project.loop) then
        return nil
    end
    if type(project.loop.start) ~= "number" or type(project.loop["end"]) ~= "number" then
        return nil
    end
    return project.loop
end

function transport.move_loop(which, delta)
    local loop = transport.loop()
    local start, finish = 0, transport.bar_beats() * 4
    if loop ~= nil then
        start, finish = loop.start, loop["end"]
    end
    if which == "start" then
        start = math.max(0, math.min(finish - 1, start + delta))
    else
        finish = math.max(start + 1, math.min(120000, finish + delta))
    end
    suhina.command("transport.setLoop", { start = start, ["end"] = finish }, "launchkey-61-mk4 loop " .. which)
    refresh()
end

-- The arrangement's markers, in beat order, for the marker encoder.
function transport.markers()
    local value, error = suhina.read("project.markers", {})
    if error == nil and type(value) == "table" then
        return value
    end
    return {}
end

function transport.move_marker(delta)
    local markers = transport.markers()
    if #markers == 0 then
        transport.marker = "none"
        refresh()
        return
    end
    local beat = (state ~= nil and type(state.beat) == "number") and state.beat or 0
    local target = nil
    if delta > 0 then
        for _, marker in ipairs(markers) do
            if marker.beat > beat + 0.000001 then
                target = marker
                break
            end
        end
        if target == nil then
            target = markers[1]
        end
    else
        for i = #markers, 1, -1 do
            if markers[i].beat < beat - 0.000001 then
                target = markers[i]
                break
            end
        end
        if target == nil then
            target = markers[#markers]
        end
    end
    transport.marker = (not is_nil(target.name)) and target.name or ""
    suhina.command("marker.jump", { index = target.index })
    refresh()
end

function transport.add_marker()
    local beat = (state ~= nil and type(state.beat) == "number") and state.beat or 0
    suhina.command("marker.add", { beat = math.max(0, math.min(120000, beat)) })
    transport.marker = "added"
    refresh()
end

-- Transport mode's relative encoders: position, horizontal and vertical zoom, loop start and
-- end, marker selection, and tempo, with the screens each one shows. The protocol's relative
-- mode pivots on 64: 65 is one step clockwise, 63 one anticlockwise.
local function transport_encoder(index, value)
    local delta = value - 64
    if delta == 0 then
        return
    end
    if index == 0 then
        local current = read_state()
        if current ~= nil and type(current.beat) == "number" then
            -- The monitor keeps the last drained position, so two detents before a look both
            -- read the same beat. While it has not moved since the last detent, continue from
            -- that seek's target; once it moves, it is the truth again.
            local from = current.beat
            if transport.scrub_pending ~= nil and transport.scrub_seen == current.beat then
                from = transport.scrub_pending
            end
            -- An immediate seek: `transport.jump` would snap to the launch quantization while
            -- playing, so a scrub click could jump a bar or more instead of one beat.
            local seen = current.beat
            local beat = math.max(0, math.min(120000, from + delta))
            if suhina.command("transport.setPosition", { beats = beat }) then
                transport.scrub_seen, transport.scrub_pending = seen, beat
            end
        end
    elseif index == 1 then
        transport.zoom_h = delta > 0 and "In" or "Out"
        suhina.command(delta > 0 and "view.zoomHorizontalIn" or "view.zoomHorizontalOut", {})
        refresh()
    elseif index == 2 then
        transport.zoom_v = delta > 0 and "In" or "Out"
        suhina.command(delta > 0 and "view.zoomVerticalIn" or "view.zoomVerticalOut", {})
        refresh()
    elseif index == 3 then
        transport.move_loop("start", delta)
    elseif index == 4 then
        transport.move_loop("end", delta)
    elseif index == 5 then
        transport.move_marker(delta)
    elseif index == 7 then
        set_tempo(current_tempo() + delta, "launchkey-61-mk4 tempo")
    end
end

local function encoder_absolute(controller, value)
    local index = controller - ENCODER_FIRST
    if seq.mode == "sequencer" and shift_down and seq.edit_step ~= nil and index < 4 then
        seq.edit_note(index, value)
        return
    end
    if encoder_mode == "plugin" then
        plugin_encoder(index, value)
    elseif encoder_mode == "mixer" then
        mixer_encoder(index, value)
    elseif encoder_mode == "sends" then
        sends_encoder(index, value)
    end
end

local function encoder_relative(controller, value)
    if encoder_mode == "transport" then
        transport_encoder(controller - TRANSPORT_FIRST, value)
    end
end

-- The fader button above a track, and the ninth button switching the mode.
local function fader_button(controller)
    if controller == FADER_BUTTON_MAIN then
        fader_mode_buttons = (fader_mode_buttons == "arm") and "select" or "arm"
        refresh()
        transport.say("Fader buttons", fader_mode_buttons == "arm" and "Arm" or "Select")
        return
    end
    local track = controller - FADER_BUTTON_FIRST
    local id = track_id(track)
    if id == nil then
        return
    end
    if fader_mode_buttons == "arm" then
        local strip = strip_of(track)
        local armed = strip ~= nil and strip.armed == true
        suhina.command("track.setArm", { track = id, armed = not armed })
    else
        suhina.command("track.select", { track = id })
    end
end

local function bank_tracks(direction)
    track_offset = track_offset + direction * TRACKS
    clamp_window()
    refresh()
    local first = track_offset + 1
    local last = track_offset + TRACKS
    if not is_nil(grid) and type(grid.tracks) == "table" and #grid.tracks > 0 then
        last = math.min(last, #grid.tracks)
    end
    transport.say("Tracks", tostring(first) .. "-" .. tostring(last))
end

local function scroll_tracks(direction)
    if shift_down then
        bank_tracks(direction)
    elseif direction < 0 then
        suhina.command("track.selectPrevious")
    else
        suhina.command("track.selectNext")
    end
end

local function encoder_bank(direction)
    if encoder_mode == "plugin" then
        if shift_down then
            local ok = true
            if direction < 0 then
                ok = suhina.command("device.selectPrevious")
            else
                ok = suhina.command("device.selectNext")
            end
            -- The new device's reading arrives with the selection; the notice waits for it.
            transport.device_popup = ok == true
        else
            local dials = device_dials()
            local last = last_bank(dials)
            bank = math.max(0, math.min(last, bank + direction))
            refresh()
            local count = dials and #dials or 0
            if count > 0 then
                local first = bank * TRACKS + 1
                transport.say("Bank", tostring(first) .. "-" .. tostring(math.min(count, first + TRACKS - 1)))
            else
                transport.say("Bank", "No dials")
            end
        end
    elseif encoder_mode == "mixer" then
        mixer_page = (direction < 0) and 0 or 1
        refresh()
        transport.say("Mixer", mixer_page == 0 and "Volume" or "Pan")
    elseif encoder_mode == "sends" then
        local count = send_count()
        if count > 0 then
            send_index = math.max(0, math.min(count - 1, send_index + direction))
            refresh()
            local ret = transport.return_at(send_index)
            transport.say("Sends", ret ~= nil and ret.name or "No returns")
        end
    end
end

local function pad_bank(direction)
    if seq.mode == "sequencer" then
        if seq.function_down then
            if direction < 0 then
                seq.double_content()
            else
                seq.cycle_grid()
            end
            return
        end
        if shift_down and seq.edit_step ~= nil then
            seq.edit_move(direction)
            return
        end
        seq.page = math.max(0, math.min(seq.max_page(), seq.page + direction))
        refresh()
        return
    end
    scene_offset = scene_offset + direction
    clamp_window()
    refresh()
end

local function scene_launch_button()
    if seq.mode == "sequencer" then
        seq.selecting = not seq.selecting
        seq.edit_step = nil
        if seq.selecting then
            transport.say("Select Clip", "Press a pad")
        else
            seq.show_mode()
        end
        refresh()
        return
    end
    if shift_down then
        suhina.command("launcher.stopAll")
        return
    end
    local row = scene_row(0)
    if row == nil then
        return
    end
    if scene_playing(0) then
        suhina.command("scene.stop", { scene = { id = row.scene_id } })
    else
        suhina.command("scene.launch", { scene = { id = row.scene_id } })
    end
end

local function function_button()
    if seq.mode == "sequencer" then
        -- The lower row is the step editor: it has no pages to change, and the press is said
        -- so rather than seeming dead.
        screen_set(SCREEN_GLOBAL, 0, "Lower row")
        screen_set(SCREEN_GLOBAL, 1, "Step editor")
        screen_trigger(SCREEN_GLOBAL)
        return
    end
    if page == PAGE_CLIP then
        page = PAGE_STOP
    elseif page == PAGE_STOP then
        page = PAGE_MUTE
    elseif page == PAGE_MUTE then
        page = PAGE_SOLO
    else
        page = PAGE_CLIP
    end
    local name = (page == PAGE_STOP and "Stop")
        or (page == PAGE_MUTE and "Mute")
        or (page == PAGE_SOLO and "Solo")
        or "Clip"
    screen_set(SCREEN_GLOBAL, 0, "Lower row")
    screen_set(SCREEN_GLOBAL, 1, name)
    screen_trigger(SCREEN_GLOBAL)
    refresh()
end

-- The selected Launcher clip while the pads are in the sequencer: Play launches it and Stop
-- stops its track. An arrangement clip, or the clip launcher's own view, keeps the transport's
-- Play and Stop.
function seq.transport_clip()
    if seq.mode ~= "sequencer" then
        return nil
    end
    -- The Arrangement view keeps the transport's Play and Stop even while the pads show the
    -- sequencer; only the Launcher's own Play/Stop launch the selected clip.
    if not is_nil(info) and info.view == "arrangement" then
        return nil
    end
    local clip = seq.selected()
    if clip == nil or is_nil(clip.scene) or is_nil(clip.track) then
        return nil
    end
    return clip
end

function seq.stop_clip(clip)
    suhina.command("track.stop", { track = clip.track })
end

local function transport_button(controller, timestamp)
    local clip = seq.transport_clip()
    if controller == PLAY then
        if clip ~= nil then
            local playing = seq.playing_scene(clip.track)
            local queued = seq.queued_scene(clip.track)
            if shift_down and state ~= nil and state.running == true then
                seq.stop_clip(clip)
            elseif state == nil or state.running ~= true or (playing ~= clip.scene and queued ~= clip.scene) then
                suhina.command("clip.launch", { track = clip.track, scene = clip.scene })
            end
            return
        end
        if shift_down and state ~= nil and state.running == true then
            -- Pause/continue: the marker stays where the transport stopped, so Play resumes
            -- from there rather than from the start marker.
            suhina.command("transport.stop", { ["return"] = "here" })
        else
            suhina.command("transport.play")
        end
    elseif controller == STOP then
        if clip ~= nil then
            seq.stop_clip(clip)
        else
            local now = timestamp or 0
            if now > 0 and transport.last_stop_at ~= nil and now >= transport.last_stop_at
                and now - transport.last_stop_at < 400000 then
                -- A second Stop within four tenths of a second returns to the start.
                suhina.command("transport.setPosition", { beats = 0 })
                transport.scrub_seen, transport.scrub_pending = nil, nil
                transport.last_stop_at = nil
            else
                suhina.command("transport.stop")
                transport.last_stop_at = now > 0 and now or nil
            end
        end
    elseif controller == RECORD then
        -- The Session view records into the selected empty slot; the Arrangement view keeps
        -- the transport's arrangement record, as the device's own manual describes.
        if not is_nil(info) and info.view == "session" then
            local slot = seq.slot()
            if slot == nil then
                transport.error("Select a slot")
                return
            end
            if transport.slot_take(slot.track, slot.scene) then
                suhina.command("clip.launch", { track = slot.track, scene = slot.scene })
            else
                local ok, failure = suhina.command("clip.record", { track = slot.track, scene = slot.scene })
                if not ok then
                    transport.error(failure)
                end
            end
        else
            local on = not (record_state ~= nil and record_state.arrangement == true)
            suhina.command("transport.record", { on = on })
        end
    elseif controller == LOOP then
        local enabled = not (not is_nil(info) and not is_nil(info.loop) and info.loop.enabled == true)
        suhina.command("transport.setLoopEnabled", { enabled = enabled })
    elseif controller == METRONOME then
        -- Toggle in the session, so a fast second press before the subscribed state returns
        -- still toggles instead of sending the same value again.
        suhina.command("transport.setMetronome", {})
    elseif controller == UNDO then
        if shift_down then
            suhina.command("edit.redo")
        else
            suhina.command("edit.undo")
        end
    end
end

local function button(controller, timestamp)
    if controller == PLAY or controller == STOP or controller == RECORD or controller == LOOP
        or controller == METRONOME or controller == UNDO then
        transport_button(controller, timestamp)
    elseif controller == TRACK_PREVIOUS then
        scroll_tracks(-1)
    elseif controller == TRACK_NEXT then
        scroll_tracks(1)
    elseif controller == TRACK_PREVIOUS_SHIFTED then
        bank_tracks(-1)
    elseif controller == TRACK_NEXT_SHIFTED then
        bank_tracks(1)
    elseif controller == ENCODER_UP then
        encoder_bank(-1)
    elseif controller == ENCODER_DOWN then
        encoder_bank(1)
    elseif controller == PAD_UP then
        -- The sequencer's Function shortcut comes first: with the encoders in Transport mode
        -- it doubles the clip, while an unmodified Pad Up still adds a marker there.
        if seq.mode == "sequencer" and seq.function_down then
            pad_bank(-1)
        elseif encoder_mode == "transport" then
            transport.add_marker()
        else
            pad_bank(-1)
        end
    elseif controller == PAD_DOWN then
        pad_bank(1)
    elseif controller == SCENE_LAUNCH then
        scene_launch_button()
    elseif controller == FUNCTION then
        function_button()
    elseif controller == CAPTURE then
        -- The command reports why it could not: no empty slot selected, a track that is not
        -- MIDI, or no notes in the last eight bars.
        local ok, error = suhina.command("clip.capture", {})
        if not ok then
            transport.error(error)
        end
    elseif controller == QUANTISE then
        -- The selected clip's notes, with the piano roll's default quantize settings.
        local ok, error = suhina.command("clip.quantize", {})
        if not ok then
            transport.error(error)
        end
    end
end

-- A pad press: the upper row always launches clips; the lower row does what its page says.
-- While Shift is held, the DAW pad (the bottom-left one, pad 9) turns the pads between the
-- launcher and the selected clip's step editor.
local function pad_press(note, velocity, timestamp)
    if pad_mode ~= PAD_DAW then
        return
    end
    if shift_down then
        if note == PAD_BOTTOM then
            seq.toggle_mode(timestamp)
        elseif seq.mode == "sequencer" and not seq.selecting then
            local step = seq.step(note)
            if step ~= nil then
                seq.edit(step)
            end
        end
        return
    end
    if seq.mode == "sequencer" then
        if seq.selecting then
            seq.select_pad(note)
            return
        end
        if seq.function_down then
            local step = seq.step(note)
            if step ~= nil then
                seq.duplicate(step)
            end
            return
        end
        local step = seq.step(note)
        if step ~= nil then
            seq.toggle(step, velocity, timestamp)
        end
        return
    end
    local track, scene
    if note >= PAD_TOP and note <= PAD_TOP + TRACKS - 1 then
        track, scene = note - PAD_TOP, 0
    elseif note >= PAD_BOTTOM and note <= PAD_BOTTOM + TRACKS - 1 then
        track, scene = note - PAD_BOTTOM, 1
    else
        return
    end
    local id = track_id(track)
    if id == nil then
        return
    end
    if scene == 0 or page == PAGE_CLIP then
        local slot = slot_at(track, scene)
        -- An active take fills an empty slot: its pad ends the take through `clip.launch`,
        -- which handles the open take before it looks for a clip.
        if slot == nil or (is_nil(slot.clip) and not slot_recording(track, scene)) then
            return
        end
        if slot_recording(track, scene) then
            -- A second press on a recording take ends it, not the track.
            suhina.command("clip.launch", { track = id, scene = window_scene(scene) })
        elseif playing_scene(track) == window_scene(scene) or queued_scene(track) == window_scene(scene) then
            suhina.command("track.stop", { track = id })
        else
            suhina.command("clip.launch", { track = id, scene = window_scene(scene) })
        end
        return
    end
    if page == PAGE_STOP then
        suhina.command("track.stop", { track = id })
    elseif page == PAGE_MUTE then
        local strip = strip_of(track)
        local mute = not (strip ~= nil and strip.mute == true)
        suhina.command("track.setMute", { tracks = { id }, mute = mute })
    elseif page == PAGE_SOLO then
        local strip = strip_of(track)
        local solo = not (strip ~= nil and strip.solo == true)
        suhina.command("track.setSolo", { tracks = { id }, solo = solo })
    end
end

-- A Control Change from the controller.
local function cc_received(channel, controller, value, timestamp)
    if channel == CHANNEL_FEATURE then
        if controller == SHIFT_CC then
            shift_down = value > 0
            if not shift_down then
                seq.edit_step = nil
            end
            refresh()
        elseif controller == PAD_MODE_CC then
            local was_drum = seq.drum_mode()
            local changed = pad_mode ~= value
            pad_mode = value
            if value == seq.PAD_DRUM then
                -- Standalone Drum would keep the pads on the regular port; take the DAW
                -- layout so their colors and notes are the script's.
                send(suhina.midi.cc(CHANNEL_FEATURE, 84, 1))
            end
            if changed and seq.drum_mode() then
                -- A fresh Drum page starts with the device's own lights: clear the DAW
                -- layout's LEDs once and forget every Drum color, so the paint below writes
                -- all sixteen pads even when a color matches the one before. Two ticks
                -- repaint once more in case the selection or track reading arrives late.
                clear_pads()
                seq.forget_drum_colors()
                seq.drum_repaint = 2
            end
            if changed then
                if was_drum and not seq.drum_mode() then
                    -- The pads' own source is on channel 9: the default channel would leave
                    -- their notes down in the instrument.
                    suhina.command("midi.play", { kind = "allNotesOff", channel = seq.DRUM_CHANNEL })
                end
                -- A mode chosen on the device names itself. Coming back to the DAW layout
                -- shows the page the pads are on.
                if value == PAD_DAW then
                    seq.show_mode()
                else
                    transport.say("Pad Mode", seq.pad_mode_name(value))
                end
                refresh()
            elseif value == PAD_DAW and shift_down then
                seq.toggle_mode(timestamp)
            end
        elseif controller == ENCODER_MODE_CC then
            set_encoder_mode(value)
        elseif controller == FADER_MODE_CC then
            set_fader_mode(value)
        end
        return
    end
    if channel == CHANNEL_BUTTONS then
        -- The buttons, the fader buttons among them, carry the Shift button's own state too.
        if controller == FUNCTION then
            seq.function_down = value > 0
            if not seq.function_down then
                seq.copied = nil
            end
        end
        if controller == SHIFT_CC then
            shift_down = value > 0
            if not shift_down then
                seq.edit_step = nil
            end
            refresh()
        elseif controller >= FADER_BUTTON_FIRST and controller <= FADER_BUTTON_MAIN then
            if value > 0 then
                fader_button(controller)
            end
        elseif value > 0 then
            button(controller, timestamp)
        end
        return
    end
    if channel ~= CHANNEL_ANALOG then
        return
    end
    if controller >= FADER_FIRST and controller <= FADER_MAIN then
        fader(controller, value)
    elseif controller >= ENCODER_FIRST and controller <= ENCODER_LAST then
        encoder_absolute(controller, value)
    elseif controller >= TRANSPORT_FIRST and controller <= TRANSPORT_LAST then
        encoder_relative(controller, value)
    end
end

-- The encoder bank arrows light where there is another page.
local function encoder_bank_lights()
    if encoder_mode == "plugin" then
        return bank > 0 and WHITE or OFF, bank < last_bank(device_dials()) and WHITE or OFF
    elseif encoder_mode == "mixer" then
        return mixer_page == 0 and WHITE or OFF, mixer_page == 1 and WHITE or OFF
    elseif encoder_mode == "sends" then
        return send_index > 0 and WHITE or OFF, send_index < send_count() - 1 and WHITE or OFF
    end
    return OFF, OFF
end

local function refresh_buttons()
    -- Transport and workflow: the active state is bright, the other dim, so the pair reads
    -- even on the buttons' single-color LEDs.
    button_led(PLAY, (state ~= nil and state.running == true) and WHITE or WHITE_DIM)
    button_led(STOP, (state ~= nil and state.running ~= true) and WHITE or WHITE_DIM)
    local recording = record_state ~= nil and record_state.arrangement == true
    if not recording and not is_nil(info) and info.view == "session" then
        local slot = seq.slot()
        recording = slot ~= nil and transport.slot_take(slot.track, slot.scene)
    end
    button_led(RECORD, recording and RED or DIM_RED)
    button_led(LOOP, (not is_nil(info) and not is_nil(info.loop) and info.loop.enabled == true) and YELLOW or WHITE_DIM)
    button_led(METRONOME, (state ~= nil and state.metronome == true) and WHITE or WHITE_DIM)
    local undo = (not is_nil(info) and not is_nil(info.can_undo) and info.can_undo == true)
        or (shift_down and not is_nil(info) and not is_nil(info.can_redo) and info.can_redo == true)
    button_led(UNDO, undo and WHITE or WHITE_DIM)
    local capture_notes = (not is_nil(info) and type(info.capture_notes) == "number") and info.capture_notes or 0
    button_led(CAPTURE, capture_notes > 0 and WHITE or OFF)
    local quantizable = not is_nil(selection) and not is_nil(selection.clip) and selection.clip.kind == "notes"
    button_led(QUANTISE, quantizable and WHITE or OFF)

    -- The track bank: previous and next light while another track is there.
    local index = selection_index()
    local last = is_nil(grid) and 0 or math.max(0, #grid.tracks - 1)
    button_led(TRACK_PREVIOUS, (index ~= nil and index > 0) and WHITE or WHITE_DIM)
    button_led(TRACK_NEXT, (index ~= nil and index < last) and WHITE or WHITE_DIM)

    -- Pad and encoder banks; the pad arrows page the sequencer's steps while it shows.
    if seq.mode == "sequencer" then
        button_led(PAD_UP, (seq.page > 0) and WHITE or WHITE_DIM)
        button_led(PAD_DOWN, (seq.page < seq.max_page()) and WHITE or WHITE_DIM)
    else
        button_led(PAD_UP, (scene_offset > 0) and WHITE or WHITE_DIM)
        button_led(PAD_DOWN, (not is_nil(grid) and scene_offset + SCENES < #grid.scenes) and WHITE or WHITE_DIM)
    end
    local up, down = encoder_bank_lights()
    button_led(ENCODER_UP, up == OFF and WHITE_DIM or up)
    button_led(ENCODER_DOWN, down == OFF and WHITE_DIM or down)

    -- The scene's own button, and the lower row's page, which a sequencer leaves alone.
    if seq.mode == "sequencer" then
        button_led(SCENE_LAUNCH, seq.selecting and GREEN or WHITE_DIM)
        button_led(FUNCTION, OFF)
    else
        if scene_playing(0) then
            button_led(SCENE_LAUNCH, GREEN)
        elseif scene_has_clips(0) then
            button_led(SCENE_LAUNCH, WHITE)
        else
            button_led(SCENE_LAUNCH, OFF)
        end
        if page == PAGE_STOP then
            button_led(FUNCTION, RED)
        elseif page == PAGE_MUTE then
            button_led(FUNCTION, YELLOW)
        elseif page == PAGE_SOLO then
            button_led(FUNCTION, BLUE)
        else
            button_led(FUNCTION, OFF)
        end
    end

    -- The fader buttons: arm or select, and the ninth button's mode.
    for track = 0, TRACKS - 1 do
        local controller = FADER_BUTTON_FIRST + track
        local id = track_id(track)
        if id == nil then
            button_led(controller, OFF)
        elseif fader_mode_buttons == "arm" then
            local strip = strip_of(track)
            button_led(controller, (strip ~= nil and strip.armed == true) and RED or DIM_RED)
        else
            local selected = not is_nil(selection) and selection.track == id
            local strip = strip_of(track)
            button_led(controller, selected and WHITE or nearest_color(strip ~= nil and strip.color or nil))
        end
    end
    button_led(FADER_BUTTON_MAIN, fader_mode_buttons == "arm" and RED or WHITE)
end

-- Tells the window which slots this surface sees, for its outline in the Launcher.
local function report_window()
    if not surface.open or is_nil(grid) then
        return
    end
    -- Another project with the same grid and offsets is another window: only a change from
    -- one known project to another clears the cache, so the startup reading's late id does
    -- not report the same window twice.
    local project = (not is_nil(info) and info.project_id ~= nil) and tostring(info.project_id) or nil
    if project ~= nil then
        if surface.project ~= nil and project ~= surface.project then
            surface.reported = nil
        end
        surface.project = project
    end
    local key = tostring(#grid.tracks) .. ":" .. tostring(#grid.scenes) .. ":"
        .. tostring(track_offset) .. ":" .. tostring(scene_offset)
    local failed = "failed:" .. key
    if key == surface.reported or (surface.reported == failed and (transport.window_retry or 0) > 0) then
        return
    end
    local ok = suhina.command("surface.setWindow", {
        id = "launchkey-61-mk4",
        name = "Launchkey 61 MK4",
        track = track_offset,
        scene = scene_offset,
        tracks = TRACKS,
        scenes = SCENES,
    })
    if ok then
        surface.reported = key
    else
        -- A refused outline (the project's cap) is not reported: retry after the backoff, or
        -- sooner when the window itself changes.
        surface.reported = failed
        transport.window_retry = 30
    end
end

-- The selected track's name and volume, with M/S/R for mute, solo and record arm. A fader's
-- own temporary display still covers the volume while it moves; the stationary display returns
-- to this line.
local function screen_value(strip)
    if strip == nil then
        return "Vol -inf"
    end
    local value = "Vol -inf"
    if type(strip.volume_db) == "number" and strip.volume_db > -150 then
        value = string.format("Vol %.1f dB", strip.volume_db)
    end
    local flags = ""
    if strip.mute == true then
        flags = flags .. "M "
    end
    if strip.solo == true then
        flags = flags .. "S "
    end
    if strip.armed == true then
        flags = flags .. "R "
    end
    return flags .. value
end

-- The eight encoders' contextual screens, by the mode and page they show now: the track's
-- name, the parameter's short name and its value, which the device brings up as each knob turns.
local function screen_encoders()
    if encoder_mode == "plugin" then
        local dials = device_dials()
        local title = "Suhina"
        if not is_nil(selection) and not is_nil(selection.track_name) then
            title = selection.track_name
        end
        for index = 0, TRACKS - 1 do
            local param = dials and dials[bank * TRACKS + index + 1] or nil
            if param ~= nil then
                screen_encoder(index, title, param_name(param), param_value(param))
            else
                screen_encoder(index, title, "", "")
            end
        end
    elseif encoder_mode == "mixer" then
        for index = 0, TRACKS - 1 do
            local strip = strip_by_id(track_id(index))
            if strip == nil then
                screen_encoder(index, "", "", "")
            elseif mixer_page == 0 then
                screen_encoder(index, strip.name, "Volume", db_text(strip.volume_db))
            else
                screen_encoder(index, strip.name, "Pan", pan_text(strip.pan))
            end
        end
    elseif encoder_mode == "sends" then
        local ret = transport.return_at(send_index)
        local ret_name = ret ~= nil and ret.name or ""
        for index = 0, TRACKS - 1 do
            local strip = strip_by_id(track_id(index))
            local send = send_of(index)
            if strip == nil then
                screen_encoder(index, "", "", "")
            else
                local level = (send ~= nil and not is_nil(send.level_db)) and db_text(send.level_db) or "-inf"
                screen_encoder(index, strip.name, ret_name, level)
            end
        end
    elseif encoder_mode == "transport" then
        local loop = (not is_nil(info) and not is_nil(info.loop)) and info.loop or nil
        local position = (state ~= nil and type(state.position) == "string") and state.position
            or ((state ~= nil and type(state.beat) == "number") and transport.beat_text(state.beat) or "")
        local start = loop and transport.beat_text(loop.start) or ""
        local finish = loop and transport.beat_text(loop["end"]) or ""
        local tempo = state ~= nil and type(state.tempo_bpm) == "number" and state.tempo_bpm or nil
        local zoom_h = (not is_nil(info) and type(info.zoom_h) == "number" and info.zoom_h > 0)
            and string.format("%.0f pt", info.zoom_h) or transport.zoom_h
        local zoom_v = (not is_nil(info) and type(info.zoom_v) == "number" and info.zoom_v > 0)
            and string.format("%.0f px", info.zoom_v) or transport.zoom_v
        screen_encoder(0, "Transport", "Position", position)
        screen_encoder(1, "Transport", "Zoom H", zoom_h)
        screen_encoder(2, "Transport", "Zoom V", zoom_v)
        screen_encoder(3, "Transport", "Loop Start", start)
        screen_encoder(4, "Transport", "Loop End", finish)
        screen_encoder(5, "Transport", "Marker", transport.marker)
        screen_encoder(6, "Transport", "", "")
        screen_encoder(7, "Transport", "Tempo", tempo and string.format("%.1f BPM", tempo) or "")
    else
        for index = 0, TRACKS - 1 do
            screen_encoder(index, "", "", "")
        end
    end
end

-- The selected track's identity, for the pop-up: a track's id, "main" for the main channel,
-- or nil when nothing is selected.
local function selected_track_key()
    if is_nil(selection) then
        return nil
    end
    if is_nil(selection.track) then
        return "main"
    end
    return tostring(selection.track)
end

-- Writes the selected track to the stationary screen and, on a track change, brings the global
-- temporary screen up so the new track is seen at once; a parameter or fader change only updates
-- the stationary line behind the device's own value display.
local function screen_track(show)
    local name, value = "Suhina", "Select a track"
    if not is_nil(selection) then
        if not is_nil(selection.track_name) then
            name = selection.track_name
        end
        if is_nil(selection.track) then
            value = "Main output"
        else
            value = screen_value(strip_by_id(selection.track))
        end
    end
    name = screen_text(name, 16)
    value = screen_text(value, 16)
    local key = name .. "\0" .. value
    if key ~= screen_cache then
        screen_cache = key
        screen_set(SCREEN_STATIONARY, 0, name)
        screen_set(SCREEN_STATIONARY, 1, value)
    end
    if show then
        screen_set(SCREEN_GLOBAL, 0, name)
        screen_set(SCREEN_GLOBAL, 1, value)
        screen_trigger(SCREEN_GLOBAL)
    end
end

refresh = function()
    clamp_window()
    if selection ~= nil then
        sync_bank()
    end
    draw_pads()
    refresh_buttons()
    report_window()
    screen_track(false)
    screen_encoders()
end

-- The ports opening and closing.
suhina.on_ports(function(inputs, outputs)
    surface.inputs, surface.outputs = inputs, outputs
    surface.out = outputs[1]
    surface.open = #inputs + #outputs > 0
    if not surface.open then
        surface.reported = nil
        surface.project = nil
        transport.window_retry = nil
        leds = {}
        screen_cache = nil
        screen_selected_track = nil
        screen_encoder_cache = {}
        if seq.token ~= nil then
            suhina.unsubscribe(seq.token)
            kinds[seq.token] = nil
            seq.token = nil
        end
        seq.mode = "clip"
        seq.current, seq.notes, seq.page = nil, nil, 0
        seq.requested, seq.viewed, seq.edit_step = nil, nil, nil
        seq.drum_repaint = 0
        -- A Drum pad still held when the cable goes must not stay down in the instrument.
        suhina.command("midi.play", { kind = "allNotesOff", channel = seq.DRUM_CHANNEL })
        suhina.command("surface.clearWindow", { id = "launchkey-61-mk4" })
        return
    end
    -- The device may hold LEDs from before, and its modes may have been changed elsewhere:
    -- the mode messages put it in the DAW layout, Plugin encoders and Volume faders before
    -- the first refresh writes the lights.
    leds = {}
    pad_mode = PAD_DAW
    encoder_mode = "plugin"
    fader_mode = "volume"
    page = PAGE_CLIP
    mixer_page = 0
    send_index = 0
    bank = 0
    bank_device = nil
    fader_mode_buttons = "arm"
    shift_down = false
    seq.function_down = false
    surface.reported = nil
    transport.window_retry = nil
    screen_cache = nil
    screen_selected_track = nil
    screen_encoder_cache = {}
    if seq.token ~= nil then
        suhina.unsubscribe(seq.token)
        kinds[seq.token] = nil
        seq.token = nil
    end
    seq.mode = "clip"
    seq.current, seq.notes, seq.page = nil, nil, 0
    seq.requested, seq.viewed, seq.edit_step = nil, nil, nil
    seq.grid = 1
    seq.STEP_BEATS = seq.GRIDS[1].beats
    seq.STEP_PAGE_BEATS = seq.STEPS * seq.STEP_BEATS
    seq.selecting = false
    seq.copied = nil
    seq.scale_key = nil
    seq.drum_repaint = 0
    send(DAW_MODE_ON)
    send(suhina.midi.cc(CHANNEL_FEATURE, PAD_MODE_CC, PAD_DAW))
    send(suhina.midi.cc(CHANNEL_FEATURE, ENCODER_MODE_CC, ENCODER_PLUGIN))
    send(suhina.midi.cc(CHANNEL_FEATURE, FADER_MODE_CC, FADER_VOLUME))
    -- The Drum pads take the DAW's layout (Programmer's Reference, CC 84 = 1), so the script
    -- owns their colors and forwards their notes through `midi.play`; the keyboard stays on
    -- the regular MIDI port with Suhina.
    send(suhina.midi.cc(CHANNEL_FEATURE, 84, 1))
    screen_configure(SCREEN_STATIONARY, SCREEN_NAME_VALUE)
    screen_configure(SCREEN_GLOBAL, SCREEN_NAME_VALUE)
    for target = ENCODER_SCREEN_FIRST, ENCODER_SCREEN_LAST do
        screen_configure(target, SCREEN_THREE_LINE)
    end
    -- The faders' own temporary displays would show the raw number over our track/volume
    -- pop-up, so their automatic change and touch displays are turned off; the global pop-up
    -- is the only one that names a fader move.
    for target = FADER_FIRST, FADER_MAIN do
        screen_configure(target, SCREEN_NAME_VALUE, false)
    end
    -- The device's own pad-mode display names: the DAW page and Drum.
    screen_set(seq.SCREEN_PAD_NAME, 0, seq.mode == "sequencer" and "Sequencer" or "Clip")
    screen_set(seq.SCREEN_DRUM_NAME, 0, "Drum")
    reset_pads()
    refresh()
    seq.sync_scale()
    screen_track(true)
    screen_selected_track = selected_track_key()
end)

-- Two looks after a Drum page opens repaint it once more, in case the selection or the track
-- list was still arriving when the mode report landed.
suhina.on_tick(function()
    -- A refused window report is tried again after a short wait, so a full project does not
    -- take a command every look and does not stay without its outline either.
    if transport.window_retry ~= nil and transport.window_retry > 0 then
        transport.window_retry = transport.window_retry - 1
        if transport.window_retry == 0 then
            surface.reported = nil
            report_window()
        end
    end
    if seq.drum_repaint > 0 then
        seq.drum_repaint = seq.drum_repaint - 1
        if seq.drum_mode() then
            seq.forget_drum_colors()
            seq.draw_drum()
        end
    end
end)

suhina.on_port_message(function(bytes, port, timestamp)
    local message = suhina.midi.parse(bytes)
    if message == nil then
        return
    end
    -- Answer on the device that sent this: two connected controllers each get their own
    -- lights, and the one last touched keeps them for state-driven refreshes.
    local paired = paired_output(port)
    if paired ~= nil then
        surface.out = paired
    end
    if message.kind == "note_on" or message.kind == "note_off" then
        if message.channel == seq.DRUM_CHANNEL and seq.drum_mode() then
            local velocity = message.kind == "note_on" and message.velocity or 0
            seq.drum_press(message.note, velocity)
        elseif message.channel == 0 and message.kind == "note_on" and message.velocity > 0 then
            pad_press(message.note, message.velocity, timestamp)
        end
    elseif message.kind == "cc" then
        cc_received(message.channel, message.controller, message.value, timestamp)
    end
end)

suhina.on_state(function(token, value)
    local kind = kinds[token]
    if kind == "grid" then
        grid = value
        follow_selection()
    elseif kind == "state" then
        state = value
    elseif kind == "strips" then
        strips = value
    elseif kind == "selection" then
        selection = value
        follow_selection()
    elseif kind == "record" then
        record_state = value
    elseif kind == "info" then
        info = value
        seq.sync_scale()
    elseif kind == "notes" then
        seq.notes = value
    end
    if kind == "selection" or kind == "grid" then
        seq.sync()
    end
    refresh()
    if kind == "selection" then
        local key = selected_track_key()
        if key ~= screen_selected_track then
            screen_selected_track = key
            screen_track(true)
        end
        -- A device stepped to with Shift + Encoder Bank: its reading just arrived.
        if transport.device_popup then
            transport.device_popup = false
            local device = selected_device()
            local title = (not is_nil(selection) and not is_nil(selection.track_name)) and selection.track_name or "Suhina"
            transport.say(title, device ~= nil and device.name or "No device")
        end
    end
end)

local function subscribe(id, kind)
    kinds[suhina.subscribe(id)] = kind
end

subscribe("project.launcher", "grid")
subscribe("launcher.state", "state")
subscribe("project.tracks", "strips")
subscribe("project.selection", "selection")
subscribe("record.state", "record")
subscribe("project.info", "info")

-- The controller's own quit reset: every pad and button LED off, then DAW mode left, so the
-- surface is dark and back in its standalone mode when the app is gone. It stays well under
-- the protocol's 4096-message and 64 KiB caps.
local quit_reset = {}
for channel = 0, 2 do
    for note = PAD_TOP, PAD_TOP + TRACKS - 1 do
        quit_reset[#quit_reset + 1] = suhina.midi.note_on(channel, note, 0)
    end
    for note = PAD_BOTTOM, PAD_BOTTOM + TRACKS - 1 do
        quit_reset[#quit_reset + 1] = suhina.midi.note_on(channel, note, 0)
    end
end
for controller = 0, 127 do
    quit_reset[#quit_reset + 1] = suhina.midi.cc(CHANNEL_LED, controller, 0)
    quit_reset[#quit_reset + 1] = suhina.midi.cc(3, controller, 0)
end
quit_reset[#quit_reset + 1] = screen_message(SCREEN_CONFIGURE, SCREEN_STATIONARY, SCREEN_CANCEL, nil)
quit_reset[#quit_reset + 1] = screen_message(SCREEN_CONFIGURE, SCREEN_GLOBAL, SCREEN_CANCEL, nil)
for target = ENCODER_SCREEN_FIRST, ENCODER_SCREEN_LAST do
    quit_reset[#quit_reset + 1] = screen_message(SCREEN_CONFIGURE, target, SCREEN_CANCEL, nil)
end
quit_reset[#quit_reset + 1] = DAW_MODE_OFF
suhina.quit_reset(quit_reset)
