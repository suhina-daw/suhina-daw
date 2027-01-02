---
description: Self-contained device canvases, image assets, drawing expressions and programmable parameter controls
read_when: custom SDK control, device background, icon, photo, texture, XY pad, drawing API, image asset
type: spec
status: current
last_verified: 2027-01-02
covers:
  - crates/device-sdk/src/builtin.rs
  - crates/device-registry/src/lib.rs
  - crates/session/src/rack.rs
  - crates/ui/src/app.rs
  - crates/device-sdk/src/ui/author.rs
  - crates/device-sdk/src/ui/widgets.rs
  - crates/device-sdk/src/ui.rs
  - crates/ui/src/detail/device_canvas.rs
  - crates/ui/src/detail/strands.rs
  - crates/ui/src/kit/strands.rs
  - crates/ui-gpu/src/strands.rs
  - crates/ui-gpu/src/strands.wgsl
  - crates/ui/src/detail/device_widgets.rs
  - crates/ui/src/detail/detail_view.rs
  - crates/device-sdk/examples/custom_panel.rs
  - crates/device-sdk/examples/orbit_filter.rs
---

# Custom device panels

## Compact and expanded panels

Every device has a compact panel in the device chain, at most 168 px high (the detail area's
default 200 px less the 20 px header and 6 px padding above and below). Its width is the
author's, 260 px by default. A device without a canvas shows its generated parameter list,
in columns 260 px wide and up to 168 px tall: a list longer than two columns shows those two,
with a line between columns, and a chevron beside the header's switch opens the rest (Settings ›
Devices › Long parameter lists: further columns to the right, or scrolling down in the two). Stock controls a canvas leaves shown sit in the
same columns to the canvas's right. In a row a device is as wide as its canvas and columns plus
12 px (220 px at least, 272 px for one column); the stacked column is 272 px wide by default. A
smaller detail area or column scrolls the panel. A panel a theme sizes with `.device { width }`
and no canvas keeps one column that follows that width and scrolls.

A built-in layout may use `#page` for host-local navigation (0..15, initially zero). Only a
button with a linear X binding and a `Set` or `Expand` gesture may write it; drawing and
visibility expressions may read it. The compact and expanded canvases share the selection for
their project, track and complete device address. It is view state: no DSP parameter,
automation or undo entry. A page button also runs `device.showPage`, which keeps the page with the
project (its `panel_pages`, [project file](suhina-format.md)) outside the undo history, so the
panel opens on that page again, after the project is reopened too; undo and redo leave it as it
is. `.sd` version 6 does not accept this writable host binding.
The [Instrument editor](instrument-editor.md) uses it for Play, Model and Sample.

