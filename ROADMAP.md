# Roadmap

Suhina is pre-alpha. Milestones are in order; each one builds on the previous. Linux is the
primary platform; Windows and macOS are supported.

| | Milestone | Status |
|---|---|---|
| M0 | **Foundation:** workspace, GPL-3.0-or-later, clean-room rules, DAW-neutral model | done |
| M1 | **First sound:** offline renderer and the `.als` reader | done |
| M2 | **Real-time playback:** audio output, `suhina-cli play` | done (verified on Windows) |
| M3 | **Commands and agents:** command registry with undo; CLI and MCP server on the same commands | in progress: commands, undo, MCP, edits heard while playing, and saving projects in Suhina's own format (`.suhina`) work; more commands to come |
| M4 | **Clip launching:** launch quantisation, scenes, stop buttons, follow actions | in progress: launching, scenes, stops, quantisation, follow actions, the metronome, launch modes, legato, per-clip quantisation, launch keys and launching from live MIDI notes work; reading the global quantisation from a Live Set to come |
| M5 | **Audio playback:** imported audio clips with gain, transpose, warping and time-stretching | done (verified by ear on a heavily warped set) |
| M6 | **Plug-ins:** CLAP and VST3 hosting, sandboxed out of process (AGENTS.md rule 5, ADR 0006), and projects with VST2 plug-ins opened through their VST3 versions | in progress: CLAP and VST3 plug-ins load, play in the app and in renders with latency compensation, keep their state and survive crashes in their own process; editors on Windows, Linux X11 and macOS (there in a window of their own); their parameters automated from lanes in the Arrangement view; still to do: Wayland editors ([#30](https://github.com/suhina-daw/suhina-daw/issues/30)) |
| M7 | **More formats:** DAWproject import and export | import and export work: tracks, channels, clips, notes, audio with warps, scenes, markers, automation and plug-in state; the format's generic devices come in as placeholders ([spec](docs/spec/dawproject-format.md)) |
| M8 | **UI:** Launcher and Arrangement views on top of the commands; familiar workflow, Suhina's own look; installers (AppImage, deb, Flatpak, a Windows setup, a macOS disk image) and signed macOS and Windows builds | in progress: Launcher and Arrangement views, browser, sample map, settings, themes, a nightly build and installers (a Windows setup, a macOS disk image, a deb, an AppImage and a Flatpak) work; signed builds and Suhina on Flathub to come ([#627](https://github.com/suhina-daw/suhina-daw/issues/627) for Windows, [#800](https://github.com/suhina-daw/suhina-daw/issues/800) for macOS) |

What Suhina aims at, what it leaves out and the order the missing parts are built in:
[ADR 0016](docs/decisions/0016-scope.md) (proposed). The README's status figure shows how much of
each area works today.

## Next (order proposed in ADR 0016)

The gaps that matter most, in the order [ADR 0016](docs/decisions/0016-scope.md) proposes
(its build order has the reasons and sizes):

1. **MIDI note editing:** the piano roll in the detail area and note commands (add, move, resize,
   velocity, deactivate), quantise ([#200](https://github.com/suhina-daw/suhina-daw/issues/200),
   [spec](docs/spec/ui-clip-editor.md)).
2. **Automation:** device, plug-in and mixer parameters first, then tempo
   ([#109](https://github.com/suhina-daw/suhina-daw/issues/109) for plug-in parameters).
3. **Recording and inputs:** audio and MIDI recording, audio inputs, monitoring, count-in
   ([#263](https://github.com/suhina-daw/suhina-daw/issues/263); arming and playing from MIDI
   controllers work).
4. **The crossfader and track delay:** sends and return tracks play, level meters are done and
   the cue output works.
5. **Arrangement editing:** the loop brace ([#98](https://github.com/suhina-daw/suhina-daw/issues/98)),
   locators ([#99](https://github.com/suhina-daw/suhina-daw/issues/99)).
6. **EQ and filter**, then a modulation delay (the bus compressor, delay and reverb are done).

Finishing what is in flight (M3's commands, M6's automation and editors, M7, M8's installers and
detail area) goes alongside this list, not after it.

## Built-in effects and instruments

Instruments and effects that ship with Suhina. They run inside the engine (rule 5 covers
third-party plug-ins only), so they follow the real-time and never-crash rules like the engine
itself. Written in Rust; DSP from GPL-compatible open-source projects may be ported (rule 9) with
its copyright notices kept and credited in [`ATTRIBUTION.md`](ATTRIBUTION.md).

- **Crates, in this repository:** `dsp` (smoothing, gain, biquad filters, crossovers, DC filter,
  LFOs, shapers, oversampling; later oscillators, envelopes, delay lines, convolution; no engine
  or model dependency), `device-api` (the device trait, parameter descriptions, state) and one
  crate per device under `devices/`. Every parameter is set through a command
  (`device.setParam`), from the UI, CLI and MCP alike. Because devices do not depend on the
  engine, they can later be split into their own repository or built as CLAP plug-ins.
  The interface is [ADR 0004](docs/decisions/0004-built-in-devices.md).
- **Status:** the table below. The engine runs them in chains on tracks and on group buses
  (ADR 0004 › 10), through the `device.*` commands. Chains on return and master channels, and
  grouping devices inside a chain ([#147](https://github.com/suhina-daw/suhina-daw/issues/147)),
  are still to do.
- **Importing devices from Live Sets, in three levels:** a placeholder that keeps the device's
  type, name and on/off state (its parameters are not kept yet);
  then an approximate mapping to an open-source plug-in over CLAP; then a Suhina device for the
  most used ones. Which stored device lands in which Suhina device, and how each mapping is learnt
  and tested: [`docs/spec/device-import.md`](docs/spec/device-import.md). The sampler and drum kit
  as import targets: [#101](https://github.com/suhina-daw/suhina-daw/issues/101).
- **Order:** EQ and filter first, then the modulation delay (the bus compressor, delay, reverb,
  multiband dynamics and saturation are done); the sampler later
  ([ADR 0016](docs/decisions/0016-scope.md)).

### The devices

Each one has its own name, parameter layout and look. Sources are candidates; each licence is
checked when the work starts, and every ported file keeps its notices. **Done** means the device
exists in `devices/`, passes its tests and runs in track chains.

| Suhina device | DSP from | Status |
|---|---|---|
| utility, auto-pan | own | done |
| LFO and parameter modulation: an LFO effect with eight mapping slots driving parameters of built-in, .sd and hosted plug-in devices on the same track ([spec](docs/spec/lfo.md)) | own | done |
| three-band DJ EQ with kills | own crossovers (Linkwitz-Riley) | done |
| vinyl distortion | own, oversampled | done |
| overdrive | own, oversampled | done |
| compressor: stereo-linked, soft knee, side-chain high-pass, dry/wet | own | done |
| bus compressor: stereo-linked, stepped Ratio/Attack/Release with Auto, Range, soft clip, Dry/Wet, side-chain key and EQ, 2× oversampling ([spec](docs/spec/bus-compressor.md)) | own | done |
| limiter: brickwall, 1.5 ms lookahead | own | done |
| NAM Amp Modeler: a `.nam` capture through the pure-Rust `nam-rs` inference (MIT), with trims, its own EQ, HQ for the A2 width dial, a trim delay | nam-rs (MIT) | done |
| NAM Cab Loader: a `.wav` impulse response through uniform-partitioned FFT convolution, with a phase invert, a high pass, tone cuts, a trim delay and a volume | fft-convolver (MIT) under `dsp` | done |
| pitch, a MIDI effect: transposes by semitones or scale degrees, Block, Fold or Limit to a key window | own | done; step buttons planned |
| multiband: three bands, above and below stages (downward and upward compression, expansion), Amount and Time; imported from Live Sets | own crossovers and level followers | done; side-chain planned |
| delay: stereo, synced or free, filter in the loop, LFO, Repitch/Fade/Jump, ping-pong, freeze | own (`dsp` delay lines) | done |
| modulation delay | own delay lines | planned |
| reverb: algorithmic, early reflections, damped feedback delay network, chorus, freeze | own | done |
| convolution reverb | own convolution | planned |
| saturator: eight curves, Color filters and their inverse, post clip, waveshaper, dry/wet | own, oversampled | done |
| Drum Enhancer: input trim, fixed compressor, three Drive types with fixed tone curve and Hard's bass lift, Crunch, Damp, transient shaper, Boom resonator with Decay and Audition, dry/wet and output; imported from Live Sets ([spec](docs/spec/drum-enhancer.md)) | own, no oversampling | done |
| Lion: multi-stage saturation with three shaper-and-filter stages in seven routings, tilt tone and color compensation, feedback, LFO/env/noise modulation matrix, compressor and output clip; imported from Live Sets ([spec](docs/spec/lion.md)) | own; optional 4× shaper oversampling | done |
| EQ: up to 24 bands of eight types (cuts of 6 to 96 dB/octave, tilt shelf and flat tilt among them), each placed Stereo, Left, Right, Mid or Side and Static, Dynamic or Spectral, Scale, Adaptive Q | own (`dsp` state-variable filters) | done, with Dynamic and Spectral bands (three ways of making the cuts), Audition, draw mode, typed values, the band column, the response display, its analyser (input, output and another EQ's spectrum), a band list, an expanded strip and eight stock presets |
| filter | own (`dsp` filters) | planned |
| FM synth: six operators, 43 algorithms, waveforms and drawn partials, DX7 and time envelopes, filter and shaper, two LFOs, modulation matrix, spread, randomizer ([spec](docs/spec/fm-synth.md)) | MSFA (Apache-2.0) via Dexed, own parts around it | done; import from Live Sets planned |
| wavetable synth | Vital (GPL-3.0), under its own name | planned |
| Subtractive: two band-limited oscillators and a sub oscillator with waveform-specific Shape and noise, switchable low-pass, 24 dB low-pass, high-pass, band-pass and notch filters with a response graph and gain-staged saturation, two envelopes with a cycling Envelope 2, two nine-shape LFOs, local modulation slots and a three-row matrix, Poly/Mono/Stereo/Unison voice modes, Variation and per-note expression ([spec](docs/spec/subtractive.md)) | own | done |
| Drum Synth: a one-shot synthesized drum voice with Kick, Snare, Hi-hat, Clap, Tom and Cymbal voices, per-voice settings, a shared Volume, a Hi-hat choke group across drum kit pads and group branches, and a compact panel with the envelope as a curve ([spec](docs/spec/drum-synth.md)) | own | done; import from Live Sets planned |
| sampler | own | single-source Simple/Grain instrument, SDK panel, source loading and recording, tempo-synchronised sample Warp with six selectable modes and automatically initialized, editable source BPM |
| drum kit: 128 pads in eight banks, each a device chain with its own note, velocity range and choke group, shown as a scrollable pad grid ([spec](docs/spec/drum-kit.md)) | own, on device groups | done |
| Violin: a bowed-string instrument powered by the vendored Spectral FFT engine, always-on simple four-voice polyphony, with 15 parameters (Sounding Point, Bow Noise, Vibrato Depth, Bow Lift / Decay, Mute, Pizzicato, Articulation, Harmonic, Expression CC, Pan, Volume, Mic Blend, Room, Finish, Room / Finish), optional room/finish stage, expressive MIDI and compact/expanded SDK panels ([spec](docs/spec/violin.md)) | own (spectral engine vendored from Viola Ex Machina, LGPL-2.1-or-later) | done |
| Cello: the shared 15-parameter Spectral bowed-string instrument for C2/G2/D3/A3 strings, always-on simple four-voice polyphony, cello defaults and compact/expanded SDK panels ([spec](docs/spec/cello.md)) | own (spectral engine vendored from Viola Ex Machina, LGPL-2.1-or-later) | done |
| Viola: the shared 15-parameter Spectral bowed-string instrument for C3/G3/D4/A4 strings, always-on simple four-voice polyphony, viola defaults and compact/expanded SDK panels ([spec](docs/spec/viola.md)) | own (spectral engine vendored from Viola Ex Machina, LGPL-2.1-or-later) | done |
| Double Bass: the shared 15-parameter Spectral bowed-string instrument for its C1–G4 range, always-on simple four-voice polyphony, bass defaults and compact/expanded SDK panels ([spec](docs/spec/double-bass.md)) | own (spectral engine vendored from Viola Ex Machina, LGPL-2.1-or-later) | done |
| physical-modelling synth | Mutable Instruments Rings and Elements (MIT) | planned |

## Audio to MIDI

Turning audio into something playable from MIDI, offline (not on the audio thread), each as a
command with undo. Behaviour, detectors and tests: [`docs/spec/audio-to-midi.md`](docs/spec/audio-to-midi.md).

- **Goals:** slice an audio clip to a new MIDI track (one slice per pad of a sampler or drum
  kit); convert drums, bass, melody and chords to MIDI with four narrow detectors rather than
  one that writes every note of a mix; snap results to the project's tempo, warp grid and key.
- **Stem separation** before detecting is the largest single gain in quality, and is also offered
  on its own, as separating stems to new audio tracks
  ([#146](https://github.com/suhina-daw/suhina-daw/issues/146), [spec](docs/spec/stem-separation.md);
  the pipeline around a model and a test backend exist in `crates/separation`).
- **Order:** after the sampler's zones and the drum kit exist; slicing first (smallest), then
  drums, bass, melody and chords, then stem separation. An ADR comes before the detectors.

## Later, not ordered

FL Studio projects (`.flp`), MIDI controllers and remote mapping (hardware controllers: scope in
[ADR 0016](docs/decisions/0016-scope.md)), devices of an imported project that
Suhina cannot run kept as placeholders and copied along with the project
([device import](docs/spec/device-import.md)), bridging Windows plug-ins.

**Patch devices:** devices built by the community as Pure Data patches, with access to
commands; plugdata is expected to load as an ordinary CLAP or VST3 plug-in now that hosting works,
but has not been tried yet ([ADR 0008](docs/decisions/0008-patch-devices.md), proposed).

**ARA** after VST3 hosting works in the sandbox: Arrangement first, since looping, quantised
Launcher clips do not fit ARA's linear timeline; Launcher view later. The design is
[ADR 0033](docs/decisions/0033-ara-hosting.md) (proposed) and the stages are the epic
[#587](https://github.com/suhina-daw/suhina-daw/issues/587): the document lives in the plug-in host,
audio reaches it through shared memory, and an ARA clip that would overlap another audio clip is
refused or suspended, never by losing its edits.

## What works now

<!-- FM Synth as a full FM instrument: operator waveforms and drawn partials, envelopes in seconds that loop, a filter and shaper per note, a second LFO up to audio rate, a modulation matrix, stereo spread, its own panel, and Random, which gives a sound new values by section (`device.randomize`).
- A new bullet goes in a file of its own under docs/works-now/ (its README says how), not here. -->

- Audio settings can open the active ASIO driver's native control panel, and
  show the engine block separately from the measured driver callback size.

- Theme skins: editable SVG/PNG controls with state variants and image sequences, configurable level-meter presentation including signal-driven artwork frames and theme-owned intensity, theme-owned toolbar layouts, and portable CSS/JSON/SVG/PNG packages with live literal-value synchronization. Suhina's own style engine (`suhina-style`, no browser engine) adds a retained native style tree, cascade layers, variables, calc(), media ranges, linear/radial/conic gradients, color-mix(), bounded box shadows, paint transitions/keyframes, Flex/Grid layout of the toolbar, the workspace panels, the track headers and the mixer strips. Bar/window geometry, remaining raw controls and further CSS effects still need integration.
- Theme states and tracks: `:checked`, `:selected`, `:playing`, `:recording`, `:armed` and `:muted` in theme CSS, a track's or clip's color as a `color` attribute, name colors, per-view track artwork, each bar's own separator line, styled menus, and a least Arrangement header width; a crash leaves a file in the data folder's `crashes/`.
- Theme control shapes: buttons, the toolbar's fields and the volume and pan fields take their background, border, corner radius, thickness and shadows from the theme's CSS (`#arrangement-volume`, `.value-fill`, `volume.track` artwork and the rest); a workspace panel can float over the view; a theme can put the Arrangement track headers on a side; Settings › Themes has a search.
- Theme presentation: native Launcher column widths and row heights come from the theme's CSS; mixer/name backgrounds consume authored materials, and stereo meter gradients retain fixed dBFS color positions with native peak/RMS opacity and lit-region glow. Fader scales move independently of the rail/cap.

- The green-and-white Suhina Sheet, blue/cream glass Suhina Meadow and brown pixel-textured Suhina Blocks are available as built-in themes. Sheet and Meadow include compact Session geometry, native CSS and original editable SVG controls; Meadow embeds an original generated green-hill background and liquid settings. Blocks uses brown plank CSS without landscape wallpaper, plus color-keyed SVG track textures.

- Private image backgrounds use a cached source and display-scaled, alpha-correct blur; Settings keeps its own readable material. Native Mica has been removed.

- Theme variants: a theme's settings are CSS custom properties, the core set every theme has and any it declares with `@property` (shown under Theme settings with a control for its type). A variant (`variants/<id>.json`) holds other values for them, such as a light and a dark version of one theme; the picker shows a swatch per variant, and a theme's settings are edited and saved in a variant, so built-in themes need no copy for it.
- Theme packages: Export theme… writes one theme as a `.theme.suhina` file with a SHA-256 manifest; dropping or opening one brings it in after checking every file, and `suhina-cli theme pack` and `theme validate` do the same from a terminal.
- Theme reach: sends, the add-track buttons, the ruler, loop bar and play position, clip parts and states (`:playing`, `:recording`), level-bar handles, fader sizes, a placeable mixer divider, the piano roll (grid, keys, notes with the clip's color, tools), each built-in device's panel (`#device-compressor`), and the ordinary buttons and fields in Settings, dialogs and pages take the theme's CSS; artwork reads the theme's variables, draws text and can be nine-sliced. New clips take their track's color (New clip color).
- Theme customization includes independent Browser/colored-surface text, alpha-preserving gradients, editable liquid strengths, a private image backdrop and configurable application-bar identity/project information.
- Private image backgrounds retain image compositing on transparent GPU windows; narrow Arrangement headers keep names, recording controls and meters separate.

- SDK sampler graphs can bind a sample while being added to a track; project saving,
  relocation and missing-file relinking retain the graph and its source separately.

- **Sampler graph building blocks:** typed sample resources, routed events, private voice/grain
  graphs, envelopes, loops, slicing, deterministic modulation, native stretch, versioned components
  and editable sampler/granular templates are executable through the Rust SDK host API.

- **Composable SDK sample source:** Rust-authored instrument graphs can bind PCM to
  independent polyphonic `sampler` nodes and process their audio with ordinary SDK nodes.
- Windows release, nightly and test packages include ASIO support: choose ASIO in Settings ›
  Audio › Driver, then an installed audio driver in Device. WASAPI remains available.

- ASIO device choices remain available during playback. Late plug-in replies do not
  mark a responsive host as hung, and obsolete starts unload away from the window.

- **Device SDK authoring:** checked Rust graph handles, parameter-source helpers and standard
  panel-control constructors produce the same data-only `.sd` devices and use the existing runtime.

- **SDK panel composition:** numeric formatting chains, inherited parameter metadata and local
  control-group coordinates simplify panels without changing their saved format or runtime.

- Every built-in effect, instrument and MIDI effect has editable controls in the device panel:
  its layout (in Rust, or as `devices/<name>/panel.json`: dials, buttons and band graphs in the compact panel, an expanded panel where a device has many parameters, and a generated list below the compact panel for parameters the compact layout does not place), or a parameter list generated from the device's own parameters,
  in 260 px columns at most 168 px high, continuing in columns to the right rather than scrolling. Each change is `device.setParam`, so it
  is one undo step and an automation lane takes it over. Built-ins are native code with a layout
  loaded by their id, not `.sd` files ([ADR 0021](docs/decisions/0021-device-graph-files.md) ›
  Amendment: device panels).
- A device with an expanded panel (`device.expanded` in a `.sd` file, version 5, or in a
  built-in's layout) has a button in its header that opens it over the main area; Escape or its
  close button closes it. Both panels change the same parameters.
- A running plug-in's device panel lists its parameters under its editor button, as a generated
  list that sets them by id (hidden and read-only ones left out), and stays in step both ways
  with the plug-in: what was changed in its own editor becomes the device's value with the
  next block, and the plug-in's editor follows the panel and automation.

- **Sampler:** single-source polyphonic sample and granular playback with an editable
  waveform, SDK controls, browser/system sample drops and recording from the armed
  track's selected audio input. Sample replacement is undoable; missing sources can
  be relinked. Multisample zones remain planned.

- Sampler has visible Sample/Slice/Grain modes, a source-tempo grid with snap,
  editable automatic boundaries with persistent corrections, stereo waveform lanes,
  pointer-anchored zoom, slice selection and audition, and separate slice overlap/release controls.

- Mixer selections move together: a send, fader or pan dragged on one of several selected tracks moves
  the others by the same amount while it is dragged, in one undo step, and Ctrl-click and Shift-click
  select from a channel strip's background too (`track.setMixerValues`). Sends stop at 0 dB.
- A plug-in editor in a window of its own is titled after its track and follows a rename or a move.

- Bluetooth headphones are in Settings › Audio › Output's Device list: a device that cannot say what
  it offers yet stays listed, an output connected while the page shows appears within a few seconds,
  and on Linux a running PulseAudio or PipeWire server is a driver of its own to choose them on.

- **Take lanes as child rows:** take lanes appear when a recording stops, with a mark on the clip
  while it runs; each lane sizes and zooms like a track; Ctrl and a drag paints an area across lanes
  to delete or cut (`take.deleteRange`, `take.cutRange`), pieces move like clips (`take.movePieces`),
  and a piece's lower corners bring back the recording around it (`take.trimPiece`); crossfades
  between parts show on the track and are set by a handle (`take.setCrossfade`), with their default
  in Settings; and a part moved or copied on the track takes its takes along
  ([#1078](https://github.com/suhina-daw/suhina-daw/issues/1078)).

- Value drags: the Arrangement's volume and pan bars and Main's volume bar drag up and down or across, whichever way a drag moves first. Settings › Appearance › Hide pointer while dragging (on by default) chooses whether the pointer hides during a value drag or shows the arrow of its direction, and a theme can choose for its own controls with `drag-pointer: hidden | visible`.

- The executable ships the NAM starter pack: the chosen amp models and cabinet impulse
  responses ride every build and unpack into the library's `Sounds/NAM/Amp models/Suhina` and
  `…/NAM/Cabinets/Suhina` folders at start, beside the user's own files and never over one; the
  old defaults `Documents/Suhina/NAM models` and `…/IRs` move into those folders at start. A
  file device's chosen state can be the pack's file by its `builtin:<device id>/<file name>`
  key, loading from the executable wherever the app runs. Six of the stock presets now name a
  shipped file, so adding them brings the model or cabinet with them.
- `device.savePreset` saves one device's values — and the file it selects — as the user's own
  preset into the library's `Presets/<device>/` folder; the device panel's menu has
  **Save as preset…**, the browser lists the user's presets beside the stock ones under their
  device, and its rows add them like any preset file.
- The NAM Amp Modeler and NAM Cab Loader have stock presets under *Stock presets* in the browser,
  five each, that set their controls (the amp's gain, EQ, HQ, delay and volume; the cabinet's
  phase, high pass, cuts, delay and volume). Four amp presets and two cabinet presets also
  select a shipped model or impulse response. Adding a preset adds a new device and changes no
  device already on the track; a preset without a file of its own lands on the folder's first
  file when dragged or quick-added. `device.add {stock}` and `track.add {stock}` add one by its
  key, dragging one from the browser does the same, and each is one undo step.

- Track and clip colors are the project's own in every theme: the color picker and new tracks
  and clips (from the window, the CLI or MCP) take Suhina's colors, and a theme draws a track's
  header, column, strip, lane, its clips and the piano roll from their `color` attribute
  (`attr(color type(<color>))`), with each Arrangement row a `track-lane` of its own.

- Themes style each part of the Launcher, the mixer, the Arrangement and the piano roll on its own: slots, the
  stop buttons, scenes, the lines between columns and slots, the grid lines, markers, the time
  selection, take lanes, automation lanes and points, meters and the strips' device lists are
  elements with their states (`slot[kind="stop"][queued]`, `grid-line[kind="beat"]`), and a
  theme that leaves them alone looks as before.

- Themes style the control bar, the tabs, the menus, Settings, the start page and the dialogs on
  their own: their words are `label` kinds, their title rows, lists, color swatches and theme cards
  are elements, every lit switch (a track's on switch, the computer keyboard, a Settings switch or
  chosen segment) has a lit look a theme states, and the detail area's splitter takes
  `[closed]` while the area is closed; a theme that leaves them alone looks as before.
- Themes style the browser, the clip panels, the follow action, device and device group panels,
  expanded panels and the piano roll's keys and toolbar on their own: their dim words, captions,
  titles and values are `label` kinds, a theme states their switches' lit look, and
  the Arrangement's header edge is a divider a theme can color; a theme that leaves them alone
  looks as before.
- Themes style egui's own widgets everywhere: a rule for `button` (`:hover`, `:active`,
  `:disabled`, `[checked]`), `text-input` (`:focus`), `menu` or `scroll-bar` reaches the scroll
  bars, text fields, drop-downs, check boxes, menus and pop-ups the views draw outside a style
  scope too, rebuilt only when the styles reset; a theme that leaves them alone looks as before.
- Suhina's own look is a base style sheet under every theme: a theme's rules always win over it, a
  theme that sets only color variables keeps every state, a rule like `mixer { --text-value: gold; }`
  colors a region through its variables, `"base": "none"` in `theme.json` leaves it out, and a
  `user.css` that sets `--accent` recolors Suhina Studio too. Every built-in theme looks as before, bar a few lit states in the layout showcase themes (Suhina Meadow, Blocks and Sheet), which are rewritten with the layout system.
- A theme keeps only the colors it sets, as the custom properties of its style sheet
  (`--accent`, `--window-background`): any other is Suhina Studio's, a saved or copied theme writes
  just those, and the old token names (`--surface-0`, `--line`) are no longer read. Every built-in
  theme looks as before, bar a few lit states in the layout showcase themes (Suhina Meadow, Blocks
  and Sheet), which are rewritten with the layout system.
- Themes lay out the track headers, the mixer strips and the transport in CSS, as the window and
  the bars: `mixer meter { order: -1 }` puts the meter before the fader,
  `mixer-toggles { flex-direction: column }` stacks solo, cue and arm, `display: none` takes a
  part away from painting and the pointer, and a fader laid out across the strip drags sideways.
  A theme with no rule lays out as before. Control placements (`.control-*` rules with offsets
  and anchors) are gone.
- Themes style more shared controls on their own: a theme states the lit look of a track's
  solo, cue and arm (a rule for every button reaches them too), and dials, the swing slider, text
  fields' underlines, routing fields (`dropdown[kind="subtle"]`), dialog buttons and a typed
  number (`text-input[kind="typed"]`) take their elements' rules; a theme that leaves them alone
  looks as before.

- Theme and variant picker: the theme in use heads Settings › Themes with its variant's name, a
  swatch per variant and a + that starts a new variant (Save or Cancel); right-click menus on swatches and cards use, edit,
  duplicate, export and delete them (to the system's Trash, after asking), with greyed
  items that say why for built-in themes. The variant editor previews changes live and writes them
  only on Save, Save as new variant or after asking on leaving; New theme… starts from Suhina's
  defaults or any theme with a name, author and description, and Theme info… edits them.

- The NAM Amp Modeler's panel is an amp head: its own artwork behind the controls, the pack,
  the model and the ◀ ▶ model steppers on one row, EQ, HQ and the Mid Freq's value under them,
  and six knobs on the plate. The texts, arcs, pointers and lit buttons take the theme's
  colors, and a theme's `device.knob.body` and `device.knob.pointer` artwork puts knobs of the
  user's own in place of the panel's.

- **Instruments that are switched off or missing stay silent:** they still take their track's
  notes, so no default tone plays in their place, and play again when switched on or relinked.
- **Groups apply their pan and can take sends:** a group's pan applies once to its sum and its
  post-fader sends; a send can go into a group, and solo follows sends as well as outputs.
- **Linked copies:** Duplicate linked in a clip's menu makes copies that keep one content, so
  editing any of them edits all; they carry a chain mark, and Unlink gives a clip its own content
  again. An ordinary duplicate stays independent.
- **Zipped projects:** a zip holding a project and its samples opens after a bar asks where to
  unpack it (beside the zip by default); `suhina-cli` takes `--extract-to <folder>`.
- **Sidechain:** a compressor or a plug-in can read another track as its key (its detector
  listens to that track while it processes its own). Choose the track with the chevron by the
  **Sidechain** button in the device's header or *Sidechain* in its menu, with where it is read
  (before or after the track's devices, or after its fader) and its gain; or from the source's
  track menu, *Sidechain to*. The button switches the key off and on and keeps its source. A
  plug-in hears the key on its sidechain input.
- **Renaming devices:** a device's menu starts with its name in a field; type a new one and
  press Enter. A renamed plug-in still loads as itself.
- **Notes stop at the instrument:** a plug-in effect after a track's instrument no longer gets
  the track's notes, so a compressor that MIDI notes can trigger no longer holds the sound down.
- **The original VST2 first:** a project saved with a VST2 plug-in opens it with the installed
  VST2 itself before a VST3 copy that only shares its id, so its saved sound loads; a VST3 that
  declares it replaces the VST2 still comes first.
- **A plug-in's process from the plug-in manager:** a row's menu has *Process* (one process per
  plug-in file, per vendor, or a process of its own for each), from the plug-in's next start.
- **No tone without an instrument:** a MIDI track with no instrument is silent, unless
  *Tone without instrument* (Settings › Devices) is on; a switched-off or missing instrument is
  always silent.
- **Folders:** Put in a folder in a track's menu gathers tracks (a selection, or one track) under a
  folder track that only groups them in view: what they play and where stays as it was. A folder
  folds, names and colors its tracks like a group, has no mixer controls and is kept in the
  project file.

- **Importing `.flp` projects (partial):** the window, `suhina-cli` and the MCP server open an FL
  Studio project file. Patterns become clips on the instrument or sample tracks they play, shared
  across placements; samplers, audio clips (fades, gain, stretch timing as warp markers), wrapped
  VST2 and VST3 instruments and effects with their saved state and sidechains, parallel instrument
  patches as device groups and neutral layers come in, with known effects as approximate built-in
  substitutes. Mixer routing becomes groups and sends, a mixer insert fed by one source folds into
  its track, an instrument's own mute switches its device off and a mixer mute stays on its track
  or group. Volume automation of audio clips becomes gain envelopes and supported device and mixer
  automation becomes lanes on its owner; playlist colors and groups become track colors and
  folders. Samples are found beside the project or in the browser's library. Everything else
  (step-sequencer notes, note expression, unsupported plug-ins and curves) is kept in the project
  and named in the import's warnings (`docs/spec/flp-model-mapping.md`).
- **Plug-in instruments at FL's level:** an imported plug-in generator's channel plays 3 dB louder
  than before, as FL plays it; audio clip channels were already right.

- Theme diagnostics: `suhina-cli theme render <theme> --scene <scene> --probe x,y` names the
  element at a point of the window and every rule that matches it, with what became of each
  declaration (applies, overridden, or dropped and why); `--outline` draws every element's box
  and name over the pictures; `--coverage` lists the theme's rules that matched no element in any
  scene.

- Audio editor: double-click an audio clip to see its whole file large under a bar, beat and
  sixteenth ruler, with its warp markers. Add a marker by double-clicking the waveform, drag it to
  stretch or squeeze the sound on either side (on the grid, Alt for free), double-click it or
  click it and press Delete to remove it, place a marker on every transient with one click, and
  reset the warp from the clip panel. The clip panel is resizable, has six warp
  modes, and a clip's end follows the audio when it is stretched. Dragging the ruler zooms and
  scrolls, with a magnifier for the pointer.

- **Compressor display:** the Compressor's panel has a display between its dials with three
  views: **Curve** (the transfer curve, a ring dragged for the threshold and the ratio),
  **Activity** (four seconds of the level, the output and the gain reduction scrolling by) and
  **Meters** (input or sidechain, gain reduction and output, each with its peak above it; a
  right-click chooses the highest peak, a held peak or the level now). Its dials are grouped by
  what they do, and the ratio reads `4.8:1`.
- **Detail area clicks:** one click on a clip only selects it: the track's devices, or the clip
  view, stay as they are. A double-click on a clip opens its editor; a double-click on a track
  header shows its devices.

- 32-bit Windows plug-ins (VST2, VST3, CLAP) run in 64-bit Suhina through a 32-bit plug-in host
  installed beside the 64-bit one (`suhina-plugin-host-32.exe`): they are scanned, loaded,
  saved and shown with their editors like any other, each in its own sandboxed process. ARA is
  not available to 32-bit plug-ins.

- The EQ has up to 24 bands: a double-click on its display makes a band there, delete frees its
  slot without renumbering the others, and each band is placed Stereo, Left, Right, Mid or Side
  with its own curve colour, or split into a left/right or mid/side pair. A tilt shelf and a flat
  tilt join the band types, and a cut falls 6 to 96 dB per octave. A band can be Dynamic (its
  gain moves with its level) or Spectral (only the narrow parts that stand out move), with its
  range, threshold (or one that follows the band), attack and release (or times that follow the
  band), a free detector range, detail, tilt and a Soft way; Spectral cuts are made linear-phase,
  with look-ahead or with no delay at all, at a resolution of 1024 to 8192, and a live curve shows
  every band that moves. The panel is a band column beside a display that grows with its room,
  with an output meter: values can be typed (a frequency also as a note or as 6k3), several bands
  selected and dragged together, copied and pasted, a band held to hear it alone (its range, what
  its detector hears, or what it removes), a curve drawn to make bands, and the wheel, Ctrl, Alt
  and Shift each do their part on a dot. The analyser shows the output, the input and another
  EQ's output with the strong parts they share marked. Its expanded panel is a strip over the
  device row, with the selected band's controls floating under the curve once the strip is tall;
  while it is open the compact panel lists the bands. Eight stock presets ship with it. Projects
  saved with the old two curves, or with the old fixed cuts, load with the same sound.

- **DAWproject import and export:** open a `.dawproject` file and save a copy as one — tracks and channels, arrangement and launcher clips, notes, audio with warp markers, markers, tempo and time-signature changes, channel and device automation, scenes, and VST2, VST3 and CLAP state; audio and state travel inside the package, and what the format cannot hold is listed after the open or save.

- A Launchkey 61 MK4 surface program ships with Suhina: its 2x8 pads launch clips and show their
  state, Shift + the DAW pad opens the selected clip's 16-step sequencer in the piano roll (chord
  entry from the keyboard, Shift + step note editing, Function copy/paste, doubling and grid, and
  a Scene Launch clip-select page), and Drum mode takes the DAW Drum layout, lights the pads in
  the selected track's color, and plays and records through the armed instrument. The faders mix
  and the ninth is Main; the fader buttons arm and select; the encoders follow the selected
  device's dials, switches and lists, the mixer, the sends (making a missing send) or the
  Arrangement transport (scrub, both zooms, loop points, markers and tempo); the transport and
  workflow buttons run the session, including a view-aware Record, Capture MIDI with sustained
  notes, Quantise, pause and a double-Stop; the project's scale root and type go to the device;
  the screen names the track, the encoder, the fader, the bank, the device and the pad mode; and
  the Launcher outlines the 8x2 window the pads see. The script enters the controller's DAW mode
  and leaves it on quit.

- **Subtractive** is a built-in subtractive synthesizer: two band-limited oscillators, a sub
  oscillator with waveform-specific Shape and noise, filter routing and low-pass, 24 dB low-pass,
  high-pass, band-pass and notch modes with a live response graph and gain-staged saturation, two
  ADSR envelopes with a cycling Envelope 2, two nine-shape LFOs with On toggles, local modulation
  slots and a three-row matrix, Poly/Mono/Stereo/Unison voice modes, per-voice Variation, loudness
  compensation, identified per-note expression, a compact panel with a live peak meter, a full
  expanded editor with per-device controller parameter mapping, and five stock presets.

- User presets can be deleted from the browser and the quick-add palette: a right-click offers **Delete**, which asks once and names the preset before moving the `.preset.suhina` file and the collected `.assets` folder beside it to the system Trash; the preset's pin, recent places and tags are forgotten, while stock presets, `.syx` banks and presets in added folders are left alone.

- A plug-in's generated panel has **Configure**, a parameter manager in the plug-in manager's
  style: a library sidebar and search, a table of every parameter its plug-in offers, and a
  detail panel for the one picked, which its title row drags about the window. A parameter can
  be hidden from the panel or shown again (the heading check box does it for every filtered
  row at once), and each continuous one drawn as a native knob or a slider; the choices are
  saved with the project, and a hidden parameter keeps its value and automation.

- A preset file loads into a running plug-in with `device.loadPreset`: a VST3 preset (`.vstpreset`) saved
  from that plug-in, or a VST2 program or bank (`.fxp`, `.fxb`). An attached agent is told to look at the
  person's samples, presets and plug-ins before it picks a built-in sound.
- Plug-ins' preset files (`.fxp`, `.fxb`, `.vstpreset`) are listed under Presets in the browser; one
  dragged there or from the file manager to a track or to the empty area adds the plug-in it is for,
  starting on the preset. Where two installed plug-ins open a type, the plug-in manager says which
  one does, a VST3 by default.
- Serum 2 VST3 loads `.SerumPreset` files directly from the browser or with `device.loadPreset`
  without moving the pointer or requiring an open plug-in window.
- A folder of the browser is kept for all files, for samples or for presets, chosen when it is added
  and in its right-click menu: a folder of presets keeps a plug-in's own audio files out of the
  sample search and the sample map.
- An audio clip is cut at its note starts with `clip.splitAtTransients`, in one undo step; `clip.transients`
  lists them and `clip.warpMarkers` reads a clip's warp markers, both without changing anything.
- An approved agent can request up to four seconds of audio with `audio_listen` when sharing is
  enabled. Recent playback comes from the main output without rendering the project again.
  `audio.analyze` measures audio locally even when sharing is off.
- The read-only MCP tool `agent_knowledge` finds the built-in music guides and draft patterns.

- **Cello:** a bowed cello powered by the vendored Spectral FFT engine: C2/G2/D3/A3 strings, always-on simple four-voice polyphony, the shared 15 Spectral parameters, compact and expanded panels ([spec](https://github.com/suhina-daw/suhina-daw/blob/next/docs/spec/cello.md)).
- **Double Bass:** a bowed double bass powered by the vendored Spectral FFT engine for its C1–G4 range, always-on simple four-voice polyphony, the shared 15 Spectral parameters, compact and expanded panels ([spec](https://github.com/suhina-daw/suhina-daw/blob/next/docs/spec/double-bass.md)).
- **Viola:** a bowed viola powered by the vendored Spectral FFT engine: C3/G3/D4/A4 strings, always-on simple four-voice polyphony, the shared 15 Spectral parameters, compact and expanded panels ([spec](https://github.com/suhina-daw/suhina-daw/blob/next/docs/spec/viola.md)).
- **Violin:** a bowed violin powered by the vendored Spectral FFT engine: always-on simple four-voice polyphony, Sounding Point, Bow Noise, Vibrato Depth, Bow Lift / Decay, Mute, Pizzicato, Articulation, Harmonic, Expression CC, Pan, Volume, Mic Blend, Room, Finish and Room / Finish ([spec](https://github.com/suhina-daw/suhina-daw/blob/next/docs/spec/violin.md)).

- A device added from a preset, stock preset or plug-in preset file shows the preset's name in
  its header instead of the device's own name, and hovering the title says "Preset of <device>";
  a device added without a preset keeps its own name.

- Lion, a multi-stage saturation and coloring effect: three shaper-and-filter stages in seven routings, tilt tone with color compensation, feedback delay, two LFOs, envelope follower and noise through a 36 by 4 modulation matrix, compressor and output clip; a Live Set's multi-stage saturation device imports into it ([spec](docs/spec/lion.md)).

### M0 Foundation
- Rust workspace, GPL-3.0-or-later, CI (fmt, clippy `-D warnings`, tests) on Linux, Windows and
  macOS for every change; macOS does not block merging yet.
- A nightly build of `main` for Linux, Windows and macOS, with the desktop app, the CLI and the
  plug-in host, published every night as the `nightly` release
  ([`docs/releasing.md`](docs/releasing.md#nightly)).
- On macOS the desktop app is `Suhina.app`, opened from Finder and dragged to Applications, with
  the CLI and the plug-in host inside it ([`docs/releasing.md`](docs/releasing.md#packages)).
- Clean-room rules for people and agents ([`CONTRIBUTING.md`](CONTRIBUTING.md)) and the agent
  guide ([`AGENTS.md`](AGENTS.md)): no panics, no `unsafe` outside the two plug-in hosting crates, real-time safety, sandboxed plug-ins.
- Contributor process: DCO sign-off, a pull request template with a clean-room confirmation and a
  hand test, CI running fmt, clippy and tests, and a channel for reporting IP concerns.
- `docs/INDEX.md` and `docs/commands.md` are generated on `main` after every merge; issue forms
  for bugs, plug-in problems, features, presets and new devices set area and platform labels;
  release notes come from git, and the nightly and releases are announced on Discord.
- DAW-neutral project model: tracks and mixer channels apart, a pool of clip contents placed by
  clips, so per-track clips and shared patterns both fit
  ([ADR 0001](docs/decisions/0001-daw-neutral-model.md)).

- Project switches keep the audio device open and retain each open project's
  plug-in instances without rendering background projects. Returning to a project
  keeps it stopped without replaying its previous notes or buffered audio. Browser previews reuse
  the same output. Device changes wait for the old audio owner to finish; a stuck
  shutdown prevents overlapping driver instances and preserves the project.

### M1 Reading Live Sets
From Live Sets we authored ourselves in Live 12.4 ([format spec](docs/spec/als-format.md),
[corpus guide](docs/spec/als-corpus.md)):
- tempo and time signature (read from their automation default, where Live keeps them)
- tempo and time-signature changes over the song, from the breakpoints of the same envelopes
  (confirmed for the tempo by a corpus file, still to be confirmed for the time signature;
  [tempo map](docs/spec/tempo-map.md))
- MIDI, audio, group and return tracks; volume, pan, track on/off, sends (read, kept and
  played), routing into groups
- scenes, session clip slots and arrangement clips
- MIDI clips with notes (velocity, release velocity, deactivated notes), start and end markers,
  loop, deactivated clips
- audio clips: file reference, warp on/off, warp markers, warp mode, clip gain, transpose
- device chains: VST2 and VST3 plug-ins with their id and state kept; the format's own devices:
  those Suhina has a counterpart for with their settings, the rest as placeholders
  ([device import](docs/spec/device-import.md))
- a delay and an algorithmic reverb; the matching devices in a Live Set to import come in as them
  with their panel settings; the delay's Equal-Loudness option is not read and imports as the
  linear mix law ([delay](docs/spec/delay.md), [reverb](docs/spec/reverb.md),
  [import](docs/spec/device-import.md))
- the Pitch MIDI effect, with its settings ([pitch](docs/spec/pitch.md))
- a saturator; a Live Set's Saturator comes in as it with its panel settings, Hi-Quality aside
  (Suhina always oversamples) ([saturator](docs/spec/saturator.md))
- an EQ of up to 24 bands; the matching device in a Live Set comes in as it, both curves of every
  band on bands 1 to 16 and its mode as their placements, with Scale and Adaptive Q; its
  oversampling option is noted and not used
  ([EQ](docs/spec/eq.md), [import](docs/spec/device-import.md))
- a MIDI clip's scale (root and mode), which Pitch follows; a scale Suhina has no mode for comes
  in as none, with a warning
- anything not understood yet is skipped with a warning; the project still opens

- arrangement automation: the envelopes of tracks and the main track on volume, pan and track
  on/off, on the parameters of the format's own devices Suhina has a counterpart for (its sample
  players too), on a rack's first eight macros and on hosted plug-ins' parameters come in as
  lanes, with their curves and jumps; a send's, a device switch's and the envelopes of VST3
  parameters stored in a range of the plug-in's own are named in a warning (format spec › Automation)

- an audio clip's warp mode: each of the format's six modes comes in as Suhina's stretch mode for
  the same purpose, on clips and on a sampler's sample; a clip also takes the settings of its mode
  (slices, tail and envelope; grain; grain and scatter), and a setting Suhina's mode has not is
  named in a warning (format spec › Warp modes)

### M2 Playing
- `suhina-cli play` plays a set, or one launcher scene, on the default output or the one chosen
  (`--host`, `--device`, `--buffer`, `--exclusive`; WASAPI exclusive, ASIO with the `asio`
  feature); `render` writes a 32-bit float WAV. Both run the same engine code.
- Built-in effects and instruments on a track run in a chain before its fader; MIDI notes play
  on the track's instrument when the chain starts with one (the FM synth), otherwise as sine tones. Group and
  master volume and mute apply. A group with devices is a bus: its devices run over the sum of
  its tracks, with latency compensation on every path. `--fm` on `play` and `render` puts the FM synth on every MIDI
  track, with a voice from a DX7 file; `suhina-cli fm-synth voices` lists a file's voices.
- Device groups play: devices grouped on a track run in parallel branches, each with its own
  volume, pan, mute and solo, summed with a mix against the dry signal and an output gain;
  instruments in a group are layered on the same notes, and groups nest four deep
  ([spec](docs/spec/device-groups.md)). Ctrl+G puts the devices picked in a strip's list or the
  chain into a group, Ctrl+Shift+G takes one apart; the group's panel sets its mix and gain and
  each branch's volume, pan, mute and solo, and shows a branch's devices after it. Plug-ins run
  inside groups too. Commands: `device.group`, `device.ungroup`, `device.addGroup`,
  `device.move`, `device.duplicate`, `branch.*`, with device paths such as `"2/1/0"`.
- The NAM Amp Modeler and NAM Cab Loader run a `.nam` model and a `.wav` impulse response from
  the NAM folders in Settings, with `device.setNamFile` to load a file and `device.file` to read
  it ([nam spec](docs/spec/nam-amp-and-cab.md)).
- Multiband dynamics: the multiband effect splits a track into three bands and gives each an above stage (downward compression or upward expansion) and a below stage (upward compression or downward expansion), with Amount and Time over all of them; a Live Set's multiband dynamics device imports into it with its settings ([spec](docs/spec/multiband.md)). Its panel shows each band's level, gain change and the input spectrum as it plays, with crossovers and thresholds dragged directly, a solo per band and an OTT quick preset. The side-chain is planned.
- Live values on device panels: a built-in device can hand its panel levels, gain changes or a spectrum while it plays ([ADR 0032](docs/decisions/0032-device-readouts.md)); the multiband panel is the first to use it.
- MIDI effects run before a track's instrument: the pitch effect transposes the notes by
  semitones or by steps along the playing clip's scale and keeps them inside a window of keys
  (Block, Fold, Limit); a note-off always ends the key its note started
  ([spec](docs/spec/pitch.md)). On a track with no instrument the changed notes play as the
  track's sine tones. It is in the browser under **MIDI Effects** and is set through
  `device.setParam`, an automation lane or its generated parameter list in the device panel.
- Sends and return tracks play: each track sends to each return before or after its fader; a
  return runs its devices over what it is sent and plays into the main channel or a group, with
  latency compensation on every send; loops are refused (`track.setSend`, `track.setSendMode`,
  `return.add`, `return.remove`, `return.rename`; [spec](docs/spec/sends-and-returns.md)).
- Tempo and time-signature changes over the song (the tempo map): tempo steps and ramps, and
  signature changes at bars, saved in the project file and edited with `tempo.addPoint`,
  `tempo.movePoint`, `tempo.deletePoint` and `timeSignature.add`/`move`/`delete`. Notes, audio
  clips (stretched or re-pitched), fades, the playhead, launched clips, launch quantisation and
  the metronome all follow it; a ramp is converted exactly, so nothing drifts. The bar ruler
  numbers bars through the signature changes and marks every change
  ([spec](docs/spec/tempo-map.md)). The arrangement loop keeps its beats through a tempo change.
- A launched scene's tempo or time signature overrides the tempo map until
  `transport.followTempoMap`, the next start of the transport or an edit to the map
  ([spec](docs/spec/tempo-map.md#scenes-and-the-tempo-map)).

- The time signature is changed in the window: the control bar's numerator and denominator
  drag up and down on their own (the denominator through 1, 2, 4, 8, 16) with the grids
  following, take a typed `6/8`, `6-8` or `6 8` that steps from one number to the other, and a
  chevron lists the common ones, for the song's start signature
  (`transport.setTimeSignature`) or the change at the playhead; the Arrangement ruler's
  right-click menu sets the signature from the nearest bar line or removes a change there, and a
  change's line on the ruler drags to another bar
  ([#1259](https://github.com/suhina-daw/suhina-daw/issues/1259)).

- An experimental **Instrument** combines a struck-modal body with local single-sample
  playback, with a compact native panel, a source blend, key/root mapping and project source
  persistence. Its first modal revision is explicitly experimental; calibrated acoustic
  families and automatic sample fitting remain planned.

- An experimental **Instrument** combines a struck-modal body with local single-sample
  playback, with a compact native panel, a source blend, key/root mapping and project source
  persistence. Its first modal revision is explicitly experimental; calibrated acoustic
  families and automatic sample fitting remain planned.
- MIDI inputs can use automatic or manual MPE zones for independent live pitch, pressure and
  timbre in FM Synth and Sampler. Direct SDK voice groups expose those per-note signals.
  Settings retain each input's zones and bend ranges. Expression recording and editable curves
  remain separate work; unsupported instrument chains use ordinary-note compatibility.

- Drum kits play: `device.addDrumKit` adds 128 pads, one for each MIDI key, in eight scrollable banks of
  sixteen; each pad is a chain with a Sampler at its note; a pad plays only its key and velocity range, a choke group cuts the other
  pads in it, and a sample dropped on a pad fills its Sampler with the pad's note and one-shot
  playback in one undo step, and a map selection fills the pads from the one dropped on.
  `pad.loadSample`, `pad.clear`, `pad.move`, `pad.copy`, `pad.swap` and `pad.layer` edit a pad's
  chain, and `pad.setNote`, `pad.setVelocityRange`, `pad.setChoke` and `pad.setOutNote` change a
  pad's trigger key, velocity range, choke group and outgoing instrument note, and `branch.rename`,
  `branch.setVolume`, `branch.setPan`, `branch.setMute` and `branch.setSolo`
  work on a pad as on any branch. Pads drag to move, copy, swap or (Alt/Option-drag) layer onto
  another pad in a nested instrument group, take MIDI effects before their instrument and
  instrument and effect drops, edit their trigger note and velocity range in the pad menu, clear
  in one step, send post-fader to up to four shared effect returns (`pad.addReturn`, `pad.setSend`)
  that hold built-in, `.sd`, Faust and plug-in effects,
  and are mixed in a pad mixer that opens beside the pads, with names, levels, pan, mute, solo and
  sends; the panel keeps every device's height, and each pad has a play button that sounds it
  without picking it. A pad
  can audition a replacement sample before accepting it as one undo step, and empty pads are
  skipped by the audio engine. On a drum kit track the piano roll shows only populated pads,
  named by their sounds and tied to their trigger keys, and a sample dragged over a pad outlines
  the pad it will fill before release. An open Sampler's waveform shows its own read head for
  both pad audition and clip playback. A kit saves as a preset from its panel and comes back from the
  browser under **Instruments › Drum Kit**, samples, returns, sends and outgoing notes all; the
  row is also in search and quick-add, and a drop on empty track space makes a MIDI track with the
  default kit. Optional MIDI pad-controller bank sync and live MIDI pad follow are off by default
  under Settings › MIDI ([spec](docs/spec/drum-kit.md)).

- A device group's eight macros move the parameters mapped to them: right-click a parameter of a
  device inside a group and pick **Map to macro ▸ Macro 1 … 8**, and the group's panel shows its
  row of macro knobs; turning one sets each mapped parameter over its range, heard at once and
  saved with the project. A mapped parameter is marked and follows only its macro; a nested
  group's macro can be mapped by the outer group's, and plug-in parameters can be mapped while the
  plug-in runs. Loading a sample or changing a pad's note refuses with the macro named when it
  would overwrite a mapped parameter (`docs/spec/device-groups.md` › Macros). Commands: `macro.map`,
  `macro.unmap`, `macro.rename`, `macro.list`, and `device.setParam` on `macro.1` … `macro.8`.

- Instrument's modal source can play experimental **bar and tine bodies**: Marimba, Vibraphone,
  Xylophone and Glockenspiel bars and a plucked Kalimba tine. Bars have per-note tuned modes with
  wood or metal decay, a tube resonator under the marimba, xylophone and vibraphone bars, strike
  position on free-free bar mode shapes, and a mallet whose hardness, weight and velocity set the
  contact time and the knock of its head, so harder and faster strokes sound brighter. The tine has
  clamped-free modes, starts from a pluck and rings into a small box resonance. Tuning, Ring and
  Torsion shape the chosen body on an Advanced page. The Model page shows the sound itself: silk
  ribbons of very fine dots that flow behind the controls and swell, raise a ribbon per mode and
  throw sparks as notes play, from the Instrument's live mode energies, around one large Hardness
  dial. A key is one bar, so a roll strikes the same ringing bar again instead of
  stacking voices; bars spread across the stereo image by key. The vibraphone motor and damper
  pedal, and calibration against recordings, are not done yet.
- The experimental **Instrument** can adopt bounded modal profiles as a single undoable edit.
  Stored resonances become its playable sound, shaped by the same Model controls, and survive
  project save/reopen without refitting. The original model revision keeps its existing sound.

- Drum Enhancer: an all-in-one drum bus effect with input Trim, fixed Comp, Soft, Medium and Hard Drive, Crunch, Damp, Transients, Boom with Decay and Audition, Dry/Wet and Output, its own theme-colored panel, and a matching device from a Live Set imports into it ([spec](docs/spec/drum-enhancer.md)).

- Drum Synth: a one-shot synthesized drum voice with Kick, Snare, Hi-hat, Clap, Tom and Cymbal voices, each with its own tuning, decay and tone controls, a shared Volume, a Hi-hat choke group that cuts other hi-hats on a drum kit's pads or a group's branches, and a compact panel with the selected voice's dials and its decay envelope as a curve ([spec](docs/spec/drum-synth.md)).

- Bus compressor: a stereo-linked bus compressor with stepped Ratio, Attack and Release (Auto
  as a fast and a slow release follower), Range, Makeup, soft clip, Dry/Wet, a side-chain key
  with Gain, equal-power Dry/Wet, Listen and six-type EQ, and 2× oversampling; its compact face
  and expanded strip follow the theme; the matching device in a Live Set comes in with its settings
  (the external side-chain routing is not imported and gives a warning)
  ([spec](docs/spec/bus-compressor.md)).

### M3 Commands and agents (in progress)
- Every edit is a command with an id, typed parameters and one undo step; failed or invalid edits
  leave the project unchanged ([ADR 0002](docs/decisions/0002-commands.md)).
- Commands for the project, tracks, clips, undo, the open projects, plug-ins, devices, the audio output, the library and the sample map:
  [`docs/commands.md`](docs/commands.md) lists every one with its parameters (generated from the
  registry; `suhina-cli commands` prints them).
- Several projects open at once, like tabs, one of them active and playing; commands go to the
  active one or to a named one ([ADR 0007](docs/decisions/0007-several-open-projects.md)).
- `suhina-cli mcp` serves them to agents over the Model Context Protocol, with file access
  only below granted roots ([`docs/mcp.md`](docs/mcp.md)).
- `suhina-cli mcp --attach` lets an agent work on the projects open in the running app, once the
  person turns it on in Settings and allows the connection (optionally remembering the decision
  until the last project closes or is replaced, or Suhina quits): its edits show in the window at once and undo
  with Ctrl+Z; starting a build that is running opens the project there as a tab
  ([ADR 0028](docs/decisions/0028-mcp-in-the-running-app.md)).
- Edits and undo/redo are heard by a playing engine from its next audio block, without a gap:
  a new graph is swapped in at an exact frame and playing clips carry on; device parameters go
  as messages, without a new graph
  ([ADR 0005](docs/decisions/0005-edits-while-playing.md)).
- Projects are saved in Suhina's own format, `.suhina` (versioned JSON, plug-in state included,
  audio referred to by path): `project.save { path?, copy? }`; `.suhina` files open in the app,
  `suhina-cli` and MCP like Live Sets do ([ADR 0010](docs/decisions/0010-project-files.md),
  [spec](docs/spec/suhina-format.md)).
- Automation envelopes for a track's volume, pan and mute and every built-in and `.sd` device parameter:
  lanes of points with curves and jumps, edited point by point with `automation.addPoint`,
  `movePoint`, `deletePoint`, `clear`, `setEnabled` and `list`, saved in the project and followed by
  playback and renders (device parameters split at their points and every 64 frames, mixer gains
  moving frame by frame); setting an automated parameter by hand turns its lane off until it is
  turned on again ([#395](https://github.com/suhina-daw/suhina-daw/issues/395),
  [spec](docs/spec/automation.md)).
- Automation lanes in the Arrangement view: the envelope button on a track header shows lanes
  under the track, one per chosen parameter (volume, pan, mute, each built-in or `.sd` device parameter);
  a click adds a point on the grid (Alt: free), points are dragged, selected (a box, Shift-click)
  and moved or deleted together, a segment's curve is bent by dragging it, and a lane a manual
  change turned off is turned on again from its header; each edit one undo step through the
  `automation.*` commands ([#420](https://github.com/suhina-daw/suhina-daw/issues/420),
  [spec](docs/spec/automation.md#in-the-arrangement-view)).
- Automation points added on the line: a click on or near an envelope adds a point on it, so a
  level or straight segment stays exactly so, and a lane without points shows a faint line at
  the parameter's value that a click puts the first point on
  ([#736](https://github.com/suhina-daw/suhina-daw/issues/736),
  [spec](docs/spec/automation.md#in-the-arrangement-view)).
- Backups: each project with unsaved changes is copied to `.backup/` beside its file (a project
  never saved: to the settings folder) every 5 minutes by default, at another interval, before
  critical operations (closing, quitting, relinking, adding files, loading a plug-in, deleting a
  track) or never, written on a background thread, the newest 20 kept; after a crash the
  next start offers the backup back, to open as an unsaved project tied to its file
  (`project.autosave`, Settings › Projects and backups › Backups, [spec](docs/spec/backups.md)).
- Clips, arrangement lanes and scenes have ids that stay the same when they are moved or edited and
  are never used twice; commands name a clip by its id (`clip`), so an agent's target does not move
  when other clips do, and the positional `index` is deprecated
  ([#568](https://github.com/suhina-daw/suhina-daw/issues/568),
  [ADR 0025](docs/decisions/0025-object-identity.md)).
- Still to do: more commands (notes, [#200](https://github.com/suhina-daw/suhina-daw/issues/200);
  clips), MCP resources.

### M4 Clip launching (in progress)
- The engine launches clips and scenes on a quantisation grid: bars or note values (triplets
  too, or none), following the time signature; 1 bar by default
  ([spec](docs/spec/clip-launching.md)).
- One clip per track; a clip loops until it is stopped or replaced, a clip without a loop plays
  once. Scenes launch their row, empty slots with a stop button stop their track, and a scene
  tempo changes the tempo at the launch.
- A track that launched a clip leaves its arrangement clips until "back to arrangement": in
  the Arrangement view its lane dims, and while any track plays launched clips the ruler shows
  a **Back to arrangement** icon at its right end, which returns every track to the arrangement.
- Scenes are edited with commands and from the scene button's right-click menu: insert,
  duplicate (with copies of its clips), delete, rename, and a tempo and time signature that
  apply when the scene launches (bars and the metronome count in the new time signature from
  there). Playing clips stay with their row when scenes are inserted or deleted while playing
  ([#404](https://github.com/suhina-daw/suhina-daw/issues/404)).
- A slot's mark is the shape its click does: a play triangle in the track color while stopped,
  a stop square while playing — a playing trigger clip's click stops it, and a playing scene's
  row stops on its button's click (`scene.stop`). The Delete key takes a selected slot's clip
  off its slot.
- A sample dropped into a slot loops over the whole file even when its tempo is not known (it
  plays at its own speed); `clip.setLoop` switches a slot clip's loop off to make a one-shot.
- An arrangement clip goes into a clip slot, and a slot's clip onto the arrangement, as a copy
  with its gain, warping, loop and fades: Copy and Paste in the right-click menus, Ctrl+C and
  Ctrl+V on the selected clip or slot (`clip.copy` and `clip.paste` take `scene`), or a drag held
  over the other view's name in the control bar until the view switches
  ([spec](docs/spec/clip-launching.md) › Clips between the arrangement and the slots). Within
  the Launcher view a drag **moves** a clip to the slot under the pointer, swapping with what is
  there (`clip.moveSlot`); Ctrl+drag copies.
- A clip is renamed from its right-click menu, a slot's or an arrangement clip's: the name field
  at the menu's top, applied with Enter or **Rename** (`clip.rename`; an empty name clears it).
- A metronome (`transport.setMetronome`, off by default): a click on every beat while the
  transport runs, higher on the first beat of a bar, following tempo edits and scene tempos.
  Count-in comes with recording.
- Warped launched clips are time-stretched like arrangement clips, and re-pitched after a tempo
  change.
- Transport commands (`clip.launch`, `scene.launch`, `track.stop`, `launcher.*`,
  `transport.play`/`stop`/`setPosition`) reach the audio thread through a lock-free queue:
  `suhina-cli play --launcher` takes them as typed lines, `suhina-cli mcp --audio` from
  agents, and `project_render` renders a script of them offline.
- Follow actions: after its follow time (beats, or the clip's length) a slot clip runs action A
  or B, picked by chance: stop, play again, previous, next, first, last, any, other, or jump to
  a scene's slot, on the exact frame, saved in the project (`clip.setFollowAction`).
- Launching a slot clip selects it, and the detail area shows its follow action: an on switch,
  the follow time and a switch that links it to the clip's length, actions A and B (a jump picks
  its scene) and their chances, each change one undo step (`clip.setFollowAction`).
- Launch modes (trigger, gate, toggle, repeat), legato and per-clip launch quantisation:
  `clip.setLaunchMode`, `clip.setLegato`, `clip.setQuantization`, and `clip.release` for the
  release of a slot's launch button; in the Launcher view a slot launches as the mouse button goes
  down, and right-clicking a clip sets its launch settings
  ([spec](docs/spec/clip-launching.md#launch-settings)).
- Computer keys and a MIDI controller's pads and keys launch slots, scenes and stop buttons:
  Ctrl+M or **Map** in the title bar maps the next key or MIDI note to the clicked control, and
  a key or note down and up are the press and release, so gate and repeat clips play from the
  keyboard or the pads. A mapped note launches and does not also play the armed tracks; pads
  launch in either view. The mappings are kept in the project's controller mappings
  (`mapping.add`) ([spec](docs/spec/clip-launching.md#launching-from-keys-and-notes)).
- Still to do: fades on launched clips
  ([#104](https://github.com/suhina-daw/suhina-daw/issues/104)), reading the global
  quantisation from a Live Set, and checking the behaviour marked as hypotheses in the spec
  against Live.

- The metronome's click plays pre-fader by default: devices, fader and mute on the main channel
  leave it alone. Its right-click menu, in the control bar and the main strip, can put it
  post-fader, on the cue output only or through the main channel, and picks its sound by family
  (Tones, and Soft with its four variations) and a sound of its own for a bar's first beat; each
  folder of sound files in the library's `Sounds/Metronome` is a family of its own. The click
  stays in time with a main channel that adds latency.

- Extensions: an extension folder's Lua script runs in Suhina's shipped runner, one process
  per script, watched and restarted; the `extensions.*` commands add, list, restart and remove
  it (an agent runs them over the running app's MCP, and `suhina-cli commands` lists them). A
  running script receives every message of the MIDI ports its manifest claims, system exclusive
  included, and what it sends back reaches the device; its `suhina.command`, `suhina.read` and
  `suhina.subscribe` calls run Suhina's commands on the open project, undo included. The
  Settings › Extensions panel and permission enforcement wait.

- Extensions: an extension folder's Lua script runs in Suhina's shipped runner, one process
  per script, watched and restarted; the `extensions.*` commands add, list, restart and remove
  it (an agent runs them over the running app's MCP, and `suhina-cli commands` lists them). A
  running script receives every message of the MIDI ports its manifest claims, system exclusive
  included, and what it sends back reaches the device; its `suhina.command`, `suhina.read` and
  `suhina.subscribe` calls run Suhina's commands on the open project, undo included. The
  Settings › Extensions panel and permission enforcement wait.

- Extensions: an extension folder's Lua script runs in Suhina's shipped runner, one process
  per script, watched and restarted; the `extensions.*` commands add, list, restart and remove
  it (an agent runs them over the running app's MCP, and `suhina-cli commands` lists them). A
  running script receives every message of the MIDI ports its manifest claims, system exclusive
  included, and what it sends back reaches the device; its `suhina.command`, `suhina.read` and
  `suhina.subscribe` calls run Suhina's commands on the open project, undo included. The
  Settings › Extensions panel and permission enforcement wait.

- The shipped APC40 MkII surface program: its clip pads blink between bright and dark green
  while playing, blink yellow while queued and blink red while recording; Stop All Clips, the
  scene buttons and the track
  Stop/Activator/Solo/Arm/Select buttons work; the faders follow the window's volume fader law;
  return tracks take the rightmost strips and the strips follow moved tracks; Bank makes the Bank
  Select arrows jump eight tracks
  or five scenes, Shift+Bank holds the parameter bank, and Shift gives the pad overview, global
  quantisation, the eight device banks and a return to 1.1.1; the Detail View and Clip/Device
  View LEDs follow the window.

### M5 Audio (done)
- Audio files (WAV, AIFF, FLAC, MP3, Ogg Vorbis) are decoded in parallel when a set opens.
- Audio clips play with clip gain, transpose, loops and, on the arrangement, fades (launched
  clips: [#104](https://github.com/suhina-daw/suhina-daw/issues/104)); on warped clips transpose
  changes the pitch only.
- Warped clips are **time-stretched in real time** along their warp markers and keep their
  pitch, with our pure-Rust port of Signalsmith Stretch
  ([ADR 0003](docs/decisions/0003-time-stretching.md)). An 80 s set with 58 warped clips opens
  in 0.4 s. Transients stay within 2 ms of the warp markers, so stretched drum loops do not flam
  against unstretched ones.
- Arrangement clips are stretched 0.5 s ahead on a worker thread; the audio thread only copies
  their frames (3 % of one core on the same set, 99 % of blocks within 1.3 ms of their 10.7 ms).
- Each warp mode has its own sound. In High quality, the clip's
  [Formants](docs/spec/clip-panel.md#warp-mode-settings) control sets how much of a voice's
  vowel character to keep when changing its pitch.

- Reverse an audio clip from its menu in the Arrangement or the clip panel's Reverse switch, and
  again to play it forwards.

### M6 Plug-ins (in progress)
- CLAP and VST3 plug-ins run in `suhina-plugin-host` processes, never in Suhina's: by
  default one process per plug-in file, or per vendor, or one per instance
  (`plugin.setHosting`); a crash or hang costs that plug-in's sound, not the project
  ([ADR 0006](docs/decisions/0006-plug-in-hosting.md)). The host runs on Linux, Windows and
  macOS (there editors open in a window of their own).
- An opened Live Set's plug-ins play in the app: each is found among the installed ones (a VST3
  version for a VST2 plug-in too) and started with the settings the project saved; instruments
  play their track's notes, effects process their track. Missing ones are named in the status
  bar and keep their settings untouched.
- While an opened project's plug-ins start, a dialog shows how many are ready and which are
  still loading or could not start; it can be sent to the background, and the project plays
  meanwhile. A scan finds plug-ins that were missing without opening the project again.
- Tracks are lined up for the latency of their devices and plug-ins.
- A plug-in that changes its latency while it plays (a lookahead set in its editor) is
  followed: Suhina hears of it, restarts the plug-in's processing as its format asks, and lines
  the tracks up again.
- The device panel shows each plug-in's state (loading, running, missing, crashed) with Open
  editor, Close editor or Restart; the same commands work from the CLI and MCP. P opens or
  closes the shown track's plug-in's editor (the device the chain panel selects, else the
  track's first running one; mappable, Settings › Keys). Editors float
  above Suhina's window, owned by it (Windows, X11), and respond at once; on macOS they
  float in a plain window of the host's own, since a view of another process's cannot attach
  to Suhina's window (ADR 0006). A setting (Plug-ins › Editors › Device view) shows them
  inside the device panel instead, as part of the chain, on Windows and X11; on macOS the
  setting falls back to the window. On Linux the window is an X11 one whenever an X server (or XWayland) is there,
  so this works on Wayland desktops too.
- Renders (`suhina-cli render`, MCP `project_render`) run the same plug-ins.
- MCP `project_render` from an open project starts its plug-ins with the state the running ones
  have now, so a change made in a plug-in's editor is in the render as it is heard.
- The plug-ins of different tracks run at the same time (one block out to every host, then
  every answer collected), the engine renders ahead of the audio device in blocks of its own,
  and host audio threads run at real-time priority: a project with 25 plug-ins plays without a
  late block. The device panel says when a plug-in does fall behind ("N% of blocks late"; a
  block a busy host refuses counts once, and a restarted plug-in reads as running at once).
- Plug-in parameters are automated from the engine: `device.pluginParams` lists a running
  plug-in's parameters, `device.setParam` sets one (heard from the next block, saved with the
  project) and `device.setAutomation` draws a lane of beats and values over the arrangement,
  which playback and renders follow to the frame (a value every 64 frames while it moves)
  ([#109](https://github.com/suhina-daw/suhina-daw/issues/109)). Their lanes are set by command;
  the Arrangement's lanes show built-in and `.sd` parameters only so far.
- The render thread and the plug-in hosts' audio threads get real-time scheduling on Linux
  without setup: `SCHED_FIFO` where the user has real-time rights, otherwise through rtkit, the
  desktop's own service for it; on Windows they join MMCSS "Pro Audio". Where the system refuses,
  Suhina plays on and says once that the sound may drop out under load.
- Plug-ins next to each other in a chain that run in the same host process (by default every
  instance of one plug-in file) share one round trip a block: the host runs them one after
  another and answers once, which at small buffers takes about a third of the time of a round
  trip each, with the same sound
  ([#108](https://github.com/suhina-daw/suhina-daw/issues/108)).
- Each track's chain goes on to its next plug-in as soon as its own plug-in answers, while the
  other tracks' plug-ins are still working, so heavy plug-ins on different tracks cost a block
  about one heavy plug-in, and a slow or hung plug-in holds up only its own track
  ([#151](https://github.com/suhina-daw/suhina-daw/issues/151)).
- Still to do: checking an imported Live Set
  with real plug-ins ([#112](https://github.com/suhina-daw/suhina-daw/issues/112)), and the
  Wayland editors — VST2 hosting decided in
  [ADR 0022](docs/decisions/0022-vst2-interface-description.md) (VeSTige, pinned; the
  2026-10-31 amendment allows shipping) and built in: the interface layer, the mock and the
  probe, the host that runs a VST2 plug-in on the same boundary as the other formats, the
  scan of the VST folders and added folders, a project's VST2 plug-in that has no VST3 or
  CLAP copy running through it with its saved bank, and its editor in a window of its own or
  embedded where the platform allows (Windows, X11)
  ([#1066](https://github.com/suhina-daw/suhina-daw/issues/1066),
  [spec](docs/spec/plugin-vst2.md)).

- A hosted plug-in's parameters (CLAP, VST3, VST2) are automated from lanes in the Arrangement
  view: the lane's parameter list shows each plug-in on the track under its name, with its own
  groups and the same search as a built-in device; a lane shows the plug-in's own text for its
  values, a move in the plug-in's editor turns the lane off, and the editor follows the lane
  playing and stopped. A lane whose plug-in is missing keeps its points.
- A track's top automation lane shows the parameter being worked on: a control moved by hand (a
  track's volume, pan or mute, a device's knob, a knob in a plug-in's own editor) shows there,
  ready to draw on, and its + mounts it as a lane of its own. Mounted lanes are reordered, picked,
  grouped (each plug-in's lanes in a group of their own, a setting) and deleted, with undo, and
  their layout is saved with the project.
- A time range painted over several automation lanes, or over a track where no clip plays, is
  copied, duplicated and deleted with its automation on every lane.

- Plug-ins are **marked as owned** (`plugin.setOwned`, `suhina-cli plugins own`): a mark of the
  product, every format of it, for the user's own among a vendor's bundle that installs them all;
  the plug-in manager lists the owned ones first on request, and **Turn off the rest** of a vendor
  switches off its unmarked ones ([spec](https://github.com/suhina-daw/suhina-daw/blob/main/docs/spec/plugin-manager.md)).

- With render threads on (Settings › Audio › Advanced › Render threads), chains with plug-ins run
  on the render workers too: each worker waits for the plug-ins of the chains it holds together,
  so their round trips overlap, every live plug-in keeps its one-block deadline, and an offline
  render is the same on any number of threads, bit for bit. The branches of a device group send
  their plug-ins the block at the same time, so a group takes as long as its slowest branch.
- Each plug-in's own processing time comes back with its block's answer: the device panel's late
  line shows it ("49% of blocks late · plug-in up to 31 ms"), the trace's `audio:` line gives the
  longest plug-in time beside the longest round trip, and `device.plugin` gives
  `longest_process_us` and `average_process_us`, so a slow plug-in and a host that woke late can
  be told apart.

- Device automation follows the audio reaching each native or hosted device, including upstream
  latency in nested branches, buses, returns and Main. Loop and seek boundaries keep their sample
  offsets; manual controls still respond from the next block.

- Delay compensation keeps transport and device automation history for the full two-second
  horizon, including one-frame processing blocks. Paths beyond that limit report an error
  instead of silently losing alignment, including nested groups, buses, returns and Main.

- **Freeze a track:** **Freeze** in a track's right-click menu renders its clips and devices into a
  file once and plays that file, so its plug-ins are unloaded and cost no CPU. Fader, pan, mute,
  solo and sends stay live; its clips and devices are locked until **Unfreeze**, which brings the
  plug-ins back with their states. The project records only that the track is frozen: the files
  are kept in the settings folder, within a limit (Settings › Projects and backups › Space for
  frozen tracks), and rendered again when one is missing. Exports play them too (`track.freeze`,
  `track.unfreeze`; `docs/spec/track-freeze.md`).

- **Audio Units** on macOS load, play and render out of process: AUv2 through its AudioToolbox
  properties and Cocoa view, AUv3 through `AUAudioUnit`'s asynchronous instantiation, render
  block, parameter tree and view controller. Both keep their state, open their editors in
  resizable windows, report parameter moves made in them, follow transport, tempo, beat, bar and
  loop, hear notes and controllers as instruments or music effects, take a sidechain key on
  their auxiliary input buses and restart when their latency changes; scans find them through
  the system registry, list the processors each is built for, show where its bundle is
  installed, and Settings › Plug-ins lists and switches the AU component folders.

- **Faust devices:** drop a `.dsp` file on a track, choose **File › Add Faust device…** (Ctrl+Shift+F),
  a track's or clip's right-click menu, or add one with `device.addFaust`; the sandboxed host compiles it with faust-rs. An effect exposes its
  interface's parameters, and one that declares `role "instrument"` plays the track's notes with
  polyphonic voices, their velocity, and per-note pitch, pressure and timbre from an MPE
  controller. Its declared name, author, version, license, copyright and description are shown in
  the source editor, and its name names the device. The release ships the licensed subset of the Faust
  libraries, so `import("stdfaust.lib")`, `all.lib` and `sf.lib` work without a Faust install; its
  menu opens the `.dsp` in a highlighted source editor that reloads it, and **Collect and save**
  copies the source (not files it imports locally) into the project's folder.

- **Mono and stereo plug-ins** appear as `(Mono)` and `(Stereo)` when two builds of the same
  product share a name. Adding by name prefers stereo. If both VST2 builds open the same
  `.fxp` or `.fxb`, Suhina prefers stereo unless you choose another opener in the plug-in manager.
  A project remembers which VST2 build you chose even when the two share an id.
  Scan again to pick up the input counts of VST2
  effects already in the catalog (#1816).

- When a VST3 plug-in restarts, a value Suhina set earlier can no longer replace the
  latest setting for the same control.

### M8 UI (in progress)
- `suhina` opens a Live Set (as an argument, or dropped on the window) or `--demo`, plays it
  stopped on the output chosen in Settings › Audio and shows the **Launcher view**: tracks as
  columns, return tracks beside the scene column, clip slots with their state (stopped, queued,
  playing with progress), scene launch, stop buttons, and a mixer strip with pan, volume and
  track on/off
  ([ADR 0009](docs/decisions/0009-ui-toolkit-and-look.md), [spec](docs/spec/ui-session-view.md)).
- A **splash** while Suhina starts: a 300 × 200 px panel centred in the window with the logo and
  the version, shown while the browser's library, the sample map and the project asked for start,
  then fading into the ready window ([components](docs/design/components.md#splash)).
- **At start** (Settings › Projects and backups): with no project given, Suhina opens the start panel,
  a new blank project, a new one from a chosen template, or the project opened last
  ([ADR 0010](docs/decisions/0010-project-files.md)).
- A **start panel** while no project is open: New, a template or Open, the recent projects with
  when each was saved and a search field, and the audio output with a button to its settings
  ([components](docs/design/components.md#start-panel)).
- **Browse…** beside every path field (the projects and templates folders, the start template,
  Save as, Open, + Add folder) picks the path in the system's own file or folder dialog.
- With **no project open**, the browser works as with one: browsing, searching, the sample map
  and previews, which then play through an output of their own
  ([ADR 0011](docs/decisions/0011-preview-and-added-audio.md)).
- The **Arrangement view** (Tab switches): bar ruler, one lane per track with its clips and their
  notes (loops repeated), the playhead, track headers on the right that show volume and pan once
  a lane is tall enough (drag its lower edge), return and main rows along the bottom. Clips move
  by dragging (`clip.move`), snapped to the grid (Ctrl and the wheel zoom).
- A track's pan and volume (the mixer strip in the Launcher view, the track headers in the
  Arrangement view) are heard while they are dragged, and one drag is one undo step
  (`track.setPan`, `track.setVolume` with `continue`;
  [#313](https://github.com/suhina-daw/suhina-daw/issues/313)).
- A click on the ruler sets where playback starts (`transport.setPosition`, on the clip grid,
  Alt for free), shown as a marker; while playing, playback jumps there. Stop returns to the
  marker, or stays where it stopped (Settings › Arrangement › Time and play › Stop); a second Stop goes to the
  beginning ([spec](docs/spec/arrangement-editing.md)).
- **Play from the selected clip:** Shift+Space plays from the start of the clip selected in the
  Arrangement view, and the setting Settings › Arrangement › Time and play › Play from (**Marker** or **Selected
  clip**) makes Play and Space do the same; the marker moves to the clip's start, so Stop returns
  there (`transport.play {from: "clip", track, index}`, `play <track> <i>` in
  `suhina-cli play --launcher`; [spec](docs/spec/arrangement-editing.md) › Play position).
- The grid value in the control bar (`1 bar`, `1/16`, `1/8T` … `none`) is also the Arrangement
  view's grid: lines at every step, coarser as the view zooms out, and moved clips, dropped files,
  fade handles and ruler clicks snap to them (Alt held, or `none`: off the grid); each project tab
  keeps its own value ([spec](docs/spec/arrangement-editing.md#the-grid)).
- Clips move between tracks by dragging them up or down (`clip.move` with `to_track`); a MIDI
  clip then plays through the new track's instrument and effects.
- **Markers** on the arrangement's timeline, in a row under the ruler: M adds one at the
  playhead, a right-click on the ruler or the row adds one there; a click jumps to it, a drag
  moves it, its menu renames or deletes it (`marker.add`, `marker.move`, `marker.rename`,
  `marker.delete`, `marker.jump`, `project.markers`). Saved in the project file, and a Live Set's
  locators import as markers ([spec](docs/spec/arrangement-editing.md#markers)).
- **Loop region** in the arrangement: drag in the loop brace row under the ruler to draw it, drag
  its ends or its middle to change it, click it or press Ctrl+L to turn looping on or off. While
  on, playback repeats the span, wrapping on the exact sample (`transport.setLoop`,
  `transport.setLoopEnabled`). Saved in the project file, and a Live Set's loop imports
  ([spec](docs/spec/arrangement-editing.md#loop-region)).
- **New, open and save:** Ctrl+T shows a dialog to make a new blank project, one from a template
  (the templates folder is a setting) or open one (a typed path or the recent ones); Ctrl+S saves
  as `.suhina` (asking for a name and folder the first time), Ctrl+Shift+S saves as, and File ›
  Save as template writes a copy to the templates folder. The tab and window title mark unsaved
  changes with a dot, and closing a project, opening another in its place or quitting with
  unsaved changes asks whether to save them.
- **MCP export permissions:** Settings › Agents and updates lists allowed write folders, including the
  optional project-folder grant. The person adds or revokes folders; agents cannot grant
  themselves permission. Attached exports prepare across frames and render off the window
  thread, including exports in batches.
- **Export:** File › Export… renders the mix to an audio file the user chose — wav (32-bit
  float, 24 or 16 with dither), flac, ogg or mp3 (through the vendored LAME 3.100 encoder,
  at 128/192/256/320 kbps or VBR V0/V2), at a chosen sample rate, with normalise to
  −0.3 dBFS and an overwrite question ([spec](docs/spec/export.md)). The same `project.export`
  command serves the MCP server and scripts, and adds a range and tail, and a source (one node
  of the track tree), which the command line reaches with `suhina-cli render --source` too. One
  export runs at a time — a second is refused — while its dialog shows a progress bar, with
  Cancel (stopping the render or encode without leaving a partial file) and Continue in
  background (closing the dialog while the export keeps going, and reopening it shows the
  progress again). The export reads the running plug-ins' state as it is heard, without changing
  anything in the project.
- A change made only in a plug-in's editor counts as an unsaved change: the dot appears within
  about a minute, and closing or quitting asks whether to save it.
- The **browser** (Ctrl+B shows and hides it, left or right of the view): search (Ctrl+F),
  category filters (All, Samples, MIDI, Instruments, Effects, Presets, Plug-ins), a sidebar of
  Pinned, Recent (by kind), the Tags and the folders the user added (a path, or a folder dropped on the
  window), a tree with type icons, lengths and color tags, a preview strip with the waveform,
  length, tempo and key, and a footer with the tags as filters. Samples and MIDI files preview
  through the engine (auto-play, or the play button; MIDI through the selected track's
  instrument), whether the project plays or not. Dragging samples and MIDI files onto a lane,
  a slot or the empty space after the tracks places them (`clip.addFiles`; one track, or one
  each with Ctrl; a sample with a known tempo is warped; a Stems file `.stem.mp4` becomes a group
  of its stems and its muted master, with its mastering compressor and limiter on the group),
  devices, DX7 presets and plug-ins onto
  a track or the empty space add them (`device.add`, `track.add`); Enter or a double-click adds
  to the selected track. The folders are indexed on disk and watched for changes
  ([spec](docs/spec/browser.md), [ADR 0011](docs/decisions/0011-preview-and-added-audio.md),
  [ADR 0012](docs/decisions/0012-file-library.md)).
- The browser's **tag editor** (the footer's Edit tags button): every tag in a list — its
  color, its name (typed to rename), how many items carry it and Remove (asking first), and a
  row that adds one; a click on a row filters by it, as the footer's dots do.
- Samples, Stems files and MIDI files dragged from the system's file manager land like a drag
  from the browser: on the slot, lane or empty space under the pointer, outlined while they hover
  (`clip.addFiles`). Where the system reports no pointer position during the drag, they go where
  Enter puts them ([spec](docs/spec/browser.md#files-from-the-system)).
- The browser's **Plug-ins category** lists the plug-in instruments or the plug-in effects (a
  switch kept with the library) as one list of name and format, sorted by clicking a heading;
  the name always shows, the format column drops when the browser is narrow. The other
  categories keep the plug-ins under their vendors, and pins and tags work on plug-in rows like
  on files ([spec](docs/spec/plugin-browsing.md)).
- The browser's **Sample map** is a button of its own in the category row; a place stays chosen
  on a second click and its × lets go of it, and a recent group's place brings its category
  ([spec](docs/spec/browser.md)).
- The **plug-in manager** (Settings › Plug-ins › Manage plug-ins): every plug-in found and every
  file that gave none in one table (on, name, vendor, type, format, version, status, file),
  sorted by any column and searched, its columns resized (kept between starts, a double-click
  fits one), hidden and scrolled sideways, a cut cell's full text on hover; a library sidebar
  (all, plug-ins, enabled, disabled, owned, needs attention) with type, format and vendor
  filters; the folders scans look in under **Scan locations**; a panel for the plug-in picked,
  or one switch for several; a plug-in switched off is not offered and does not load, and a
  failed file is read again with its **Scan again** or from its right-click menu, which also
  shows it in the file manager ([spec](docs/spec/plugin-manager.md)).
- Plug-in **folders per format**: each added folder for CLAP, VST3 or both, any folder switched
  off without removing it (`plugin.setFolderEnabled`); VST2 folders are ready for when VST2
  plug-ins are hosted.
- Plug-in **scans try failures again**: a file that failed is read once more, one at a time, in
  the same scan, and later scans try it again (one that hung at most once a day); a file that
  holds no plug-ins, or is built only for another processor (read from its header without
  loading it, such as an Intel-only plug-in on an Apple silicon Mac), is settled and listed
  apart.
- **Missing files**: a project whose audio files cannot be found says so in a bar when it opens
  (Find…, Later; View › Missing files). The panel lists them in a table with the clips and
  samplers that use them (inside device groups too), finds them by name in the browser's folders
  and the project's folder at once, or in a folder chosen, typed or dropped on it (walked in the
  background), best match first. A file located by hand (Locate…, dropped on its row, or its path
  pasted) finds the others beside it and where its folder moved to; Copy file name hands the name
  to a file search tool. Apply relinks them in one undo step ([spec](docs/spec/missing-files.md)).
- The **sample map** (the browser's Sample map button, large in the main area, or in a window of its own for a second screen, Ctrl+Alt+M, which keeps its place): the samples
  of the browser's place laid out by how they sound, colored by kind (kick, snare, clap, hats,
  toms, cymbals, percussion, bass, tonal, vocal, effect), as a free cloud or snapped to a grid that follows the view's shape (`soundmap.layout`
  takes `aspect`), with the kinds' names over their regions and a
  legend that filters. Pointing at a sample previews it; click, Ctrl+click, Shift+drag and the
  arrow keys select; a drag places it like a drag from the list; right-click › Show similar rings
  and lists the 16 that sound most alike, and with it on, Up and Down step through that list.
  It stays readable with up to 200 000 samples: a density view when points crowd, and labels per
  cluster that never overlap. Samples are analysed in the background once and kept
  ([spec](docs/spec/sample-map.md), [ADR 0013](docs/decisions/0013-sample-map-analysis.md)).
- The sample map **recognises kinds by sound**: features read from the sample's onset, with
  its attack apart from its body, energy in five bands and the fall of a kick's pitch; a
  classifier learned from the library's own named samples gives each sample its kind before the
  layout, and the layout keeps each kind in regions of its own, so a tambourine in a folder of
  kicks lands among the percussion. Right-click a point › **Kind ▸** sets a kind by hand
  (`soundmap.setKind`); it wins over the name and the sound and is kept
  ([spec](docs/spec/sample-map.md) › Kinds and colors, #325).
- A menu bar and a **Settings** dialog over the window (Options › Settings, Ctrl+,; Escape closes
  it) with its pages listed down the
  left: General, Audio, MIDI, Plug-ins, Arrangement, Launcher and mixer, Clip editor, Transport,
  Detail area, Browser, Appearance and Shortcuts; saved in `settings.txt`.
- Every Settings page scrolls (wheel, scroll bar, a control given the focus) at any window size,
  groups its settings under headings by what the user is doing, and a **Search settings** field
  shows the settings that match from every page ([spec](docs/spec/ui-settings.md)).
- **Help › About Suhina** says which build this is: the version (a nightly's names its night and
  commit), the platform and the licence, and copies one line naming the build for a bug report
  ([spec](docs/spec/about.md)).
- The whole window zooms from 50 % to 200 % (Ctrl and + or -, Cmd on macOS; Ctrl and 0 for
  100 %; View › Zoom in and Settings › Appearance › Zoom), and the zoom is kept for the next run
  ([spec](docs/spec/window-zoom.md)).
- **Themes**: every color comes from the theme in use, a folder with a `theme.css` in the
  `themes` folder (`theme { name: …; } :root { --accent: #A6A3FF; … }`), which Suhina never
  rewrites; themes from earlier versions are converted once, keeping the originals; track and clip colors are the
  project's own, which a theme draws from their `color` attribute but never chooses. Among those that come with Suhina are Suhina
  Studio and Suhina Light, High Contrast, Nord, Catppuccin Mocha and Latte). Settings › Appearance › Theme picks one, changes its colors, renames, duplicates, reads
  the files again, backs every theme up into a zip and exports a template zip with a README an AI
  agent can make a theme from; a theme file or backup dropped on the window is added, and a file
  saved in an editor shows within a second.
- Short animations (hover fades, a pulsing queued clip, values easing after an undo, the view
  switch), which Settings turns off.
- The control bar has tempo, launch quantisation, play, stop, the position, the CPU load
  (how much of the time the audio engine spends rendering, from the engine's monitor; hidden
  while no engine plays) and the program's RAM in megabytes or gigabytes (its resident
  memory, measured once a second, with every plug-in host process's own added, which each
  reports to the engine once a second); Space plays and stops, Ctrl+Z and Ctrl+Shift+Z undo and
  redo. Every click is a command, the same the CLI and MCP run.
- Level meters for every track, group and return and the main output, in the Launcher mixer and
  the Arrangement headers: peak and RMS per side on the volume's dB scale, a held peak line and a
  clip light a click turns off; `mixer.levels` reads them and `mixer.resetClip` resets them over
  the CLI and MCP ([spec](docs/spec/level-meters.md),
  [#397](https://github.com/suhina-daw/suhina-daw/issues/397)).
- Solo buttons in the Launcher mixer and the Arrangement headers (`track.setSolo`): exclusive by
  default, Ctrl adds; the engine hears soloed tracks, their groups and the return tracks.
- Send knobs in the Launcher mixer strip, one per return in the strip's sends row: drag for the level,
  double-click for off, right-click for before or after the fader.
- **A channel strip per track in the Launcher view** ([#491](https://github.com/suhina-daw/suhina-daw/issues/491)):
  the mixer under the slots is resized from its top edge (46 px up to just under the last
  scene's stop row, 166 px by default, kept in Settings), and each strip shows more as it grows:
  a compact volume at the least height, then a volume fader with the meter beside it and its dB
  value, pan, the sends, the track's name, and a list of its devices and plug-ins (a click shows
  them in the detail area). The fader is one undo step per drag, a double-click sets 0 dB
  ([spec](docs/spec/ui-session-view.md)).
- **The detail area across the full width** ([#492](https://github.com/suhina-daw/suhina-daw/issues/492)):
  Settings › Interface › Detail area › Layout puts it beside the browser (as before) or under the
  browser too, spanning the whole window.
- **File › Open recent** ([#314](https://github.com/suhina-daw/suhina-daw/issues/314)): the
  recent projects, newest first, each opened as File › Open… opens a file (by the When opening a
  project setting); a project that is gone says so in the status bar.
- **Double-click makes a clip** ([#493](https://github.com/suhina-daw/suhina-daw/issues/493)):
  a setting in Settings › Interface, On by default; Off, a double-click on an empty slot or lane
  spot no longer makes an empty clip of the track's kind.
- Mixer commands take a list of tracks, so a selection moves together: `track.adjustVolume` and
  `track.adjustPan` move each track by the same amount, keeping what is between them, and
  `track.setMute`/`track.setSolo` take the whole list as one undo step. Dragging one header's
  volume or pan moves every selected track with it, the wheel over a value changes it (1 dB a
  tick) instead of scrolling, and Settings › Launcher and mixer › Mixer controls draws the
  volume and pan as fields or as knobs ([spec](docs/spec/arrangement-editing.md#volume-pan-mute-and-solo)).
- A cue output for headphones: Settings › Audio › Cue puts browser previews and the tracks whose
  **C** button is on (`track.setCue`) on another output pair of the same device (outputs 3/4 and
  up, `output.setCuePair`) at their own volume (`output.setCueVolume`), while the main outputs
  stay as they are; `suhina-cli render --cue` writes the cue beside the mix
  ([spec](docs/spec/cue-output.md)).
- A track header 70 px or taller shows where the track plays: the main output or a group
  (`track.setOutput`, loops refused).
- The Launcher view's channel strip shows where each track plays ("→ Main" or a group) once the
  mixer is 192 px or taller, and its dropdown routes the track (`track.setOutput`, one undo step).
- A clip dropped over others replaces what it covers (shortens, splits or removes them), or
  stacks with them when Allow sample / MIDI stacking is on; stacked clips share the lane in
  sub-rows ([spec](docs/spec/arrangement-editing.md)).
- A plug-in scan notes which VST3 plug-ins support ARA (`plugin.list` shows `ara`), and such a
  plug-in is never given a host process of its own, since its document and every instance
  editing it share one ([ADR 0033](docs/decisions/0033-ara-hosting.md)).
- A plug-in that edits clips (ARA, such as a pitch editor) on an audio track is loaded with the
  track's arrangement audio clips: its editor shows them and it plays its edited version of them
  in time with the song. Its edits are saved with the project, and it follows the clips as they
  are moved, trimmed, added or deleted while it plays, without loading again; an undo brings a
  deleted clip back with its edits. Warped and looped
  clips and the overlap guard come later ([ADR 0033](docs/decisions/0033-ara-hosting.md)).
- Selecting an audio clip on such a track shows the plug-in's editor in the detail area, where a
  MIDI clip has its piano roll, with that clip shown in it; the clip's menu (**Open in** the
  plug-in) and Alt+M open it, adding the installed one (Melodyne first) to the track when it has
  none. The plug-in goes first in its track's chain
  ([clip editor](docs/spec/ui-clip-editor.md) › Where it opens).
- `arrangement.audioOverlaps` lists the audio clips that sound together on one track because their
  spans overlap, clips that only touch left out, for agents and the CLI; the first step towards ARA
  ([ADR 0033](docs/decisions/0033-ara-hosting.md)).
- Arrangement clips split and consolidate: Ctrl+E cuts the selected clip at the playhead and
  a clip's right-click menu has Split here (`clip.split`, the second part playing on from where
  the clip was); Ctrl+J or Consolidate turns a range of one track into one clip, MIDI by joining
  the notes, audio by rendering the clips without devices to a WAV file next to the project
  (`clip.consolidate`, [spec](docs/spec/arrangement-editing.md#splitting)).
- Tracks: click a header to select it (Ctrl adds), Ctrl+G groups the selection, drag a header
  to move the track (a group moves with its tracks); right-click a header or a Launcher column for
  name, color, group, ungroup and delete. Clips: right-click or Delete and Ctrl+D.
- Track colors show at a glance: an Arrangement header has a band of the track's color down
  its edge, a Launcher column's header and its channel strip's name are filled with it, and the
  strip has a band down its left edge. A click on a band opens the color palette (the theme's eight
  track colors, the same swatches as the track's menu and a color tag's menu); a swatch sets the
  color in one undo step (`track.setColor`, [spec](docs/spec/ui-session-view.md#track-color)).
- Groups inside groups, up to 16 levels ([#209](https://github.com/suhina-daw/suhina-daw/issues/209)):
  the sound goes through every group's volume, mute and devices to the output, solo follows the
  nesting, and the fold triangle on a group's header hides its tracks in both views. Drag a header
  into a group, or use Move into group / Move out of group in its menu (`track.setGroup`); nested
  groups are saved and read from Live Sets ([spec](docs/spec/arrangement-editing.md#groups-inside-groups)).
- A double-click on an empty Launcher slot or an empty spot of an Arrangement lane makes an empty
  clip of the track's kind — MIDI on a notes track, an audio clip with no file yet on an audio
  track — a bar long and on the grid (`clip.create`, also over MCP); in the Arrangement it is
  selected ([spec](docs/spec/arrangement-editing.md#making-an-empty-clip)).
- Clips: Ctrl-click adds one to the selection and Shift-click takes the run up to one, Ctrl+A
  selects the lot, and Ctrl+C, Ctrl+X, Ctrl+D, Delete and 0 (clip mute) act on the whole
  selection as one undo step ([spec](docs/spec/arrangement-editing.md#selecting-clips)). Header
  clicks take a run of tracks the same way.
- A group's triangle folds its tracks away into one lane, which stands in for the track being
  worked on (its clips, waveform and color), or the first track inside it; a Stems file's group
  arrives folded ([spec](docs/spec/arrangement-editing.md#folded-groups)).
- Waveforms in clips, the browser's preview and the sample map's tooltips are drawn by one
  renderer ([spec](docs/spec/waveforms.md)): peaks at three resolutions with RMS, computed once
  when a file is decoded; a filled, smoothed shape with a brighter RMS band; left and right
  lanes in tall clips; the samples with dots when zoomed in past one sample per pixel; a linear
  or dB scale (Settings › Appearance › Waveforms).
- Audio clips show their gain, which a drag changes (`clip.setGain`); the waveform follows it
  while it is dragged.
- Audio clips on the arrangement fade in and out: handles at a clip's top corners set the fades
  on the grid (Alt for free, double-click removes), a right-click on a handle picks the shape
  (linear, equal power, fast, slow, S-curve) and a round handle on the fade bends its curve, the
  fades are drawn over the waveform, and
  the engine plays them sample-accurately in renders and playback (`clip.setFades`,
  [spec](docs/spec/arrangement-editing.md#fades)).
- Launched audio clips play their own fades: the fade-in once from the launch, the fade-out at
  the end marker of a clip without a loop (`clip.setFades` with `scene`,
  [spec](docs/spec/clip-launching.md#suhina-decisions)).
- Several projects in **tabs** (ADR 0007): a tab row once two are open, Ctrl+Tab between them,
  only the active one plays; opening one while another is open asks (new tab or replace, with
  Remember and a setting). A project file dragged over the window darkens it.
- Settings › Audio: the driver (WASAPI, or ASIO in a build with the `asio` feature), the output
  device, sample rate and buffer size as dropdowns of what the driver allows, WASAPI exclusive
  mode (off by default), and what plays now with its measured latency and underruns. A change
  reopens the output with the transport where it was and the plug-ins running; the engine
  renders in blocks of the buffer size, so the plug-ins' deadline follows it. A device that is
  gone at start plays the default output, with a notice. Still to do: the ASIO driver's control
  panel ([#176](https://github.com/suhina-daw/suhina-daw/issues/176)).
- A new audio output is inaudible apart from the moment it takes to open: the play start marker
  stays, launched clips play on from where they were, waiting launches wait again, and the
  launch quantisation and a scene's tempo carry over
  ([#178](https://github.com/suhina-daw/suhina-daw/issues/178)).
- When the chosen audio device is unplugged or missing at start, the default output plays in its
  place (Settings › Audio › Now says "until … is back"); Suhina looks every few seconds and moves
  back to the chosen device when it is connected again, with a notice
  ([#177](https://github.com/suhina-daw/suhina-daw/issues/177)).
- **MIDI controllers** play the armed tracks' instruments, built in or plug-ins, with the
  transport running or stopped, and with the sustain pedal
  ([ADR 0017](docs/decisions/0017-inputs-and-latency.md)): an arm button in the Launcher mixer
  and the Arrangement headers (`track.setArm`; a click arms one track, Ctrl adds), every MIDI
  input port opened and Settings › MIDI to turn one off (`midi.inputs`,
  `midi.setInput`); a controller plugged in later is found within seconds. The latency follows
  the buffer size.
- **Auto-arm the selected track:** with Settings › MIDI › Auto-arm on, selecting a track arms
  it (a MIDI or an audio track, also by clicking one of its clip slots) and lets go of the one it
  armed before, so a MIDI controller or the audio input plays into the track in view; tracks
  armed by hand stay armed, returns and groups are skipped, and the arm stays put while a take
  records ([#834](https://github.com/suhina-daw/suhina-daw/issues/834), ADR 0017).
- **Audio input and monitoring:** choose an input device in Settings › Audio (off by default);
  each audio track hears one channel or a stereo pair of it, monitored while armed (Auto),
  always (In) or never (Off), through its devices and mix (`track.setAudioInput`); arm many
  tracks at once to hear a band on separate tracks; the source and the monitor sit on the
  track's strip — Audio From and the three buttons — where the picker is visible without a
  menu ([#267](https://github.com/suhina-daw/suhina-daw/issues/267), ADR 0017). Settings › Audio ›
  Default track input gives new audio tracks, and armed ones that hear nothing, a channel or a
  pair of the input device; each audio device keeps its own with its Input, so choosing another
  sound card brings both back (`audio.setTrackInput`,
  [#1191](https://github.com/suhina-daw/suhina-daw/issues/1191)).
- **A MIDI input per track:** each track hears every MIDI port, one port, or none, and every
  channel or one, so a keyboard and a pad controller (or two players) each play their own armed
  track; set from the track's menu or the Arrangement header (`track.setMidiInput`), saved with
  the project ([#278](https://github.com/suhina-daw/suhina-daw/issues/278), ADR 0017).
- **Lower latency for live playing:** while a track is armed the engine keeps one block queued
  ahead of the device instead of two, and Settings › Audio and `audio.info` say how long a key
  takes to be heard (`live_latency_ms`); at 128 frames, at most about 5 ms plus the device
  ([#265](https://github.com/suhina-daw/suhina-daw/issues/265), ADR 0017).
- **Notes keep their timing:** a note from a MIDI controller is played a fixed delay after the
  time the driver stamped it with, at the frame where that falls, instead of on the next block's
  first frame, so fast playing no longer jitters by up to a block
  ([#269](https://github.com/suhina-daw/suhina-daw/issues/269), ADR 0017).
- **Take lanes and comping:** recording into the arrangement draws the take as it grows, with
  its notes or waveform, and keeps every pass over the same beats (the loop wrapping, a click back
  on the ruler) as a take lane under the track, the latest on the track and playing; a click on a
  take's clip, or a drag across part of a take, copies it onto the track (`take.comp`), and takes
  can be deleted (`take.delete`) or folded away
  ([#909](https://github.com/suhina-daw/suhina-daw/issues/909)).
- **Copying samples out:** Copy to folder… in a sample's menu in the browser or the sample map
  copies it, or every selected one, into a folder (`library.copyTo`, numbered names, nothing
  overwritten), and samples dragged out of Suhina onto the file manager or the desktop are copied
  there on Windows and macOS ([#865](https://github.com/suhina-daw/suhina-daw/issues/865)).
- **Sample map labels:** a Labels control (Off, 50, 75, 100 %) beside Size scales or hides the
  cluster names, kept as a setting ([#864](https://github.com/suhina-daw/suhina-daw/issues/864)).
- **Recording:** an armed track records into an empty clip slot from the next launch boundary
  (the slot's record button, `clip.record`; a second click ends the take on the next boundary
  and plays it, looped) or into the arrangement (the control bar's record button,
  `transport.record`), with a count-in of 1, 2 or 4 bars (`transport.setCountIn`). Tracks that
  play notes record what their MIDI controllers play; tracks with an audio input record it to a
  WAV file in `Recorded/` next to the project, written off the audio thread. Takes are lined up
  with what was heard (the key-to-sound and input latency taken off), and each take is one undo
  step ([#266](https://github.com/suhina-daw/suhina-daw/issues/266),
  [#268](https://github.com/suhina-daw/suhina-daw/issues/268),
  [spec](docs/spec/recording.md)).
- A buffer size is never asked of a driver that did not declare it: the dropdown lists the sizes
  the device's own range allows, a range holding none of the engine's sizes (or no range at all)
  leaves the driver its own buffer size and the notice says which size plays, and on WASAPI shared
  mode the row is *Engine block* — Windows sets the device's buffer there, so the number is
  Suhina's render block and the note names the period Windows gives the device, in milliseconds.
  A device is not given up over a size its driver refuses: the same output is tried without one
  before anything falls back.
- Settings › Plug-ins: the folders scanned (add with a format, remove, switch off), Scan and
  Rescan all in the background, and the plug-in manager.
- Every key is the user's to change: Settings › Keys and `keymap.json` bind any command
  that needs no parameters, the actions on the selection (copy, cut, paste, duplicate, delete,
  group) and the window's own ([shortcuts](docs/shortcuts.md)).
- A first **piano roll** ([#200](https://github.com/suhina-daw/suhina-daw/issues/200),
  [spec](docs/spec/ui-clip-editor.md)): selecting a MIDI clip in the Arrangement view shows its
  notes in the detail area beside its properties, with a keyboard, a grid with its own grid value,
  and a velocity lane. A double-click draws or deletes a note; a click,
  Shift+click or a rectangle selects; dragging moves notes (by grid steps, Alt for free) or their
  right end resizes them; Delete deletes the selected notes; dragging a stem changes velocity;
  the wheel scrolls and Ctrl (with Shift, or Alt alone, for key height) zooms. Every edit is a `note.*` command
  (`note.list`, `.add`, `.delete`, `.move`, `.resize`, `.setVelocity`), one undo step each, that
  the CLI and MCP run too.
- Editing the notes of a **duplicated clip** changes that clip only: its first note edit gives
  it its own copy of the notes, in the same undo step
  ([#352](https://github.com/suhina-daw/suhina-daw/issues/352)). A shared pattern stays shared.
- **Quantise** in the piano roll ([#345](https://github.com/suhina-daw/suhina-daw/issues/345)):
  Ctrl+U moves the selected notes, or every note, onto the grid; the **Q** button over the keys
  sets the grid (triplets too), how far notes move (0 to 100 %) and whether their ends move.
  It is the command `note.quantize`, one undo step, that the CLI and MCP run too.
- **Keyboard editing in the piano roll** ([#344](https://github.com/suhina-daw/suhina-daw/issues/344)):
  after a click in it, the arrows move the selected notes by a grid step or a semitone
  (Shift+Up and Down by an octave), Shift+Left and Right change their length, Ctrl+A selects every
  note and Escape clears; Ctrl+C, X, V and D copy, cut, paste and duplicate notes (`note.copy`,
  `.cut`, `.paste`, `.duplicate`), pasting after the selection or at the playhead.
- **Piano roll, step 2** ([#442](https://github.com/suhina-daw/suhina-daw/issues/442)): its
  splitter pulls it all the way up (a double-click too), leaving only the edited track above it,
  lit, or nothing (Settings › Clip editor › Piano roll); Alt+wheel zooms its key rows; a toolbar with
  the tools Select, Draw (B), Paint and Erase, each stroke one undo step; and its own grid value,
  so the control bar's sets the Arrangement view's only, unless Settings links the two.
- **Piano roll, step 3** ([#443](https://github.com/suhina-daw/suhina-daw/issues/443)): the
  toolbar's tools are icons drawn in code, with Cut, Copy, Paste, Duplicate (the same as Ctrl+X,
  C, V and the duplicate key) beside them and the keys 1 to 5 choosing Select, Draw, Paint, Erase
  and **Slice**; a slice drag splits every note it crosses (`note.split`, one undo step, in the
  CLI and MCP too); with the right button held the wheel steps through the tools; Shift and Draw
  lays notes back to back at the last note's length; the quantise controls moved into the clip
  column on the left (nothing floats over the grid) and Ctrl+U still quantises at once; the key
  column plays through the track's instrument while a key is held (`preview.noteOn`,
  `preview.noteOff`), with Ctrl+click and Ctrl+drag selecting the notes of a pitch or a range of
  them; and Settings › Keys has the presets **Select-first** (Ctrl+D duplicates) and
  **Draw-first** (Ctrl+B duplicates, a right-click in Draw and Paint deletes), kept in
  `keymap.json`.
- **Piano roll, step 4** ([#460](https://github.com/suhina-daw/suhina-daw/issues/460)): the toolbar
  takes a size in Settings › Clip editor › Piano roll (Normal, Large, Larger, Large at first) and its
  six tool icons are drawn as outlines; the **Mute** tool (key 6) mutes and unmutes the notes a
  click or drag touches, and a muted note keeps its place in the clip, is drawn faded and is never
  played (`note.setMuted`, and `Note.muted` in the model, the `.suhina` file and a Live Set's
  `IsEnabled="false"`); a **MIDI tools column** beside the notes holds quantise (Ctrl+U still
  works) and the tools Transpose, Humanise, Fit to scale, Invert, Reverse, Legato, ×2, ÷2 and the
  velocity Randomise and Ramp, each one command (`note.humanize`, `.fitToScale`, `.invert`,
  `.reverse`, `.legato`, `.stretch`, `.randomizeVelocity`, `.rampVelocity`) and one undo step; the
  clip column lists what is selected (Notes "N of M", From, To, Pitch, Velocity); and
  Settings › Keys gains the **Mouse-first** preset, which gives the mouse the four jobs
  (left draws, right deletes, Shift+right slices, Alt+right plays from the point) as switches of
  their own, kept in `keymap.json`.
- **Piano roll workflow modes** ([#490](https://github.com/suhina-daw/suhina-daw/issues/490)): a
  workflow menu in the piano roll's toolbar switches between Select-first, Draw-first, Mouse-first
  and **Custom** at any time; every behaviour that differs between them (click on empty grid,
  right-click on a note, Shift+right, Alt+right, the duplicate key, double-click on empty grid and
  on a note) is a setting of its own, and changing one makes the mode Custom, kept in
  `keymap.json`. A double-click is counted by the piano roll itself, so it works right after
  another click, adds one note in Mouse-first instead of adding and deleting it, and mutes or
  erases one note in the Mute and Erase tools.
- **The piano roll's grid menu** ([#346](https://github.com/suhina-daw/suhina-daw/issues/346)): the
  grid value at the right end of the piano roll's toolbar opens one menu with **Snap to grid**, an
  **adaptive grid** in five widths whose lines get finer as the view zooms in and coarser as it
  zooms out, the **fixed** values from 8 bars to 1/32, **Narrow grid** and **Widen grid**, and
  **Triplet grid**, each with its key: Ctrl+1 and Ctrl+2 make the grid finer and coarser, Ctrl+3
  toggles triplets and Ctrl+4 snapping (in the keymap). With snapping off the lines stay and notes
  are placed freely.
- **The piano roll's ruler** ([#353](https://github.com/suhina-daw/suhina-daw/issues/353)): an
  8 px loop row shows the clip's loop as a bar with a handle at each end, and the bar numbers under
  it the clip's start marker and, for a clip that does not loop, its end marker; dragging a handle,
  the bar or a marker changes the loop, the start or the length on the piano roll's grid (Alt
  free), one undo step each (`clip.setLoop {start, end}`, which now takes arrangement clips too,
  `clip.setStart`, `clip.setLength`), and a click on the bar turns the loop on or off. Notes
  outside the part the clip plays are shaded like the grid past its end. Dragging the ruler up and
  down zooms time, sideways scrolls it; **Z** zooms to the selected notes and **Shift+Z** to the
  whole clip.
- **The piano roll's note gestures** ([#351](https://github.com/suhina-daw/suhina-daw/issues/351)):
  dragging a note's left edge moves the selection's starts and keeps their ends (on the grid, Alt
  free; `note.resize {startBy}`); Ctrl+drag (Cmd on macOS) copies the selection to where it is let
  go and selects the copies (`note.duplicate {beats, semitones}`); Alt+drag on a note changes the
  selection's velocity and shows the value; a drag from an empty spot of the velocity lane draws a
  line that sets every stem it spans in one step (`note.setVelocity {velocities}`); the lane's top
  edge drags it taller or shorter; and the toolbar's **Audition** button (off at start) makes drawn
  and moved notes sound once through the track's instrument (`preview.noteOn {keys}`).
- **Ghost notes in the piano roll** ([#348](https://github.com/suhina-daw/suhina-daw/issues/348)):
  the notes of other clips are drawn faintly behind the edited clip's, in their own track's color,
  so a part can be written against another (a bass line against the chords). The toolbar's
  **Ghosts** menu shows the clips playing at the same time (the default; for a slot's clip, the
  other slots of its scene), the other clips of the same track, one clip picked from a list, or
  none. Ghost notes are mapped through each clip's start, offset and loop, never take a click, and
  the choice is a view setting kept until Suhina closes, not saved with the project.
- **Clip scales and folding in the piano roll** ([#347](https://github.com/suhina-daw/suhina-daw/issues/347)):
  a MIDI clip can have a scale (a root, C to B, and a mode: major, minor, harmonic and melodic
  minor, the church modes, the pentatonics and blues), saved with the project. The toolbar's
  **Scale** menu sets it (`clip.setScale`, one undo step) and the rows of its keys are lighter, with
  a mark on the key column; **Fold** shows only the keys that have notes and **Fold to scale** the
  scale's keys (and any key with a note), and clicks, drawing and drags work on the rows shown. The
  project's default scale (`project.setDefaultScale`) is taken by new MIDI clips, and
  `note.fitToScale` fits to the clip's scale when given none.
- **The piano roll in a short detail area:** it keeps a least height (120 px: the toolbar, the
  ruler and five key rows, with the clip column whole beside them) and its notes stay centred in
  view as the height changes until the rows are scrolled by hand; it closes by dragging the
  splitter down, by the **×** at the end of its toolbar or by **View › Hide editor**
  (Ctrl+Shift+E), and selecting a clip opens it again. A click on an empty spot of the Arrangement
  view clears the clip selection, and a lane pulled up with the piano roll shows its clip's notes.
- A **detail area** under the view (or a column beside it, Settings › Devices › Device panels) shows the selected
  clip's properties or the selected track's devices with their parameters, and each plug-in's
  state with a button that opens its editor or restarts it; Shift+Tab hides it.
  Every change from it is a device command (`device.add`, `device.remove`, `device.setParam`, …).
- **A MIDI clip's track devices one click away** ([#505](https://github.com/suhina-daw/suhina-daw/issues/505)):
  the clip column's **Clip / Devices** switch (Ctrl+Shift+D, View › Show devices) puts the track's
  device chain where the piano roll was and back, and a double-click on a track's header, a Session
  column's name or its channel strip shows that track's devices, opening the detail area if it was
  hidden ([spec](docs/spec/ui-clip-editor.md)).
- In the Launcher view a click on a clip's name selects it and its mark launches it; the detail area
  shows a slot's clip (scene, length, loop, gain, fades). Launching selects the clip too (Settings ›
  Launcher and mixer › Select on launch), Enter launches the selected slot and the arrow keys
  move through the slots ([spec](docs/spec/ui-session-view.md)).
- Still to do: fades read from Live Sets ([#103](https://github.com/suhina-daw/suhina-daw/issues/103)),
  input routing, arm, level meters, device editing
  ([#64](https://github.com/suhina-daw/suhina-daw/issues/64)) and the rest of the clip editor
  ([#200](https://github.com/suhina-daw/suhina-daw/issues/200)) in the detail area, installers and
  signed builds ([#180](https://github.com/suhina-daw/suhina-daw/issues/180)).

- Sampler: Poly/Mono selection, mono glide control, pitch attack/decay envelope, live sample read head, and recording controls beside the editor tabs.

- Sampler panel: full-width waveform with context-sensitive S/E source/loop handles, grouped controls, fine drag calibration, compact filter dials and 12/24 buttons, and LFO modulation of pitch/filter/volume/pan within a 200-pixel device height.

- Sampler envelope editing: AMP/PITCH tabs with stage points and a responsive release display; playback-mode changes stop held voices.

- Sampler voice controls: independent polyphonic waveform heads, smooth voice replacement, Retrigger, filter response buttons, 12/24 slopes, filter ADSR and velocity/key cutoff modulation.

- Sampler has waveform LFO selection including Random, independent source Fade In/Out, conditional loop fields and adjacent header Input/Record controls.

- Sampler offers Slices playback with Transient, Beat, Region and editable Manual boundaries, mapped from the root note.

- Sampler envelope graphs have padded dark surfaces, large editable points, cumulative stage timing and direct point dragging without value jumps.

- Sampler waveform: dynamic manual slice maps with double-click add/remove, draggable
  lines, gray areas outside S/E, anchored zoom and horizontal navigation.

- Sampler LFO rate supports Hz, milliseconds, beat divisions, triplets, dotted notes and sixteenth-note counts.

- Drop one audio file onto an empty MIDI track to add Sampler with that source.

- Project-open audio references stay inside the project folder; external files require explicit relinking.

- Sampler Loop playback uses Fade in and Fade out for its edges, without a separate Loop fade field or a shortened loop.

- The piano roll's keys look like a keyboard in a choice of styles (Bone, Stone, Night), name the
  keys you choose, select ranges by dragging (Shift adds another), and a strip beside them names the
  row under the pointer and zooms the rows. Notes replace what they land on unless stacked notes are
  allowed, Legato follows the next note on any key, Shift+arrow stops at the grid and the next note,
  and the audition sounds notes from the press and at each pitch of a drag. A rectangle over no note
  selects a stretch of time for the keys to act on, a bar on the ruler shows what is selected in time,
  and a click leaves a mark where a paste goes. Shift goes on from a time selection, here and in the
  Arrangement, a selected note has a color of its own, and a double-click with the right button on
  a ghost note opens its clip. With several MIDI clips picked, a strip over the ruler shows them all,
  and a click on a bar or a faint note gives that clip the focus.

- Audio clip panel (#1190, #742, #824): a selected audio clip's column in the detail area is laid out in groups, Clip (color, markers and loop with Set to the playhead), Audio (warp, a stretch mode drop-down, the clip's tempo with ÷2 and ×2 and where it came from, Find to pick another source's tempo), Gain (a fader, −70 to +24 dB) and Pitch (a knob in semitones and a cents field). Every number can be typed after a double-click. Every audio clip has its own gain, pitch and warp, also two clips of the same file, and a gain envelope drawn on its waveform in the Arrangement (a double-click adds a point, a drag moves it, a double-click removes it); `clip.setTempo`, `clip.findTempo` and `clip.setEnvelope` do the same for agents.

- The browser's **Tags section** in the sidebar reaches a tag's items again (#1196): one row
  per tag with its color dot, its name and how many items carry it (a tag with none dimmed),
  clicked as a place lists every item that carries it of any kind (`library.search` takes it
  as `tag:<name>`), Ctrl-click combines tags, the row's right-click menu adds (a New tag…
  field with an Add tag button, taking the color the menu's own tag shows), renames live as
  the name is typed, recolors
  (the palette or the theme editor's picker in the menu) and removes it (asking first while
  items carry it);
  items dropped on a row are tagged with it, and a tag dragged from its row tags the item it
  lands on (its whole selection when the row is one of them). The section is where the tags
  live now, so the footer's tag editor and its Edit tags button are gone and the footer's
  dots stay only as the quick filter of the list shown.

- Swing (#1221): the project has a swing amount, set with the **Swing** slider beside **Resize all** in the Arrangement, that delays every second sixteenth of each eighth as MIDI clips play (up to half a sixteenth at 100 %, the triplet at about 67 %), live and in renders, the notes themselves unmoved. Every MIDI clip follows it until it gets its own in the clip panel's **Swing** row (the **Global** switch and a slider); turning **Global** back on keeps the clip's own amount for later. `transport.setSwing` and `clip.setSwing` do the same for agents; the project file is version 12.
- MIDI clip panel (#1222, #1214): a selected MIDI clip's column in the detail area is the same compact panel as an audio clip's (its color, name, length and the Clip / Devices switch; Start and End, Loop, Position and Length with Set to the playhead, and its scale), with what the tools act on in figures under it (notes, pitch, span, muted, velocity range) and the note tools beside it on two tabs: Notes (Transpose, Fit to scale to the clip's scale, Invert, Reverse, Legato, ×2 and ÷2) and Transform (Quantise, Humanise, Randomise velocity and Ramp velocity, each with its settings and an Apply button that says what it acts on). Humanise moves notes by milliseconds, mostly a little and never past its limit, each note on its own and keeping its length; `note.humanize` takes `ms`. With the detail area stacked the tools go under the Clip part.

- **New nightly available:** a nightly checks once per start whether a newer nightly is out
  (Settings › Agents and updates › Updates › *Check for updates*, on by default) and says so in a
  line on the start panel or, with a project open, a bar across the top of the workspace, not a
  pop-up. **Download update now** downloads the package, checks its SHA-256, puts it in place of
  the running build and offers **Restart now**; **Later** hides the offer until a newer build is
  out. A tester never has to look for the new build on GitHub
  ([spec](https://github.com/suhina-daw/suhina-daw/blob/main/docs/spec/updates.md)).

- Floating surfaces in themes: every menu, right-click menu, dropdown, tooltip and dialog blurs the window behind it, whatever color a theme gives its frame; `backdrop-filter: blur() | none` on `popup`, `menu`, `dialog` and `tooltip` turns it on or off, and a theme styles a popup's and a tooltip's frame (background, border, corners, shadow).

- Floating surfaces in themes: every menu, right-click menu, dropdown, tooltip and dialog blurs the window behind it, whatever color a theme gives its frame; `backdrop-filter: blur() | none` on `popup`, `menu`, `dialog` and `tooltip` turns it on or off, and a theme styles a popup's and a tooltip's frame (background, border, corners, shadow).
- The window as one grid in themes: the menu bar, the tabs, the toolbar, the status bar and the browser, view and detail panels are laid out by one CSS grid on `window`, which Suhina's own sheet states, so a theme can move the status bar to the top, put the toolbar under the views or hide a bar with `grid-template-areas`, `grid-area` and `display: none`; the layout settings are attributes on `window` (`[detail]`, `[browser]`, `[menu-bar]`).

- The bars' items in themes: the toolbar, the status bar, the project tabs, the application bar, the piano roll's toolbar and the MIDI tools' tabs lay out their items in one CSS row, so a theme sets their gaps, padding, alignment and sizes and hides an item with `display: none`, which takes its input away too; a narrow bar still gives way in Suhina's order.

- One drag at a time in the Arrangement: Escape lets go of the drag under way (a clip, an edge, a
  fade, a header's control, a marker, the loop, time being painted, a take, an automation point,
  curve, range or lane header) without doing what its release would, and a drag let go of while
  the view was not drawn ends instead of staying stuck.

- **Recording from the keyboard:** F9 starts and stops recording into the arrangement
  (`transport.toggleRecord`, as the record button), and `selection.arm` arms or disarms the
  selected tracks; both can be given any key in Settings › Keys
  (`docs/shortcuts.md`).

- **Joining, fitting, cropping and splitting in the piano roll** ([#1284](https://github.com/suhina-daw/suhina-daw/issues/1284)):
  Join notes (Ctrl+J) merges the selected notes on a key into one, over any gap, Fit to time selection
  (Ctrl+Alt+J) stretches the selected notes to fill the time selection, Crop clip to time selection
  (Ctrl+Shift+J) keeps only the selection, cutting notes at its edges, Split clip (Ctrl+E) cuts an
  arrangement clip at the time selection's edges, and Set the clip's first beat here makes the
  clicked point beat 1.1.1 without changing the sound. Each is a command (`note.join`,
  `note.fitToTime`, `clip.crop`, `clip.split` with `ats`, `clip.setOrigin`) and an item of the
  right-click menu.
- **A right-click menu in the piano roll** ([#1283](https://github.com/suhina-daw/suhina-daw/issues/1283)):
  a right click in the grid opens a menu at the pointer wherever the right button has no other
  job: Cut, Copy, Paste, Duplicate, Delete, Invert selection, Quantize and its settings, Mute or
  Unmute, Split here, Reverse, Loop selection, Set start and loop start here, the grid's entries, each with
  its key, in compact rows. A right click
  on a note selects it first; two quick right clicks on a ghost note still open its clip. The
  tool's pointer icon follows a theme's artwork for the toolbar button.
- **Selecting notes from the keyboard in the piano roll** ([#1281](https://github.com/suhina-daw/suhina-daw/issues/1281)):
  with Ctrl held the arrow keys change the selection and leave the notes where they are.
  Ctrl+Right and Ctrl+Left take each selected key to its next or previous note, so a selected
  chord walks along its keys; Ctrl+Up and Ctrl+Down step through every note of the clip one at a
  time, in time order and by key; with Shift they grow the selection or shrink it. The view
  follows, the time selection becomes the notes' span, and with the audition on the newly
  selected notes sound. The keys are keymap actions a preset can change.
- **A note's velocity range** ([#1282](https://github.com/suhina-daw/suhina-daw/issues/1282)): each
  note can have a range, -127 to 127, rolled every time it starts, so a looped part varies pass by
  pass without its notes changing. The roll is a pure function of the note and where it plays, so
  an offline render repeats and matches playback (ADR 0037). The velocity lane shows the range as
  a fainter bar, Ctrl+drag on a stem sets it, Alt+Shift+Up and Down step it, the clip panel shows
  it beside the velocities, and `note.setVelocityRange` sets it; project files are version 13.
  Notes imported from a `.als` file keep their range (#1387).

- Selected tracks and clips share one selection color, the theme's `selection.background`, in
  the Arrangement and the Launcher: a selected header and clip are filled with it, their own
  color kept in a band or down the clip's edge, and the selected tracks' lanes and Launcher
  columns take a light tint of it. Settings › Appearance › Selection color keeps the theme's,
  keeps each clip's own color or uses one picked color. Settings › Arrangement › Automation ›
  Automation color can draw every automation line and point in one color of the theme's or
  picked ones, instead of the track's color.

- Track and clip color menus (arrangement and launcher clips) offer 36 colors in a grid, with
  arrows to the user's saved colors; More colors or F2 opens a persistent floating color window with saved colors that are
  kept in order, moved and removed, exact hex/RGB/HSL, a stepped 7 × 7 grid for each of 36
  perceptually even hues (or any hue) that holds every palette color, and a saturation/value
  field with optional soft selection, random colors and default restoration. Live adjustments
  and multi-track or multi-clip choices form one Undo step each; the DAW stays usable while it
  is open.

- Selected track headers move together in project order into open or folded groups and folders, with separate inside and before/after drop feedback in the Arrangement and Launcher. Disclosure buttons reveal their clickable gutter on hover and keyboard focus; in Arrangement the gutter spans the header's full height and follows the timeline-facing edge on either side. The color strip remains separate, and header double-clicks also open and close containers (#1569).
- Source folders and groups disappear when their last members leave, in the same undo step. Removing a group's processing asks first, with a remembered desktop preference; command clients confirm the affected groups explicitly (#1569).

- The experimental **Instrument** has a compact stock panel and a larger native editor with
  Play, Model and Sample pages. They share the same sound controls, sample import and undo;
  keyboard page navigation changes only the view, and narrow windows scroll the editor.

- Native audio effects follow the tempo and song position of their delayed input audio, including inside nested groups, on buses, returns and Main, and across historical transport boundaries.

- **MIDI To:** a track that plays notes also sends them, after its MIDI effects, to a MIDI output
  port or to another track's input, on a channel or all of them; a loop between tracks is refused,
  a port's messages leave when their frame is heard, the destination track plays the notes in
  the same block, a muted track sends no new notes, and a stop or a change ends every note it
  held (`track.setMidiOutput`, `docs/spec/midi-output.md`). MIDI clock
  and CC automation out are still to come.

- **Installers** beside each package (ADR 0042, `docs/releasing.md` › Installers): a Windows
  setup that installs for the user alone into `%LOCALAPPDATA%\Programs\Suhina`, or for all users
  into Program Files, or into a folder of your choice, with a start menu entry and an
  uninstaller (where Suhina cannot write, an update runs the new setup at the restart), a macOS disk image to drag `Suhina.app` to Applications, and for
  Linux a deb, an AppImage and a Flatpak. Each but the AppImage registers the `.suhina` type:
  projects show Suhina's icon and open in Suhina, from Finder too. `suhina.exe` has Suhina's icon.
  A newer deb or Flatpak is installed by hand, the same way; an AppImage updates itself from inside
  Suhina.

- **The project's default scale in the control bar** ([#1867](https://github.com/suhina-daw/suhina-daw/issues/1867)):
  the **Scale** field after the time signature shows the active project's default scale ("C major",
  "F# blues" or *No scale*). A click opens **Root** and **Mode** submenus and **No scale**; each
  pick runs `project.setDefaultScale`, one undo step, and each project tab keeps its own. New MIDI
  clips take it and control surfaces sync to it; a clip's own Scale and Settings' **Default scale**
  are apart from it.

- Clips of one audio track can play through different ARA plug-ins (one clip in a pitch editor,
  the next in a pitch corrector's ARA mode): an audio clip's menu has **ARA ›**, which lists every
  installed plug-in that edits clips and plays the clip through the one picked, and each such
  plug-in is a clip host of its own at the front of the chain. A track with clip hosts shows
  **ARA** and **Devices** tabs on the device area's left edge, and `device.setAra` turns a plug-in
  in the chain into a clip host and back, its ARA edits kept.

- Built-in LFO effect with seven waveforms, free or tempo-synced rate, depth, offset, phase, delay, attack, smoothing, jitter, hold, retrigger and a live scrolling scope, plus eight mapping slots driving continuous and whole-number parameters of built-in, `.sd` and hosted plug-in devices on the same track additively over base and automation values, with live effective readouts, map mode and the `lfo.map`, `lfo.unmap`, `lfo.setRange` and `lfo.list` commands (spec: `docs/spec/lfo.md`).

- **Device controls with no effect are dimmed:** a device panel can mark a control inactive while
  the device's other settings leave it nothing to do (`active_when` in the SDK, `.sd` version 7);
  it is drawn dimmed, its tooltip says why, and it still takes edits so a value can be prepared.
- Instrument's Hold style Recording carries a held note on with grains of its own held part
  instead of the fitted model: the same Fit hold keeps every partial's level and stereo phase, the
  pitch and the bow or breath noise from the loop region, and Continue plays them back in 250 ms
  grains chosen where the pitch curve runs on and the vibrato is alive, so the held note keeps
  the recording's stereo image, vibrato and attack. Width and Vibrato depth apply; notes away from
  the root keep the body's spectral envelope.
- Instrument holds a bowed, blown or sung note past the end of its recording: Fit hold measures
  the loop region's pitch, vibrato, every partial's level and roughness, its noise and its stereo
  image, and Sample playback Continue plays the recording up to there and carries the note on with
  new material of the same kind for as long as the key is held, back into the recording's own
  release on note-off. Width, Vibrato depth, Vibrato rate and Hold morph (toward another
  Instrument's continuation) shape it; notes away from the root keep the body's spectral envelope.
- Instrument can fit an experimental model from an isolated decaying or held sample: up to 64
  resonances with their phases, fast-then-slow decays and beating partners, plus the attack the
  resonances do not explain, at the sample's own level. Accept it as one undoable edit, then
  **Add to model** recordings of other notes, velocities or instruments: notes in between fuse
  the recordings' resonances in parameter space. **Fit folder…** fits a folder of one-note
  recordings at once, files of one note as velocity layers. **Play original** and **Play
  fitted** compare the fit with its source at one level, with a spectral distance. The model
  stays editable with the body
  controls and reopens without fitting; the source sample is retained. Room and microphone are
  not separated, and calibrated realism across notes and dynamics is not established.
- **Instrument sample analysis** — the expanded Sample page can analyze an imported isolated
  note locally, propose its root key and show the residual tuning, or, for a loop or phrase,
  propose the tonic of its key (with a close alternative key shown) and the loop's tuning.
  Keys are shown as note names. Inspect or correct the key before accepting one undoable
  change; cancellation and stale results leave playback alone.
- Instrument fits held sounds too: a bowed, blown or sung sample (cello, violin, flute, voice,
  organ) keeps its vibrato (measured, then removed before fitting so its partials are found), the
  swell of each partial, partial levels that follow the vibrato, a band noise layer for bow or
  breath noise while the key is held, a measured release, and a spectral envelope that stays in
  Hz so notes far from the sample's key do not sound like a smaller instrument. The fit report
  names the vibrato, noise and release it found. It reproduces measured statistics of one
  recording, not a physical bowing or breath model.

- **Instrument** shows every choice in its Body and Modes per voice menus in both dark and
  light themes, even before you move the pointer over a row.

