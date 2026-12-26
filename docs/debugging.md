---
description: How to find out what the running app does around a bug: the trace log (suhina --trace), adding trace points, reading the log, reading a screen recording frame by frame, and working a bug through with a tester
read_when: debugging, bug hunting, trace, SUHINA_TRACE, --trace, diagnostic log, live debugging, UI lag, slow frame, frame time, stutter, plug-in host log, ARA, Melodyne, playhead jumps, flicker, timing, latency, screen recording, video frames, contact sheet, tester, hang, freeze, working a bug through
type: howto
status: current
last_verified: 2026-12-25
covers:
  - crates/ui-gpu/src/liquid.rs
  - apps/suhina/src/main.rs
  - apps/suhina/src/theme_io.rs
  - apps/suhina-cli/src/play.rs
  - crates/plugins/src/trace.rs
  - crates/ui/src/kit/frame_trace.rs
  - crates/ui/src/kit/native_css.rs
  - scripts/video_frames.py
  - scripts/trace-summary.py
  - .claude/skills/trace-debugging/SKILL.md
---

# Debugging the running app

Some bugs only show in the running app with a real plug-in and a real person at the mouse: a
playhead that flickers, a plug-in that stays "Loading", an editor that lags. Tests cannot see them
and a debugger stops what you want to watch. Suhina has two tools for these, which together found
most of the Melodyne bugs of October 2026:

1. **The trace log:** the app and its plug-in host processes write one line per event to a file
   while you use them. You read it afterwards or follow it live.
2. **Frame-by-frame video:** a screen recording of the bug, cut into frames and read as contact
   sheets or as numbers.