A device may also have an expanded panel: one larger fixed-size canvas (`device.expanded` in a
`.sd` file, `expanded` in a built-in's layout), with the same fields and limits as the compact one.
A device with one has a button beside the X in its header, labelled **Expand** *name* (and
**Close** *name*'s **expanded panel** while it is open). The panel opens as a window over the
workspace (the browser, the views and the detail area), its canvas with the device's name and a
close button (**Close expanded panel**) along its top, so everything around it stays in use. It
starts centered on the main area at the canvas's own size, or as large as fits when the
workspace is smaller. Dragging its top row moves it anywhere in the workspace, and a double click
there centers it again. Dragging its bottom right corner resizes it: the canvas scales as a
whole with the window, keeping its shape (drawings, controls, text and pointer input alike),
from 0.4 to 3 times its size, and a double click on the corner gives it its own size again. Its
place and size are kept per device while the app runs. An expanded canvas with `"strip": true` opens
instead as a strip at the bottom of the main area, over the device row, its canvas scaled to the
strip on each axis, up or down, as a strip has no scroll bar (drawings, controls and pointer input alike; text and line widths by the smaller
axis). The strip starts as tall as the canvas at the strip's width; dragging its header up or down
changes its height, up to the whole main area (kept per device while the app runs), and a
double click on the header fits it again. A strip with a display stops while it can still be read
and dragged on: with an `eq_curve`, at a display of 200 points; with a `handle` (Multiband's
crossovers), at the height its canvas was drawn at, up to that same least. Any other strip goes
down to 80 points. A canvas with `"accent_on": true` fills a
button that is on with the theme's accent rather than the control's active color. The close button, Escape or a second click on
the header button closes it (Escape only while no menu is open anywhere in the window, a band's
menu in another device of the chain too, and nothing is typed: that Escape closes the menu or
lets the typing go first), and it closes by itself when its device is no longer shown (another
track selected, the device removed). Its controls send the same `device.setParam` as the compact
panel's, so undo, automation and presets do not depend on which is open. A compact panel's
canvas scrolls and never scales; an expanded one scales only with its window or strip. A canvas
with a host-drawn display that lays out from its own rectangle (the EQ's `eq_curve`) follows its
room instead: given a taller place (up to 1200 points) the canvas grows to it, that widget with
it, and its other controls keep their places and sizes.

## Layouts for built-in devices

A built-in effect, instrument or MIDI effect has no `.sd` file. Its panel comes from
`suhina_device_registry::panel(id)`: its parameters from the device's `DeviceInfo`, in order,
and its layout (`suhina_device_sdk::builtin::Layout`) when it has one. A layout holds only:

- `ui`: the compact canvas (`null` keeps the generated list in the chain);
- `expanded`: the expanded canvas;
- `parameters`: by parameter id, how each is presented: `control` and the `.sd` parameter `ui`
  fields. A choice keeps the device's labels unless the layout gives its own.

It never declares a parameter: name, range, unit, scale and default are the device's. A layout
is refused when it names a parameter its device lacks, gives one a control its range does not allow
(a logarithmic slider below zero, a toggle outside 0..1), or draws a canvas the rules here refuse;
the registry then shows the generated list. The registry's tests fail on such a layout, so a
shipped one cannot drift from its device. A device crate gives its layout in Rust (the Sampler's
`layout()`) or as `devices/<name>/panel.json`, named in its row of `suhina_device_registry::ENTRIES`:

```json
{
  "ui": { "size": [260, 168], "controls": [ ... ] },
  "parameters": { "gain": { "control": "knob", "ui": { "decimals": 1 } } }
}
```

The generated list gives a continuous parameter a slider (logarithmic on a logarithmic scale), a
toggle a check box, a whole number a stepped slider and a choice a menu of its labels. A plug-in
gets the same list from the parameters its host lists, under its editor button while its editor is
not inside the panel: hidden and read-only parameters are left out, a switch is a check box and a
stepped parameter moves in its steps; the value shows as the plug-in writes it until it is changed
here. The list is read again every two seconds while the panel shows, in the background, so a
change in the plug-in's own editor reaches it.

## Rust control constructors

`CustomControl` provides `number`, `dial`, `toggle`, `set_button`, `menu`, `value_menu`,
`label` and `separator` constructors. They construct the existing serialized controls, with
standard defaults for gestures, bindings and drawings; the host interaction and theme paths
are unchanged. `widget` is the lower-level passive-widget constructor for custom composition.
Number/dial controls bind the vertical axis; toggle, set-button and menu controls bind X.
Number/dial defaults include the standard precision/reset tooltip and a default accessible
name, which authors should override when the parameter id is not a meaningful label.

Configure a control before inserting it; no operation implicitly edits the panel's last control:

```rust
let control = CustomControl::number("time_left", [64., 48., 50., 24.])
    .name("Left delay time")
    .logarithmic(true)
    .visible_when(UiValue::parameter("sync_left", false).equals(0.));
ui.controls.push(control);
```

Chainable `bounds`, `id`, `name`, `tooltip`, `visible_when`, `active_when` and `logarithmic` setters retain ordinary
`CustomControl` fields for custom X/Y bindings. Fallible `format`, `decimals`, `prefix` and
`off_label` setters configure supported widgets and return an error on an incompatible widget;
precision must be within 0..8. For example, `.format(TextFormat::Number)?.decimals(2)?`
overrides inherited formatting. `UiBinding` also provides `logarithmic`.
`UiValue::equals` constructs the existing bounded equality expression.

`parameter_metadata(&parameter)` reuses the name and the declared linear/logarithmic control
mapping for matching bindings, leaving other parameter bindings unchanged. Numeric widgets also
inherit `parameter.ui.decimals`; Choice/Radio controls use choice text, a declared `Hz` unit
selects frequency text, and other declarations use number formatting. This never infers the
signal scale from the unit.
Explicit setters applied afterwards override these defaults. Units and choice
labels continue to resolve from parameter metadata in the host. It never guesses a scale from
the id/unit, changes a control id, hides stock parameter rows, or edits a parameter declaration.
Several controls may bind one parameter, but must have distinct control ids; use `.id(...)`
when the default parameter-based identity would collide. Label/separator ids are supplied explicitly.
Set-buttons default to `<parameter>_<value>`; toggles, numbers, dials and menus default to the
parameter id. Bounds, expressions, parameter references and widget contracts still pass through
the existing device UI validator when the graph is saved or compiled. Keyboard operation,
accessibility and gesture-based command/undo behavior are shared with manually built controls.

### Groups with local coordinates

`ControlGroup::new([x, y])?` defines an authoring-only origin. Pass controls with local bounds
through `group.place(control)?` before inserting them. Changing that origin and rebuilding moves
all controls placed through the group, including its captions; local drawing coordinates,
bindings, ids and insertion order remain unchanged. Origins and local bounds must be finite and
nonnegative, with controls at least 8 pixels wide/high and final bounds within 8192 pixels.
The normal graph validator also checks placement against the actual canvas size.

```rust
let tone = ControlGroup::new([384., 0.])?;
ui.controls.push(tone.place(
    CustomControl::number("cutoff", [60., 36., 56., 18.])
        .parameter_metadata(cutoff_parameter)
        .decimals(0)?,
)?);
```

Placement flattens to existing absolute `.sd` bounds. There is no serialized group, runtime
layout engine, automatic resizing or extra renderer path. Delay uses shared origins for TIME,
FEEDBACK, MIX, TONE and MOTION; compatibility tests keep the complete saved panel unchanged.

The `custom_panel` example writes `custom-panel.sd`, whose `device.name` is **Velvet Volume**.
It demonstrates that the file name and the inserted device's name may differ, using a standard
gain control and an explanation inside the panel.

The separate `orbit_filter` example writes `orbit-filter.sd`, named **Orbit Filter**. It demonstrates a
self-contained custom UI: a gradient background, embedded raster texture, a drawn XY pad that
controls cutoff and stereo balance, and a drawn output knob. It hides the generated parameter
controls. Instructions appear inside the authored panel.

Generate the two files with:

```sh
cargo run -p suhina-device-sdk --example custom_panel -- target/sdk-examples/custom-panel.sd
cargo run -p suhina-device-sdk --example orbit_filter -- target/sdk-examples/orbit-filter.sd
```

`device.ui` optionally describes a canvas. It contains size, background RGBA, embedded image
assets, drawing layers, custom controls and a list of parameters hidden from the stock panel.
Everything is stored in the single JSON `.sd` and then embedded in the project. Old files
without a canvas use their existing controls. Built-in SDK widgets and stock parameter controls
read the active Suhina theme at render time; authored drawing colors remain explicit. No external
paths or executable UI code are read from a device file. Rust authors program panels by constructing the SDK's drawing expressions
and input bindings. Normalized expressions can select logarithmic mapping explicitly. Standard controls remain available beside the canvas.

Canvas `size: [width, height]` defaults to `[640, 240]`. Optional
`viewport_size: [width, height]` sets the preferred scrollable device body independently of the
canvas, including node rows and stock controls. Both dimensions use logical pixels in 24..8192.
The host adds a 20-pixel header and 6-pixel padding on each side. Available host space clips the
viewport; oversized contents scroll without scaling. This works in row and stacked layouts. A panel's
scroll is its device's: it stays with the device when another is added, removed or moved before it.
Omitted or null `viewport_size` preserves automatic sizing: row width is at least 220 or canvas
width plus 12, row height fills the detail area; stacked width fills the column (normally 272),
and height fits node rows, canvas and stock controls. Setting `size` does not scale artwork.

A built-in device's layout ships with Suhina and may hold 2048 controls and 32768 drawing commands;
a `.sd` file keeps the limits below. A button with the gesture `"randomize"` and no binding runs
`device.randomize` on its device. A button with `{"expand": 6}` sets its X parameter to 6 and opens the
device's expanded panel. A control with `{"draw": 22}` and a Y binding is one column of a drawing: a press
on it and a drag over its neighbours set each one's Y parameter to the pointer's height, the way between
two frames included, as one undo step; its X binding, if it has one, is set to 22 as well.

Canvas size is 24..8192 logical pixels per axis. Up to 128 custom controls and 1024 total drawing
commands are accepted. Each control has a unique id, accessible name, tooltip, bounds, drawings,
a gesture and optional X/Y parameter bindings. Bounds stay inside the canvas. Drawing positions
are local to the canvas or the control. Layer order is array order; controls draw after layers.

Drawing commands: rectangle, circle, line, path, arc, text, image, four-corner gradient and plot.
Paths have at most 256 points; filled paths must be convex. Arc tessellation is bounded. Colors are RGBA byte quadruples.
A plot is a curve from one expression: `samples` points (2..512) from `from` to `to` along x, each at the height `y`
gives while the parameter `#x` reads its share of the way, 0 to 1; a part beyond `top` or `bottom` is not drawn, so the line ends at the edge rather than running along it. One expression
read many times keeps a large response curve small in the file, and each parameter is looked up once per plot.
`#time` reads the host's clock in seconds, and while a canvas's `animate_when` (a value expression) is above zero
the host keeps drawing it, about 30 frames a second, so a drawing can move by itself.
Text can append a parameter's current value with bounded decimal precision. Numeric drawing
values can be literals or bounded expressions (parameter, normalized parameter, add, multiply, min, max,
sine, cosine, exponential, natural logarithm, equality and oscillator waveforms). Expression depth is at most 16, with 32768 expression nodes per canvas;
non-finite results become zero, finite values are bounded before drawing. This supports moving
markers, response drawings, circular handles, segmented displays and meters driven by parameters.
No DSP outputs or audio-thread buffers are read by the UI.

Image assets use stable ids and base64 PNG/JPEG bytes. File size is at most 2 MiB; compressed image
bytes before base64 total at most 1 MiB, one asset at most 512 KiB, decoded dimensions at most 4096 per axis,
one image at most 1 million pixels and total images at most 4 million pixels. Header dimensions
are validated before decoding; image decoding uses allocation limits off the audio thread.
Decode failures appear in the panel as an asset error and preserve the graph. Textures and parsed
UI graphs are cached with bounded retention. Textures are mipmapped, so an image larger than it is
drawn (artwork at two or three times its points, for a high-DPI screen) stays smooth on a screen
at 100 %. A built-in device's layout may keep its images as files beside its `panel.json`; the
registry embeds them as the canvas's assets as the layout loads, under the same limits. Supported image layouts are stretch, contain and
cover, with UV crop, RGBA tint and optional tile size. Repetition uses texture wrapping, not an
unbounded loop of drawing operations. Vector icons are paths/lines/circles, raster icons can
use PNG transparency. Photos and patterns are original assets supplied by the author.

The `drag` gesture uses relative X/Y motion. A click on a `position` control sets the value
at the pointer, and a drag starts at the press. Y increases upward. A `slide` control binds
one axis and supplies its own drawing. A click focuses it for typing without setting a value,
and a drag starts from the current value. The control's length covers the full range.
On a horizontal slider Left and Right work like Down and Up. A slider with no readout of its
own takes typed numbers in the format of the first visible number field for its parameter.

During a `position` or `slide` drag the host hides the pointer, holds it still and returns it
to the handle on release. Single-axis continuous `drag`, `slide` and `position` controls share
the generated knobs' and sliders' [default stop](../design/components.md#default-stops).
Shift skips it for fine adjustment. Buttons can use `toggle` or `momentary`.
Bindings map normalized coordinates to parameter units with optional logarithmic mapping.
For a gain parameter, bindings and normalized drawings always use the parameter's gain scale.
A continuous canvas parameter can set `ui.arrow_unit` to follow **Settings › Keys › Arrow key steps**.
The **Whole numbers** choices cover `whole` for values such as Hz and `percent` for whole
percentages stored as fractions. **Decimals** covers `tenth_percent` for percentages shown
to one decimal place. The readout and the arrow keys round the same way at half steps.
Keyboard edits start from the displayed value, so a preceding drag can leave a fraction
without adding it to every step.
The choice applies to every control bound to that parameter. It leaves typing, pointer motion,
automation and the underlying range unchanged. Discrete controls, semitones and an explicit
`ui.step` keep their own steps. Omitting `arrow_unit` keeps the standard keyboard behavior.

The first arrow step up from silence reaches at least 0.1 dB above the minimum, even with Shift.
Keyboard arrows edit axes, Shift provides fine adjustment, double click resets defaults; on a
parameter in semitones (unit `st`, a pitch or a transpose) an arrow steps one semitone and Shift
with it an octave. A value control takes the keys once clicked, as every value control in the
window does, until a click elsewhere: in a docked panel too, where the window keeps egui's focus
for its shortcuts. A number typed then and Enter sets its value; what is typed shows on the
control's value text (its readout, a text drawing bound to its parameter or the value drawing tied
to its primary parameter, such as a knob's `0 st` under it), so a knob stays in sight, and over
the whole control when it has no readout or is its own text (a button, a number). The number is
read in the unit the value is shown in: a dial with a computed readout, or a control's sole value
drawing tied to its parameter, inverts its displayed expression when that expression is monotonic
over the parameter's range, evaluated with the canvas's other values as drawn (including `#time`,
pages and readouts), so typing the shown value (degrees, hertz, milliseconds or any other) sets
what is displayed; when the inversion fails a dial falls back to its format and a value drawing
reads the typed number as the raw parameter value. A control with several value drawings tied to
its parameter (such as a meter's scale ticks) has no single readout to invert, so the format
fallbacks below apply. Otherwise the number field's, dial's or text readout's format applies: a
percentage or a balance in hundredths (50 is 50 %), seconds shown as milliseconds in
milliseconds, and a percent parameter's own unit in hundredths; other units are read as they are.
A knob in the generated parameter list shows it on the value beside or under it
in the same way;
Space/Enter activate buttons. A gesture `{"set": 3}` sets the X parameter to the literal integer 3; its value must be inside the declared range. The control name and values are exposed to accessibility.
A `{"tab": 2}` gesture selects value 2, or returns to zero when already selected. A segmented `set` or `tab` button is drawn on while its parameter holds that value.
A `graphic` widget (`{"kind": "graphic", "drawing": [...]}`) draws its own drawings and takes no
input or binding (a display or a curve that must not catch drags). Its drawings read parameters at
their live effective value when LFO modulation publishes one, so graphs and displays update in real
time. Drawings of a control without a
widget are not resolved against the theme as widgets' are; they name the theme's palette as
`[3, 1, 1]` text, `[3, 1, 2]` panel, `[3, 1, 3]` control, `[3, 1, 4]` border and `[3, 1, 5]`
accent (any alpha). A drawing colored `[3, 0, 1]` … `[3, 0, 7]` (any alpha) takes a theme token: `--device-display`
(a display's dark ground, default `#0a1117`), `--device-series-1` … `5` (a device's series of
colors, such as its bands or its operators; defaults `#f2a65a`, `#5fd3c0`, `#9fb4ff`, `#ffcf7a`,
`#3fc4e4`) and `--device-display-ink` (the text and icons on that ground; default `#f0f0ee`), from
the custom property of that name as the panel's element sees it (any CSS color: `#rrggbb`, `rgb()`,
a named color, `color-mix()` …), or the default.
A rule on `:root` or `.device-panel` sets a token for every device, one on `#device-<id>` (such as
`#device-multiband`) for one; the panel works its tokens out once a frame, in its own scope, and the
expanded panel in the device's too. A token's color keeps its own alpha, multiplied by the
drawing's: a translucent theme color stays translucent, and a drawing at half alpha shows it at
half of that. Palette and device tokens keep their own colors under a `color` inherited from the
panel; a rule on the control itself still colors its drawing. An alpha-zero text is invisible and
paints no shadow. A `handle` widget (`{"kind": "handle", "color": [r, g, b, a], "span": [from, to]}`,
gesture `position`) draws a line where its parameter is, across its bounds (an X binding: a vertical
line moved sideways; Y: a horizontal one moved up and down), and is grabbed within 7 points of it:
dragging sets the value from the pointer as `position` does, a double click resets it, and a drag is
one undo step. A clicked handle takes the focus, and the arrow keys along its travel then move it
1 % of the way (0.1 % with Shift). A handle's drawn line or dot follows its parameter's live
effective value when LFO modulation publishes one (and its `offset` and `span` expressions do too);
while a bound parameter is modulated, a pointer drag moves the stored base by the pointer's travel
from the base position instead of snapping the base to the live point. A handle's optional `offset` moves its bounds along its travel,
in canvas units, for a value that starts where another ends. `span` (optional value expressions,
canvas units) limits the line and where it is grabbed across the other axis. With both an X and a Y
binding it is a point: a dot at both values, dragged on both axes as one undo step, with the arrow
keys along each. `"dot": true` draws a
one-axis handle as a dot in the middle of its line, and `"hollow": true` as a smaller ring, for a dot that shapes something rather than placing it. `"relative": true` moves the value by how far the pointer moves (its bounds for the whole range) rather than to where it is, for a dot whose `offset` follows its own value, such as one that stays on a curve it bends. A binding's negative `drag_scale` runs a handle's
travel the other way along that axis (a rate: further along is slower). A `value` drawing (`{"kind": "value", "position": [x, y],
"value": expression, "prefix", "suffix", "decimals", "color", "size", "align"}`) writes a number an
expression computes. A `{"preset": 0}` gesture applies the canvas's quick preset 0: a button with no bindings that sets
every value the preset holds (`"presets": [{"name": "OTT", "values": {"amount": 0.7}}]`, at most
32 presets of 256 values, each id a declared parameter and each value in its range) as one undo
step; parameters the preset leaves out keep their values.
Tabs bind only X to a linear parameter whose minimum is zero; the positive tab
value must be in range. Button widgets show exact-value selection for tabs.
Click and Space/Enter share the same command and undo path.
Edits dispatch `device.setParam` with a shared gesture id so a two-axis drag is one undo gesture.
A parameter id cannot start with `#`, which names the host's values. All bindings reference declared parameter ids, and values use their range/discrete clamping.
A control's widget id belongs to its canvas, so a compact panel and an expanded one drawn together can
both have a control of the same id. While a `drag` control moves a discrete parameter (integer, choice,
toggle) or a gain parameter, the host keeps the unrounded position until the button is released.
Small movements add up across frames, even in the part of a gain dial that reads as silence.
The pointer is hidden while a `drag` control or a knob is dragged. A value that rounds to zero shows no minus sign (`0`, not `-0`).

A canvas may hide stock parameter rows with `hidden_parameters`; this only changes presentation.
All hidden values remain available through commands and project state. UI resources do not run
inside the DSP callback. UI code never loads a user native library or script.

## Serialized drawing fields

All drawings have a `kind`. Rectangles are `[x,y,width,height]`, points are `[x,y]`; geometry
accepts `UiValue` numbers or expression objects. Colors are `[r,g,b,a]` in 0..255.

| kind | Required fields | Optional fields |
| --- | --- | --- |
| `rect` | `rect`, `color` | `radius` (0) |
| `circle` | `center`, `radius`, `color` | |
| `line` | `from`, `to`, `color` | `width` (1) |
| `path` | `points`, `color` | `width` (1), `closed` (false), `fill` (none, convex) |
| `arc` | `center`, `radius`, `start`, `end`, `color` | `width` (1); angles in radians |
| `text` | `position`, `text`, `color`, `size` | `parameter` (none), `decimals` (0) |
| `image` | `asset`, `rect` | `uv` ([0,0,1,1]), `tint` (white), `tile_size` (none), `fit` (`stretch`) |
| `gradient` | `rect`, `colors` | Colors ordered top-left, top-right, bottom-right, bottom-left |
| `plot` | `from`, `to`, `top`, `bottom`, `samples`, `y`, `color` | `width` (1); `y` reads `#x` |

Stroke widths and rectangle corner radii are 0..128; text size is 8..48. Image `fit` also accepts
`contain` and `cover`. `tile_size` overrides fit with repetition. `text.parameter` appends the
current value and unit to the prefix `text`. `decimals` is 0..8. Unknown fields are rejected.

A value expression uses `op`: `parameter` has `parameter` (id), `normalized` (false), `logarithmic`
(false); `add`, `multiply`, `min` and `max` have `a` and `b`; `readout` has `index` (0 – 34) and reads the device's live value of that index ([ADR 0032](../decisions/0032-device-readouts.md)), 0 while it hands none; drawings and `visible_when` may also name `#r0` … `#r34` `#expanded` (1 while the device's expanded panel is open) as parameters, bindings never; `sin` and `cos` have `value` (radians).
The `equal` expression has `a` and `b` and returns 1 when their difference is less than 0.0001, otherwise 0; use it for selected segment highlights.
The parameter expression returns raw units unless `normalized` is true. Use the same
`logarithmic` flag on bindings and normalized drawings. A gain parameter uses its gain scale
regardless of that flag.

A serialized control referencing a declared continuous `cutoff` parameter:

```json
{
  "id":"frequency", "name":"Cutoff", "tooltip":"Drag vertically",
  "bounds":[16,16,100,100], "gesture":"drag",
  "y":{"parameter":"cutoff","logarithmic":true},
  "drawing":[
    {"kind":"rect","rect":[0,0,100,100],"radius":0,"color":[37,36,33,255]},
    {"kind":"text","position":[8,40],"text":"","parameter":"cutoff",
     "decimals":0,"color":[166,163,255,255],"size":14}
  ]
}
```

`x`/`y` bindings default to none; `tooltip` and `drawing` default to empty; `gesture` defaults to
`drag`. `id`, `name`, and `bounds` are required. A canvas defaults to 640x240 with background
[37,36,33,255], empty assets/layers/controls/hidden_parameters. Asset objects require `id` and
`data` (standard base64). Runtime controls bind only declared parameters, never paths or commands.

## Conditional controls and text layout

A custom control can set `visible_when` to a numeric expression. Values <=0 hide both the
drawing and interaction; an omitted condition keeps the control visible. Conditions use the
same bounded validation as drawing expressions. Control width and height are at least 8 pixels.
Text supports `align: left|center` (default left) and `format: number|frequency|choice|tempo` (default number).
Frequency formatting uses two decimal kHz at >=1000 Hz and the declared numeric precision below.
The Delay example uses these fields for mutually exclusive tempo-step and millisecond controls.

A control can also set `active_when`, an object with a numeric `condition` and a `reason`
(1 to 256 bytes), for a control that stays on the panel but has no effect in the current state
of the device, such as a sample control while the device plays its synthesized body. While the
condition reads zero or less the control is *inactive*: the host draws it at the opacity the
theme gives `device-control[inactive]` (0.45 in the base sheet), and its tooltip adds
"Inactive: " and the reason on a new line. An inactive control still takes edits, menus and
drops, so a value can be prepared before the setting that brings it into play; dimming is
presentation only and never changes a parameter, its automation or the project. Give a control's
caption (a separate label) the same rule so the pair dims together. The condition uses the same
bounded validation as `visible_when`; a hidden control is not drawn at all, whatever
`active_when` reads. The Rust builder is `.active_when(condition, reason)`; a file that uses the
field is `.sd` version 7.

`exp` and `log` expressions each take `value`; `log` is the natural logarithm. Domain errors
and non-finite results evaluate to zero, like other drawing expressions. These support a continuous
log-frequency band response in the Delay panel without changing DSP processing. Its plotted
high-pass and low-pass losses use a two-pole magnitude model at every sampled frequency.
Parameter text is fitted to its control's clip area, down to 8 logical pixels, and percent
readouts omit the space before the unit. Delay offsets have explicit text labels. Left-aligned Number widgets inset their text by four
logical pixels. Menu and ValueMenu widgets have a frame and inset their arrow four pixels
from the right edge; menu labels and arrows are vertically centered.
Keyboard and mouse focus use short white corner brackets around the complete custom control;
rotary controls include their caption inside that area. Pressing a control immediately requests keyboard focus and shows the corner brackets, including
before a drag crosses its movement threshold. Delay numeric fields use framed Number widgets.

## Choice menus

The `menu` gesture binds only X to a Choice parameter. A click, Enter or Space opens a popup of its
declared `ui.options`, with the current item selected. Choosing an item dispatches one
`device.setParam` command with its zero-based option index and ends the gesture. Opening, cancelling
with Escape, or clicking outside changes no parameter. Popups use the host overlay layer and remain
visible above or below the authored canvas. A popup is the host's standard dropdown: its frame is
every other menu's, and the theme's `.popup` rules style its items. `text.format: choice` displays
the bound parameter's current option label instead of a number.

`ValueMenu` uses the same menu gesture with explicit `choices: [[value, label], ...]`.
Values are unique integers inside the bound parameter range; 1..128 entries with
nonempty labels of at most 128 bytes are accepted. It can bind a numeric parameter
without Choice options. Selecting an entry writes its value, not its array index.
Menus scroll when needed, using a fixed-width solid scrollbar that does not expand
on hover. The Delay ([delay](delay.md) › Panel layout) uses this node to expose actual note divisions,
triplet/dotted suffixes and sixteenth-note step counts while retaining saved values.

## Reusable functional widgets

Dial also accepts optional `decimals` (default 0) and `format` (default `number`), an optional
`readout`, and an optional `image`: the id of one of the canvas's image assets, drawn as the
dial's face — a device's own knob. A `readout` (`{ "value": <expression>, "prefix": "", "suffix": "" }`)
shows a number computed from the panel's parameters in place of the parameter's own value — an
LFO rate in hertz from the position it stores — while the dial still turns its bound parameter;
its expression is checked like a drawing's, against the panel's parameters. Such a dial draws,
inside its bounds, its track and its value's arc (the theme's border and accent colors) around
the image and the pointer over it (the theme's text color); its label and value keep their
places. No theme's knob artwork replaces the image: the device has styled
its knob, and the theme styles only what a device leaves unstyled. The pointer line takes
`knob-pointer { color }` where the theme gives one (#1500).

A panel's own sheet ([sd-device-format.md](sd-device-format.md) › Panel style sheets) keeps a
theme's artwork off a widget with `image: none` (`button { image: none; }`): the widget then
draws its CSS look (background, gradients, radius, border and shadows) instead of the theme's
button or knob artwork. `image` cascades like any property, so the panel's sheet beats the
theme's and `user.css` beats both. An on button is `button[checked]`. The sheet's `popup` rule
frames its drop-downs' lists (fill, border, radius, shadow, and `backdrop-filter` for the blur),
`dropdown-arrow { color }` their arrows and the file steppers' triangles, `dropdown { border-color }` the line under them
(`transparent` for none), and `knob-pointer { color }` its dials' pointers. A drawing's text takes the sheet's `font-size` in place of its own `size`, at
the canvas's scale, so a device that sets it keeps a theme's larger text out of its captions.
A control the sheet gives `display: none` (by its id, `#artwork-light { display: none; }`) is
neither drawn nor clickable. The sheet asks for the color scheme the theme variant in use declares
with `@media (prefers-color-scheme: light | dark)` and `light-dark(<light>, <dark>)`, so a panel
with artwork in a light and a dark version hides one under each, and gives its text, buttons
and lists a color for each look ([theme-skins.md](theme-skins.md) › color scheme).

A button's or a number field's text is centred in the control by the host: its capitals' middle
on the control's (from the font's own cap height), not the SDK's guess at the line's height, which
put it low once the font or its size differed (#1487 B12).
Format `tempo` displays BPM, or Auto for zero (a device may use that value to request tempo detection).
Formats `seconds`, `percent`, `decibels` and `balance` display milliseconds/seconds,
fractional percentages, dB and centre/L/R respectively. Format `key` displays a MIDI key as its
note name (60 is C3), spelled with sharps or flats as the host's note-name setting says; a
number bound to a parameter whose unit is `key` gets it automatically. Existing Dial definitions
keep their previous readouts. The sampler uses these formats without changing
the saved parameter units.
Format `ratio` displays a ratio as `n:1` with the dial's decimals (the Compressor's Ratio).

`SampleAnalysis` places host-owned local sample analysis and explicit root-proposal adoption.
It has no parameter bindings: the stock host dispatches the `instrument.*` preparation commands
and presents the session job's progress, result, correction and acceptance controls. Over a
canvas's own artwork it takes the canvas's ink and accent (`device-control { color;
accent-color }`) and scales with the canvas: the suggestion and its actions stand at the right of
its bounds, as text buttons in spaced capitals, and a result that waits for acceptance covers
the whole bounds and takes the pointer, drawn on the canvas's background artwork (its first
control, when that is one image over the whole canvas) or else on a plain card. Exported hosts must implement their own
preparation integration before exposing equivalent controls.

`SampleFile` shows the loaded sample's file name in spaced capitals and its facts under it
(sample rate, mono or stereo, length), or "No sample", from the source the host decoded for the
device's waveform. It has no bindings and takes no input.

`SampleWaveform` is a host-backed source view for the native sampler. It has no
parameter axis bindings. The host supplies decoded audio; start/end and loop
handles dispatch `device.setParam`. `SampleRecording` independently places the
input selector and Record/Stop actions (`device.recordSample`) beside other controls.
It registers a sample drop target for both browser and system file drops; the drop
runs `device.loadSample`. It renders an empty-source prompt when no audio is loaded.
This does not add a sample DSP node to serialized `.sd` graphs.

`DeviceSwitch` places a device's own on/off as a control in its body: the header's
square, bigger, lit while the device runs. The host draws it from the device's state
and a click runs `device.setEnabled`; it has no parameter of its own. `DeviceFiles`
places one piece of a file-backing device's pack row or its file row, by `part` —
`pack`/`previous_pack`/`next_pack` or `file`/`previous_file`/`next_file` — and `what`
names the device's file family ("model", "cab") the host checks as it draws. The
dropdown lists the folder's packs (the current one shown), or the current pack's
files by their shown names; its steppers step through, wrapping. Choosing a pack
loads its first file; every choice and step runs `device.setNamFile`, one undo
step, only when the file it asks for differs from the device's current. A `what`
the host has no words for draws nothing, so a layout places the rows only where its
device takes files. `DeviceNote` places the one-line note under the controls when
the device's file does not run: the fault the load gave, or that the file moved;
nothing while the file runs, and nothing with no file — the rows' empty texts say
that. The labels derive from the device's shown name ("Amp Modeler: pack"),
as the compact panels' tests find them.

`Strands` is a host-drawn picture of sound as light: ribbons of very fine dots flowing across the
control, fullest around its center and thinning to a hair towards its edges, each fibre on a path of its own so
fibres part and cross like loose silk threads, drawn back to front with the near dots larger and
stronger and the far ones smaller and softer. It has no binding and takes no input. Its fields
are value expressions the host reads every frame:

- `modes` (1 to 6 of them), each mode's energy, 0 to 1. The first carries three ribbons that
  always flow and swell with it; each further mode raises a ribbon of its own while it sounds.
- `since`, seconds since the last strike, and `velocity`, its strength: a strike throws a shell
  of sparks out of the center that spreads and fades over about two seconds; between strikes a
  tenth of the dots rest as a loose halo around the center.
- `height`, `thickness` and `speed` (0 to 1): how far the ribbons spread, how wide they are and
  how fast they flow.
- `presence` (0 to 1): how strongly they show.
- `light`, `mid`, `shadow` and `thread` (RGBA colors): a dot is `light` where its ribbon faces
  the light, `mid` in between and `shadow` where it turns away; one fibre in seven is a `thread`.

The flow advances with the host's clock at a rate that grows with the first mode's energy and
`speed`, and never jumps when a value changes. A host with a GPU draws about 400,000 dots; one
without draws a lighter version of the same picture, a few thousand dots on the same paths, so a
test or an offscreen render sees what the window shows; the lighter version works its picture out
with arithmetic and its own sine, cosine and exponential only, so it is the same to the last bit on
every platform. While any mode's energy is above zero or
`since` is under five seconds, the host keeps drawing it, about 30 frames a second, as
`animate_when` does; at rest it draws once.

A control may specify a typed `widget` instead of a custom `drawing`. Widgets are
independent UI nodes; interactive nodes bind to a declared parameter (or two parameters
for the filter band display). They are not DSP nodes. The SDK supplies buttons,
number fields, knobs, ringed dials, steppers, disclosure toggles, choice menus,
waveform menus and filter band displays. Non-interactive Label, Panel and Separator widgets
use no parameter bindings and cannot receive focus. Dial follows the available
control size; its caption reserves two lines so knob centres stay aligned across
single-line and two-line labels; Stepper arrows adjust by one integer or the declared decimal precision,
while vertical dragging, keyboard edits and double-click reset remain available. Styling and bindings belong to each instance; the host-drawn LFO
scope and mapping list are described below. The host uses the same gestures, commands, keyboard handling, undo and
persistence as custom controls. Knobs use Suhina's small circular face, pointer and value;
the widget palette follows the active theme. Legacy drawing colors remain literal and legacy
drawing controls remain readable. A widget and a nonempty custom drawing are mutually exclusive.

### Host theme CSS and SVG controls

The host exposes a named `.device-panel` scope for the track/device address and a named
`.device-control` scope for each authored control id (`data-object`). Typed widgets have
their semantic child role: `.knob` (Knob/Dial), `.button`, `.value`, `.dropdown`, `.label`,
`.device-section`, `.separator`, `.envelope`, `.waveform` or `.xy-control`.
Interactive drawing roles take hover/active/disabled/focus from the existing native
response. SDK bounds, parameter normalization, keyboard gestures, accessible names and
`device.setParam` dispatch are unchanged.

Typed widget colors are resolved against the scoped palette at render time. SVG
button backgrounds and corner radii compose with authored CSS: body artwork is
painted once, followed by CSS gradient/shadow layers, then native foreground labels.
The body uses control/active colors rather than the foreground text color.
CSS foreground/font rules reach vector text, and background/radius/effect rules reach
rectangle surfaces. Without CSS overrides, authored vector colors stay literal.
The theme's SVG `knob.body` / `knob.pointer` and `button` roles also style typed SDK
Knob, Dial and Button faces. Native labels/readouts remain visible; pointers keep the
SDK's parameter-derived angle. Missing artwork keeps the corresponding native drawing.
Opaque and translucent palette colors are passed as unmultiplied RGBA. This affects
presentation only and does not add executable code to an SDK device file.

`Panel { label }` provides a passive themed section surface, border and optional
small heading. An empty label gives a backdrop without a heading. Panel controls
have no parameter bindings and the host skips input interaction for them, so
numeric fields, menus and graph handles can be placed above a section surface.

A `percent` readout multiplies the stored value by 100. Its `decimals` sets the maximum
number of fractional digits (up to three). Whole percentages display without a decimal point.

Vertical/horizontal `drag` controls traverse the normalized parameter range over
400 logical pixels, independently of their rectangle's height/width. Shift keeps
the precision multiplier. Stock SDK numeric fields and knobs use the same device
parameter drag calibration. Position controls (envelope handles and XY pads) stay
mapped directly to their canvas positions.

`UiBinding.drag_scale` defaults to 1 and multiplies drag sensitivity only; it must
be finite and within 0.01..100 either way. A negative scale drags and steps the other way (a ratio
knob over a slope: up is more ratio). Position mapping is unaffected. While a knob or slider is
dragged the cursor is hidden and held where the drag began, the value following the mouse's raw
motion, and it reappears there when the drag ends.
Double-click resets every parameter input, including menus and segmented buttons,
to its definition default. Passive widgets and host recording actions are excluded.
`WaveformMenu` accepts six standard shapes, optionally a seventh Wander shape;
its popup shows labelled icons. `wave { shape, cycles }` evaluates the shared SDK
waveform for previews (0 sine, 1 triangle, 2 saw up, 3 saw down, 4 square,
5 held random, 6 wander), with the normal expression validation limits.

Historical canvases without `SampleRecording` retain the inline recording strip in
`SampleWaveform`, so embedded definitions keep their input and recording actions.

`Envelope { attack, decay, level, release }` is a host-rendered interactive graph
with named parameter references and no X/Y bindings. Attack, Decay and optional
Release reference distinct time parameters starting at zero or a positive minimum
(for logarithmic time controls), with maxima at most 60 seconds. With Release, Level is 0..1 sustain; without Release, Level straddles
zero and controls a bipolar Attack/Decay peak. Missing/duplicate references and
incompatible ranges are rejected. Bounds must be at least 40 by 32 pixels.
The host draws the graph on the panel background with a thin theme-border zero-level
guide and no separate fill, with 8-pixel padding,
9-pixel editable points and 22-pixel hit areas. A cumulative logarithmic time axis
uses a 10 ms base and the sum of stage maxima; the ADSR note-hold segment occupies
one quarter of the plot. Zero-length stages meet at the same x position.
Point drags use displacement from the original press, not absolute hit-rectangle
coordinates, and emit shared parameter commands grouped for undo. Points support
Shift precision, keyboard arrows and double-click default reset. Readouts remain
separate widgets, so the graph's surface does not darken surrounding fields.

`OscillatorScope { wave, shape }` is a host-drawn live oscillator waveform preview with no
X/Y bindings. `wave` names a choice parameter whose option labels name oscillator waves (Sine,
Triangle, Shark Tooth, Saturated, Saw, Pulse, Rectangle, in any subset) and `shape` optionally
names its 0..1 Shape parameter; without one the drawn shape is zero. The host draws two ideal
cycles using the shared DSP oscillator. `OscillatorMixScope { sources, noise }` sums up to four
`OscillatorMixSource` entries, each naming an oscillator `wave`, optional `shape`, decibel `gain`
and optional `enabled`, `octave` and `detune` parameters, plus optional `NoiseMixSource { gain,
enabled }`. The host draws two cycles of the first listed source, offsets each further source by
its relative octave and detune, scales by each linear dB gain, adds deterministic noise when it
is on, and clamps the sum to the scope's amplitude. Every referenced parameter must exist with
the appropriate range, all referenced ids in the widget must be distinct, and there are one to
four sources. `ModulationScope { shape, amount, enabled }` draws a live modulation waveform from
the same nine-shape modulation wave family used by the Subtractive LFO, optionally scaled by a
0..1 amount parameter and flattened to its zero line by an optional 0..1 enabled parameter when
that parameter is off. `CyclingScope { tilt, hold }` draws the cycling envelope from two 0..1 parameters and
is interactive: the horizontal pointer position sets Tilt, the vertical position sets Hold, both
edits arrive in one short shared undo gesture (within the command gesture length even for a
128-byte control ID), and a double-click resets both. `FilterScope { mode, cutoff,
resonance }` draws the magnitude response of a 12 dB/octave state-variable filter (or the steeper
cascaded 24 dB/octave low-pass) from 20 Hz to 20 kHz, following a four-choice `mode` parameter
(Low-pass, High-pass, Band-pass, Notch in order) or a five-choice parameter with Low-pass 24 dB as
the fifth choice, a positive frequency `cutoff` parameter, and an optional resonance parameter; it
shows the selected mode's slope with the cutoff marked. All five reference existing parameters without
bindings, use the theme's display, border and series colors, take a Position gesture, and must be
at least 40 by 24 pixels. Host-drawn graphs and scopes (these, `Envelope`, `Graphic` drawings and `Handle`
positions) draw referenced parameters at their live effective value when LFO modulation publishes
one, while interactive controls, their value readouts and drag edits keep the base or automated
value anchored; graphs request panel repaints through the mapped-parameter feedback path.

`WaveformPreview { shape }` draws a theme-aware oscillator preview. Its X binding controls rate (linear or logarithmic), and `shape` references a zero-based waveform parameter (0..5 or 0..6). It uses a Position gesture with no Y binding. The SDK owns the drawing; device authors only supply the widget and bindings.

`LfoScope { wave, amount, offset }` draws the built-in LFO's scrolling history from the host's
300 Hz scope ring, newest at the right edge, with a horizontal baseline at the offset-shifted
center and a live dot; the device shapes the samples with its waveform, depth (the JSON field is
still `amount`), offset, delay, attack, smoothing and jitter before recording them, samples are
stored once so past history does not morph when shaping controls change, and drawing averages ring
samples into graph columns. The widget itself reads the `offset` parameter for the baseline and
`hold` for its repaint cadence, and uses the `#r0` output readout as the flat-line fallback before
the first ring samples arrive; it has no X/Y bindings. The three named parameters must be the LFO
device's `wave`, `depth` and `offset`; it uses a Position gesture and the host's accent and panel
colors. `LfoMappings {}` draws the LFO device's eight mapping slots,
each with Map and Unmap buttons, live target names/effective values and clamp marks; in an
expanded panel it adds the min/max range fields and a Bi/Uni polarity toggle. Both require the
built-in LFO parameter set and are handled by the host ([lfo.md](lfo.md)). The host-drawn EQ,
Compressor and LFO widgets are accepted only in their built-in devices' layouts; a `.sd` graph
that declares the same parameter ids is refused.