Both stay within [Clean-room](../CONTRIBUTING.md#clean-room): the trace records Suhina's own
processes and the calls they make, and a screen recording of another DAW is using it normally and
observing what it does. Neither steps into a third-party module: when a trace shows a plug-in's
call taking long, the fix follows what the public API and documentation require of a host (ARA,
VST3, Windows), not the plug-in's code.

## 1. The trace log

### Turning it on

```bash
suhina --trace trace.log
```

or, for a build started some other way, set the variable before starting it:

```bash
SUHINA_TRACE=trace.log suhina
```

On Windows in PowerShell: `$env:SUHINA_TRACE = "C:\path\trace.log"; .\suhina.exe`.

The plug-in hosts the app starts write to the same file. Without the flag and the variable nothing
is written, and a trace point costs one check. The switch stays in every build, release ones too,
so a user can send a log of what happened.

Each line is `<milliseconds since the Unix epoch> [<process id>] <what happened>`. The app and each
host process have their own id, so `grep "\[12345\]"` shows one process. To follow it live:
`tail -f trace.log | grep -v Memory`.

### What it records now

| Line starts with | Written by | When |
|---|---|---|
| `action <command> <params>` | app (`App::run`) | every command the window runs, with its parameters; the `project.*` ones that switch and close projects (tabs) too |
| `project opened <id> "<name>" in a new tab` / `… in place of <id>` | app (`App::open_project`) | a project opened, created or recovered, in a tab of its own or in place of the one it closed; opening is no command (ADR 0007), so it has no `action` line |
| `detail: …` | app | the detail area's state when it changes: the ARA editor shown, pulled to the top, focus |
| `rack starts / started / stops / rebinds key …` | app (`session/src/rack.rs`) | a plug-in starting, its result, stopping, loaded again with an ARA document |
| `host process started / connected after …` | app (`plugins/src/lib.rs`) | a host process starting and how long until it answers |
| `placement sent …` / `placement waits` | app | an embedded editor's placement going to its host |
| `app gets ara notes for clip-N: count` | app | notes an ARA plug-in found, taken in |
| `app: ara position S -> beat B` | app | an ARA plug-in's click in its timeline, as the transport takes it |
| `midi in <port>: [bytes] read as …` | app (`crates/midi`, MIDI driver thread) | controller messages and resolved MPE expression (note-on/off events are omitted). `None` means no outgoing event: ignored input, a latched configuration/control, or a deferred release. Diagnostics remain opt-in and never run on the audio render thread. |
| `vst3 midi mapping: …` | host (`vst3/events.rs`) | a VST3 plug-in starting: how many controllers its `IMidiMapping` maps and to which parameter the mod wheel, aftertouch and pitch bend go, or that it has none (then it cannot be sent controllers at all) |
| `vst3 events N: notes …, controllers …, bends …, pressure …; mapped …, last …` | host (`vst3.rs`) | once a second of audio, when instance N was given any: how many notes, controllers, pitch bends and pressure messages reached it, how many its `IMidiMapping` turned into parameter changes, and the last of those (id, value) |
| `host up, connecting` / `host connected` | host | the host process starting |
| `app memory: <total> in all, the app <own>, <n> hosts <theirs>` | app | the RAM the control bar shows, split into the window's own and the hosts' together: at first, once a minute, and when the total moved by more than a tenth. Each host's own share is its `host sends Memory` line, by the same rule |
| `app memory parts: <n> projects, audio <n> files <size>, plug-in states <n> copies <size>, textures <n> in <size>, undo <n> steps[, committed <size>]` | app (`ui/src/app/memory_trace.rs`) | with each `app memory:` line, what the window can count of its own share: the open projects' decoded audio (32-bit float samples, a file kept under two names once), the copies of plug-in states their racks hold, the textures the window made (theme artwork, text, waveforms) before the graphics driver's own copy, the undo steps, and on Windows the memory committed to the process. The own share less these parts is the graphics driver, the browser's library and the rest of the heap |
| `loaded plug-ins: <n> plug-ins in <n> host processes`, then one `loaded plug-ins: host <pid>, <size>: <name> [<format>, <how>] on "<track>"; ...` for each process and a `loaded plug-ins: no host process known: ...` for the rest | app (`ui/src/app/memory_trace.rs`) | the open projects' plug-ins by the host process that runs them, so the list does not have to be pieced together from the `host gets Load` lines: each process's id and memory, and for each plug-in its name, format, how the installed plug-in was matched (`same`, `declared`, `vst2-id`, `same-name`, `newer-version`, `itself`: `crates/plugins/src/matching.rs`) and the track or channel it is on. A plug-in with no process (still loading, missing, failed) is listed with its status. Written when the list changes (a plug-in added, taken off, moved to another process, a process's first memory report) and with each `app memory:` line. `grep "loaded plug-ins:"` shows it alone; [`guide/memory-report.md`](guide/memory-report.md) is the guide for a tester |
| `host gets <message>` / `host sends <message>` | host (`plugin-host/src/main.rs`) | every control message in and out, cut to 300–400 characters |
| `host unloads N` / `host unloaded N in …` | host | an instance let go of, and how long it took |
| `vst3 unload: …` / `vst3 drop: …` / `vst3 audio: …` | host (`vst3.rs`) | each step of a VST3 plug-in's teardown, to find the call that hangs |
| `ara region …` | host (`ara.rs`) | an ARA playback region described to the plug-in: start, duration, offset |
| `ara document "<key>" shared with another track` | host (`ara.rs`) | a track's plug-in joining the ARA document another track's made (one a plug-in and project) |
| `ara audio N: playing/stopped, song at S s, peak P` | host (`vst3.rs`) | once a second for an ARA-bound instance N: the song position it was told and its loudest sample, so a silent ARA track says whether the plug-in played nothing |
| `ara analysis progress …`, `ara content changed …`, `ara notes …` | host | the plug-in's analysis and content notifications, and the notes read |
| `ara plug-in asks transport …` | host | the plug-in's play, stop and position requests |
| `ara musical context changed` | host | the tempo map or time signatures sent to the plug-in again |
| `slow frame N ms: part ms, …; what was shown` | app (`kit/frame_trace.rs`) | a frame whose drawing took 25 ms or more, part by part (› UI time) |
| `frames: N in 1.0 s …` | app | once a second while the window draws: frames, drawing time on average and the longest, the longest wait between frames |
| `gpu: NAME (BACKEND, TYPE), driver …` | app (`apps/suhina/src/gpu_watch.rs`) | once at the start: the graphics adapter the window draws with |
| `gpu: the device was lost after N s (REASON): …` | app | the graphics device was lost (a driver reset, the card gone); from then on the window draws nothing instead of closing (`gpu: the device is lost: …`). egui-wgpu would otherwise panic on its next frame with "Failed to create staging buffer for index data" (egui issues 8265, 8450), the one wgpu error that is passed over silently |
| `gpu: error: …` | app | any other error wgpu reports (validation, out of memory), which its own handler would turn into a panic |
| `frames drawn: N in 5.0 s, the largest about N indices (N over 200000); its heaviest parts:`, then `frames drawn:   x,y–x,y: N indices — lines N (N), meshes N (N), circles N (N), text N (N), …; heaviest a line of N points: N, …; text "…"` | app | every 5 s while tracing: the largest frame's triangle indices, estimated from its shapes, then its eight heaviest clip rectangles, each by kind of shape (how many, how many indices), its three heaviest shapes, and the first text drawn in it to tell which panel or view it is |
| `audio: device underruns N (+n), input underruns N (+n), stretched frames late N (+n), … plug-in blocks late N (+n, most <plug-in on track>: n), not sent N (+n), longest trip N µs, longest plug-in time N µs, engine load …` | app | once a second while playing (including clean intervals); while stopped, when sound went missing since the last look or the engine's load is 70 % or more (› Audio dropouts) |
| `slow engine update: N ms (graph …)` | app (`session/src/lib.rs`) | a project change whose new engine graph took 25 ms or more to make, part by part |
| `slow <work>: N ms` | app | library listings, browser rows, the sample map and its cache, a drop, adding to a track: anything that took 5 ms or more |

### UI time

A lagging window shows in the log by itself, with no trace point to add. Each frame of the
window is timed part by part, and one that takes 25 ms or more (under 40 frames a second) is
written out:

```text
1760887012345 [9120] slow frame 41.3 ms: input 0.6, grid 1.2, bars 0.8, browser 2.1, detail 3.4, view setup 0.7, timeline 22.9, arrangement view 8.8, commands 0.4; arrangement, 6 lanes, 24 clips, playing running, timeline rebuilt, 1 commands
```

The parts, in the order the frame draws them: `input` (keys, polls, the sample map window),
`grid` (the session's state for the views), `bars` (menu, control and status bars), `browser`,
`detail` (the detail area: clip column, devices, piano roll), `view setup`, `timeline` (the
Arrangement's lanes and clips, rebuilt only after the project changed: `timeline rebuilt`),
`arrangement view` or `launcher view` (drawing it), `views`, `drags`, `dialogs`, `commands`
(running what the frame asked for), `quit check` (advancing all projects' nonblocking plug-in state checks
before asking whether to save on quit) and `rest`. The part that stands
out is where to look.

Detached Settings adds `slow settings native contents` for UI work taking at least 5 ms
and `slow settings native viewport` for the enclosing native draw/present call. A long
viewport call with fast contents points to native rendering/presentation rather than
the settings controls. `settings placement` distinguishes native and embedded Settings;
the outer `dialogs` frame measurement includes the synchronous native presentation wait.

`color window surface` records the detached color tool's client rectangle, scale, theme
fill and native geometry when any changes. It separates a missing/transparent UI fill from
a native presentation fault and exposes position or scale feedback without pointer logs.

A closed project's plug-ins are unloaded on a thread of their own, so the window goes on drawing
meanwhile: `closed project let go in …` says how long it took. Quitting lets every project go at
once and shows "Closing Suhina" for up to 2 s: `quit: projects let go in …`, or
`quit: projects not let go, closing anyway after 2s` when a plug-in was still busy (an ARA plug-in
finishing an analysis can hold its host for many seconds); its host process then ends on its own
once the plug-in is done. After the window closes, `quit: on_exit`, `quit: backups written`,
`quit: projects let go`, `quit: dropping the window's parts` and `quit: the window is gone` mark
each step of the end with its time, so a slow quit shows which step it waits on (#823). The
process ends at most 3 s after the projects were let go, whatever is still running then
(`quit: still running … ending`): a plug-in still unloading is left to its host.

Once a second a `frames:` line sums up: how many frames, their drawing time on average and the
longest, and the longest wait between two frames. A long wait with short drawing means the time
went elsewhere: egui laying out and painting the shapes, the GPU, or the window at rest (it
draws only when something changes, so a wait of seconds while nothing moves is normal).

The desktop also measures `slow desktop UI` and `slow theme sync` outside the UI's
frame summary. Theme synchronization schedules work and takes in replies after
that summary's drawing timer. `slow theme file worker` measures background saves
and file polling; its time must not be mistaken for a window-thread stall.
`slow theme save`, `slow theme save check`,
`slow theme package persist` and `slow theme save readback` separate persistence from
the controls' own work. `slow native CSS tree` measures the retained style tree's
updates. `slow style paint resolve: N ms, C of M styles worked out` is the whole tree's resolve
at a frame's end, which runs when the tree changed: it works out only the elements whose
parent, identity or (where a sheet relates them) siblings changed and takes the rest from its
cache (#1489). One of these every frame of a drag with C near M means the cache is missed. In older builds, persistence ran synchronously after the drawing timer:
a long gap between frames could be file work rather than GPU presentation.

Nested UI measurements report `slow arrangement clip`, `slow arrangement track header`,
`slow session column`, `slow mixer strip`, `slow mixer layout`, `slow waveform geometry`,
`slow waveform paint` and `slow CSS gradient paint` when an individual call takes at least
5 ms. These are inclusive measurements: a clip includes its waveform work, and a column
includes its mixer. Do not add nested durations together. Many calls shorter than 5 ms
can still make a slow frame; absence of these lines does not exclude that path.
Slow Arrangement track headers also partition their time into style, interaction,
background, meter/bands, layout/name, controls/routing and remaining work. Checkpoints
use bounded storage and are printed together only when the enclosing call is slow.

### Audio dropouts

A sample that sometimes does not sound, or sound that stutters, shows as `audio:` lines while it
happens. The counters tell the causes apart:

- **device underruns:** the engine had not filled the audio device's buffer in time, so the
  device played silence for what was missing. The engine load and the buffer size on the line say
  whether the engine was too slow (a high load) or the buffer too small for the machine.
- **input underruns:** a block the engine rendered found less input from the input device than
  it needed, and the rest of that block's input was silence. Counted from when the output last
  opened (a smaller number than on the line before means it opened again). The time of the
  rise, next to `track.setArm`, `audio reopen` and the transport, says what the engine was
  doing when it ran ahead of the input.
- **stretched frames late:** a warped (stretched) clip's audio, made ahead on a thread of its
  own, was not ready when the engine reached it, so that clip alone played silence. A Live Set
  with many warped clips leans on this.
- **plug-in blocks late:** a plug-in's block was not back from its host process by the time the
  engine had to hand the device its buffer, so that block passed the sound through unprocessed (a
  crackle on that track). The line names the plug-in late most often and its track. A return's
  plug-ins run once the tracks that send to them are done, with a share of the deadline kept for
  them (#1261).
- **not sent** (of the late blocks): the host was still busy with an earlier block when the next
  came, so the engine did not send this one at all — a serve that took longer than a block's
  playing time, not a slow engine.
- **longest trip:** the longest round trip a plug-in answered in, in microseconds: what any
  answered block took at worst. With this and *not sent*, a miss's cause says itself — long
  trips (the host's serve or the machine's scheduling), or a budget the deadline never left.
- **longest plug-in time:** the longest the plug-in named as late most often took to process a
  block itself, in microseconds, as its host process measured it (#1262). The device panel's late
  line shows the same plug-in's own time (`49% of blocks late · plug-in up to 31 ms`), and
  `device.plugin` gives `longest_process_us` and `average_process_us`. Read it beside the round
  trip and the deadline (the block's playing time):
  - A plug-in time close to the round trip and over the deadline: the plug-in is slow. Look at
    its patch, its quality settings, subnormal numbers in its processing (#1258) or a bigger
    buffer.
  - A round trip much longer than the plug-in time: the host woke late. Look at scheduling,
    other programs, the host's priority or a second Suhina playing (#1163).

The `input diagnostics` suffix keeps the latest 32 short reads as
`[sequence, available frames, wanted frames]`, together with cumulative `backlog_drops`
and `backlog_frames`. Each row is published atomically; other counters are independently
sampled and may straddle a callback. Sequence numbers wrap after 2^32 short reads.
History can overwrite events between trace lines; gaps in the sequence expose this.
A 2048-frame device block uses chunks of at most 1024 frames, with additional splits at
transport boundaries. With no additional split,
`[n, 0, 1024]` followed by `[n+1, 0, 1024]` means both chunks found no input.

`render diagnostics` lists, in order: output callbacks, ASIO input callbacks, render
blocks, maximum render starts in one observed output cycle, extra starts after the first
in a cycle, and input-grace expirations (at most once per observed output cycle, even
when several render blocks refill the queue). Counts restart when output opens. Before the
first output callback, renders count only in the total; later startup catch-up is included.
A render is assigned to the output cycle observed just before the engine call, not to a
hardware timestamp. Multiple renders may be normal with different block/device sizes or
when disarming refills the output queue. Compare successive lines: increasing `extra`
alongside short reads supports the catch-up hypothesis; increasing `timeouts` supports
input arriving beyond the grace period; increasing backlog drops identifies discarded
input. A historical maximum alone does not show recurring catch-up. ASIO callback-count
deltas can expose unequal input/output delivery but do not identify a rejected driver
callback; these counters are downstream of CPAL's duplicate-cycle guard. A short read
following a backlog drop at a small internal loop-boundary chunk identifies input discarded
too early. Backlog trimming now runs once per whole render call, so loop
boundaries cannot reduce its budget; a new trace is still needed to verify the hardware.

`audio.info` exposes the same data as `input_short_reads`, `input_backlog_drops`,
`input_backlog_frames` and `render_diagnostics`. Histories allocate only when read on the
control/UI thread; the audio path publishes into fixed atomic storage and never logs.

While playing, a health line is written each second, including zero deltas, so a clean
interval can be distinguished from a stopped logger. While stopped, lines require a changed
counter or high load. Each health line identifies the actual host, device, sample rate and
playhead beat. `audio output:` records format changes even without a dropout, including
whether the device is a fallback. `audio reopen begin/complete` records the requested choice,
transport snapshot, elapsed opening time and whether plug-ins carried over. `audio output
failed:` comes before a reopen the device caused and says why: the ASIO driver asked for a
reset, changed its buffer size or its sample rate, its buffer sizes changed when Suhina asked
it (`audio.checkDriver`), or the device is gone. `audio driver:` is written each time an ASIO
output opens: what the driver answered about its buffer sizes (`min`, `max`, `preferred`,
`granularity`), the sizes Suhina lists from that answer and the one that plays by default, the
size chosen, the size asked of the driver and the engine's block. When the driver could not be
asked it says `could not be asked; kept answer`, the answer from the last time it was asked.
`audio driver check:` is written when `audio.checkDriver` asks: the answer before and now when
it differs (the output then opens again), `answers as when opened` once per opened output when
it does not, or `could not be asked`.

The last late render diagnostic gives its wall time in microseconds, frames queued before
rendering, device period and number of render frames. These are atomic diagnostic samples
published by the engine and read by the UI; no log writes run on the audio thread. A low
smoothed CPU reading alone does not exclude one long render call or a scheduling delay.
Counters belong to the current player/graph and may reset on replacement; use the reopen
records and cumulative values as well as the deltas.

**A second Suhina running** shows in no counter. Two builds in different folders (a test build
beside an installed one) run side by side, since each build has its own single-instance lock, and
an ASIO driver may accept both on the same device, which then scratches while every counter of
the copy playing stays at zero (#1163). As the device opens, the trace says which other Suhina
apps are running (`other Suhina apps running:`, each one's process id and program, or `none`):
look there first when crackle comes with clean counters, and close the other copy.

What is normal: a few late plug-in blocks in the first second of playback (every plug-in wakes at
once), and a few thousand stretched frames late right after a jump of the play position (the
stretched clips there are made from the new place first). Late blocks that keep coming while it
plays, or underruns at all, are the bug.

From the command line, `suhina-cli play` (the arrangement once, or the clip launcher with
`--launcher`) writes no trace, but says when it ends how many times the device was not given its
sound in time (the device underruns above, a cpal xrun among them) and how many stretched frames
were late, each as a `warning:` line; a clean run prints neither. A tester on another system can
send those lines with a recording of a click.

### Further reading on audio timing

- [Microsoft: DPC latency](https://microsoft.github.io/MIDI/kb/dpc-latency/) explains how driver
  interrupts and scheduling delays can hold up an audio thread. A larger buffer can tolerate
  more delay; identifying a driver as the cause requires a trace of the actual interruption.
- [Kiefer et al., 2015: Parallelizing a Real-time Audio Application](https://ps.ipd.kit.edu/english/180_1222.php)
  compares parallel scheduling strategies in an audio application. Its results motivate measuring
  render completion times and synchronization overhead, rather than treating average CPU load
  as proof that every audio deadline was met.

### Adding a trace point

In any crate that depends on `suhina-plugins` (the app, the session, the UI, the plug-in host):

```rust
suhina_plugins::trace!("rack stops key {key}");
```

The arguments are only formatted when tracing is on. For a state worked out every frame, trace it
only when it changes:

```rust
suhina_plugins::trace::state("detail", format!("pulled {pulled} focus {focus:?}"));
```

Inside the `suhina-plugins` crate itself the macro is `crate::trace!`. Name what happened in plain
words and put the numbers that tell one case from another in the line (ids, times, sizes). Leave a
trace point that helped find a bug in the code: the next bug in the same place needs it too. Trace
points on the audio thread must not allocate: there, set an atomic and trace from another thread.

### Reading it

Start with the summary, which sums up what was heard and seen and says when:

```bash
python scripts/trace-summary.py trace.log            # the whole session
python scripts/trace-summary.py trace.log --since 120  # its last two minutes
python scripts/trace-summary.py trace.log --follow     # live, only the lines worth acting on
python scripts/trace-summary.py trace.log --memory     # only the memory: who holds it, and how it moved
```

It lists the processes and the plug-ins each host runs, the audio counters with their times and
the plug-in most often late, the slowest frames by the part that took the time, the slow engine
updates, plug-ins loaded twice, failed, slow to let go or never let go, the ARA documents and
notes, and the last actions. Then read the log around the times it names.

`--memory` leaves the rest out: the loaded plug-ins by host process as the app last listed them,
each host's memory from its first report to its last with its highest, and each `app memory:`
reading with its parts. It is the report to ask a tester's log for when the RAM is in question
([`guide/memory-report.md`](guide/memory-report.md)).

- **Order and gaps:** the timestamps show what came before what, and how long each step took. A
  plug-in that stayed "Loading" showed as `host unloads 1` with no `host unloaded 1` after it, for
  120 seconds (the start timeout); the steps of `vst3 drop:` then named the call that hung.
- **What did not happen:** a step you expect but cannot find is often the bug. Three `device.addPlugin`
  actions with no `host gets Load` after them meant the app never sent the load.
- **Round trips:** a request and its answer in two processes, `ara plug-in asks transport Position`
  in the host and `app: ara position` in the app, show the latency (about 100 ms, which was one
  frame lost to the reply queue).
- **Noise:** `Memory` arrives once a second from every host; `grep -v` it away.

## 2. Frame by frame from a screen recording

A flicker of one frame, or which of two lines moved first, cannot be seen by watching. Record the
screen (OBS, ShareX or the like) while you reproduce the bug. Use a fresh folder for each
extraction so later frames from an earlier recording cannot enter the analysis.

```bash
# Frames at 6 per second for an overview, at the video's own rate for timing.
python scripts/video_frames.py extract bug.mp4 frames --fps 6
python scripts/video_frames.py extract bug.mp4 full --fps 24 --from 21 --to 30

# A contact sheet: a run of frames in one image, each with its number and second. Frames
# extracted with --from (and --fps) are given the same, so the seconds are the video's.
python scripts/video_frames.py sheet frames overview.jpg --every 3 --cols 10 --size 320x180
python scripts/video_frames.py sheet full detail.jpg --first 1 --last 12 --fps 24 --from 21

# The same part of each frame at full size: the clip, the plug-in's timeline.
python scripts/video_frames.py sheet frames clip.jpg --first 130 --last 150 --cols 3 --size 640x210 --crop 760,520,1920,900

# Where thin vertical lines are in a strip of each frame, printed when they change: a playhead,
# an insert marker. --scale turns pixels into bars (pixels a bar, a pixel x and the bar there),
# --pointer follows the mouse in a band (the ruler).
python scripts/video_frames.py track full --strip 800,1700,740,746 --fps 24 --from 21 --scale 99.5,806,4 --pointer 528,550
```

`track` printed this for the Melodyne playhead bug: after each click the line went to the new
place, back to the old one for one frame, then to the new one again; the same run in another
DAW never went back.

```text
  23.04s frame   50  lines=[7.05]  pointer=7.09
  23.08s frame   51  lines=[7.57]  pointer=7.09
  23.21s frame   54  lines=[7.05]  pointer=7.09
```

Tips:

- An image is shown to an AI model at about 2000 pixels; a sheet of many small frames loses the
  detail. Crop to what matters and keep a sheet to a dozen frames or so when the detail counts.
- Compare with another program doing the same thing: the same steps recorded in both make the
  difference plain.
- Run the trace log at the same time; the times of the log and the video can be matched by an
  action you can see in both (a click, a play).

## Settings and liquid surfaces

`liquid resources` reports changes in the number of target sets, their estimated
RGBA texture bytes and shared texture registrations, sampled at most once a second.
It covers the liquid provider's resources, not total driver or process GPU memory;
compare it with Windows GPU Process Memory counters when investigating growth.

With liquid panels enabled, `liquid capture` reports each capture's size and how many draw
jobs it left out (native callbacks, and textures it cannot bind); what is left out is not
drawn, and the rest of the capture still is. `menu backdrop` reports how many open menus were
found, and `no capture` when a menu's backdrop could not be made.
`slow liquid backdrop` measures captures taking at least 5 ms. `settings overlay`
reports whether a control is adjusting, whether the temporary undimmed preview is
active and the panel rectangle. These distinguish capture failure, a changing dimmer
and unstable layout; frame-rate summaries alone do not establish a visual flicker.
The native GPU test `liquid::tests::opening_settings_keeps_a_live_backdrop_across_frames`
opens the actual App and checks successive captures. It does not replace observing
the native compositor or comparing recorded frames. A separate Settings-window
regression checks that dragging the modal background cannot trigger the undimmed
control preview: using the context's global dragged widget ID caused that bug.

## 3. Working a bug through with a tester

How the bugs of the October 2026 test rounds were found when one person used the app and an agent
read what it did. The tester reports in their own words ("it lags", "it hangs", "something
flashed"); the trace and a recording say where.

1. **Every run on a trace of its own.** Start the app with `--trace` into a numbered file
   (`trace-41.log`, then `trace-42.log`) and say which number is running, so a report and its
   trace stay together. A test build can carry a small start script that picks the next number.
   Restart only when the tester agrees: a running project may have changes they want.
2. **Ask what they did and roughly when.** The last `action` lines show what the window ran; a
   tester's "I closed it with Don't save" finds its place among them.
3. **Read process by process.** Tell each process id apart by a line only it writes: a plug-in
   host's start with `host up`, the window by its `frames:` lines (its first line can be another
   one). The last line of each says where it stopped. Then look for gaps in time
   within one process.
4. **Ask for a recording** when the bug is something seen (a flash, a jump, a late redraw), and
   read it as in part 2: the frames where the picture changes most, as a contact sheet.
5. **Fix, then have the tester repeat the same steps** on a new build and a new trace, and ask
   what they saw. The line that showed the bug is gone, or a line added for it says how long the
   step takes now; for something seen, a new recording shows it. A missing line alone proves
   nothing: the run may not have reached the failing step.

What told the causes apart:

| The tester said | The trace showed | The cause |
|---|---|---|
| The window hangs on quitting without saving | The window's `frames:` lines stop; the hosts unload one by one; one host prints nothing for 16 s, then a burst of `ara` lines and its `Unloaded` | The window waited on each plug-in in turn while an ARA plug-in finished an analysis on its host's main thread |
| Turning a knob lags | A `slow engine update` (a new graph, 60 to 80 ms) for every step of the drag | The change took a new graph rather than a message to the playing engine |
| It is sluggish while nothing moves | `frames:` at 75 or more a second at rest | A view asked for a frame on every tiny change (the meters, below hearing) |
| The plug-in's editor stalls | The host's calls into the plug-in taking seconds, at a steady interval | The host stored the plug-in's whole state on the thread its editor runs on |
| Something flashed | Nothing; the recording showed the start panel for two frames before the window closed | The dialog was taken down one frame before the window was gone |

Lines that simply stop do not say whether a process is waiting, busy or gone: a trace records
events, not a process's end, and a crash or an exit stops it too. While the bug is still on screen,
look at the processes first: in PowerShell
`Get-Process suhina* | Select-Object Id, ProcessName, CPU, Responding` (`Responding` is false for
a window Windows sees as hung) or `ps` elsewhere, and how its processor time moves over a few
seconds (busy, or waiting or idle). A line on the other side (`host gets Unload` with no
`host unloaded`, or the window's frames ceasing) then points at who may wait for whom; confirm it
in the code that sends and waits before calling it the cause. Ask the tester not to end the
process before you have looked.

## When to take a trace point out

Keep trace points. Take one out only when it is noisy and no longer tells anything, and say so
in the commit. The ones added for the Melodyne bugs of October 2026 stay until the maintainer
asks for them to go.
