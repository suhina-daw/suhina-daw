---
description: How Suhina hosts plug-ins in detail - host processes and instances, joint round trips, events in a block, the deadline and real-time priority, state, formats including Audio Units, VST2 projects, scanning, editors, the generated parameter panel and its Configure dialog, plug-ins in groups, latency, output changes and stopping instruments
read_when: plug-in host process, hosting choice, plugin-hosting.json, joint round trip, deadline, late blocks, real-time priority, rtkit, MMCSS, plug-in state, VST2 replacement, scanning, scan worker, plug-in editor, embedded editor, Device view, generated parameter panel, Configure, hidden parameters, plug-in latency, retained instances, output change, stop fade, 32-bit plug-ins, bridge, Audio Unit, AUv3, preset file, fxp, SerumPreset, drop a preset
type: spec
status: current
last_verified: 2027-01-02
covers:
  - crates/plugins/**
  - crates/plugin-host/**
  - crates/ipc/src/denormals.rs
  - crates/realtime/**
  - crates/engine/src/plugin.rs
  - crates/engine/src/plugin_params.rs
  - crates/session/src/rack.rs
  - crates/session/src/rack/offline.rs
  - crates/session/src/devices.rs
  - crates/ui/src/detail/detail_view/model.rs
  - crates/ui/src/detail/detail_view/configure.rs
  - crates/ui/src/app/plugin_configure_dialog.rs
  - apps/suhina-cli/src/cmd/plugin.rs
---

# Plug-in hosting

How the decisions of [ADR 0006](../decisions/0006-plug-in-hosting.md) behave. The messages, the
shared memory and the version history are in [the plug-in protocol](plugin-protocol.md). Own
design; how other hosts do it is in the ADR's Context.

## Processes and instances

An audio processor with no input buses receives a null `ProcessData.inputs` pointer,
including zero-frame parameter flushes. An empty Rust vector's non-null sentinel is
not passed across this boundary. A local installed-instrument check demonstrated that
the sentinel crashes processing, while null permits processing and state round-trips;
the built-in test processor covers the same inputless case without external software.

a host process runs any number of instances, each loaded and unloaded on its own
under a number the engine gives it, with its own link (shared memory and doorbells) and its
own audio thread; the host's main thread serves every instance's callbacks and editors, and
several editors may be open at once. A VST3 module is loaded once per process however many
instances use it, so `InitDll`/`ModuleEntry` and `ExitDll`/`ModuleExit` run once (`clack-host`
does the same for a CLAP entry's `init`/`deinit`). An instance whose audio thread does not
stop when it is unloaded is stuck in the plug-in and is left as it is, so the others go on.
An unloaded instance's audio stops and the engine gets its answer before its editor closes:
the host takes the editor down and releases the plug-in from its main loop afterwards, as an
editor embedded in the engine's window sends that window messages while it goes, which the
engine answers only once it stops waiting. The engine waits for an unload at most
10 s (or the launch timeout, when shorter); a process that has not answered by then is stuck
in the plug-in's teardown and is ended, so a closed project or a removed plug-in never holds
up the window, and a restart then loads into a new process.
On the engine side, `Launch::group` names the process an instance starts in: instances with
the same host executable and group share the process a registry in `crates/plugins` keeps
while any of them lives; `None` is a process of its own. Requests from the instances are
taken in turn, and replies are matched by their `op` and instance. Each group counts the
processes started for it (its generation): when an instance is restarted because the
process died, does not answer, or this instance hung in it, the process is ended and a new
one started, and the instances loaded into the old one report *crashed* until their own
restart loads them into the new one (never a second new one). A restart of a healthy
instance unloads and loads it again in the same process. The last instance to go ends the
process. The hosting choice per plug-in (`Hosting`: `binary`, the default, `instance` or
`vendor`) is kept in `plugin-hosting.json` in the settings folder; `library::group_for`
turns it into the group: `file:<path>` (every plug-in in one file or shell together),
`vendor:<name>` (the file's group when the vendor is unknown) or none. An ARA plug-in is
never hosted alone: `instance` is refused for it and read as the file's group
([ADR 0033](../decisions/0033-ara-hosting.md) decision 2).

## One round trip for consecutive plug-ins (#108)

A block may name
instances of the same process to run after the link's own (`Link::send_joint`, up to 63;
the engine sends at most 16 plug-ins a block). The host keeps each instance's audio
processing (its started CLAP processor or VST3 processor with its buffers) behind a lock of
its own while the instance's audio thread serves, by instance number
(`crates/plugin-host/src/audio.rs`), so the audio thread that has the block runs the
followers in turn, in place, each with the block's events, and answers once. A thread
holds one lock at a time, so two threads running each other's instances never wait on each
other; a follower that is gone passes the sound through. In a chain, the plug-ins after a
plug-in that are enabled, run in the same process (the same generation: generations come
from one counter for every group, so they tell processes apart) and can take part now
(`PluginProcessor::joint`: no block of their own still out, no releases waiting to be sent)
follow it; a disabled plug-in is passed over, a built-in device or any other plug-in ends
the run. Each follower counts the block as its own (`PluginProcessor::followed`): a block
that is late or refused is a miss for every plug-in in it (the sound passes, an instrument
is silent, as when each misses alone), counts against each one's *hung* count, and a refused
block's releases wait in each. A hang anywhere in the block so makes every plug-in of it
*hung*, as the engine cannot tell which one is stuck; the process is restarted either way.
A plug-in with parameter events in the block (#109) runs on its own, and ends the run: a
joint block carries one event list, which every plug-in in it is given, so one plug-in's
values would reach the others. For the same reason a plug-in told another song than the
first one ends the run: the song travels in that event list, so a follower after a plug-in
with latency would hear the first one's song, not the song of the sound it gets (*Events in
a block* below); plug-ins with no latency between them hear the same song and still share
one round trip. An instance restarted for a latency change (#110) serves
under the same number again, so blocks go on naming it.
The output is the same, sample for sample, as one round trip each.

## Events in a block

each block carries up to 1024 events (note on and off, MIDI controller, pitch
bend, channel pressure, identified-note expression, parameter value) as fixed 16-byte records
with their frame (`crates/ipc/src/events.rs`; the block's followers too, *One round trip* above);
the host reads them into a list made beforehand, so neither side allocates.
An `Expression` event carries one dimension of an identified note (pitch in semitones,
pressure or timbre 0 to 1), and the record's note field is the host note id its note-on was
given, so a voice can be addressed among several on a key. The Faust host applies it to that
voice; the VST3, CLAP, AU and VST2 hosts ignore it until their note-expression adapters (#927).
Two more kinds carry the song: `Transport` (playing, position in samples) and `Tempo`, sent
with every block to a plug-in that follows the song (one loaded with an ARA document,
[ADR 0033](../decisions/0033-ara-hosting.md)), which a VST3 host puts in the block's process context.
The song a plug-in is told is the song of the sound it gets: as late as the latency of the
devices before it in its chain and its chain's input delay (a bus or a return hears its
sources as late as the latest of them, the main channel the whole mix as late as its latest
path), so a plug-in that follows the song (a tempo-synced volume shape, an arpeggiator) lines up
with what it hears after a linear-phase EQ or a look-ahead device. A plug-in inside a device
group adds the devices before it in its branch to the delay before the group; a branch beside
it does not. The engine keeps the song as each recent block started (`SongHistory`), and the
song that late is read from the block that played then: a loop's wrap, a jump, a tempo or time
signature change reach a delayed plug-in when its sound does, with the bar, tempo and signature
of that moment. The history covers the full two-second compensation horizon even with
one-frame blocks. Only priming before the first processed frame steps the initial song back;
supported delays do not lose transport changes. Graphs exceeding the cumulative limit are
rejected with an error; see the [PDC timing contract](plugin-delay-compensation.md) for the
storage bound and failed-update behaviour. While the transport is stopped the position is not
moved.
A VST3 host hands notes to `process` as an `IEventList` on event bus 0, and controllers,
pitch bend and channel pressure (aftertouch, #812) as parameter changes at their frame
through the plug-in's `IMidiMapping` for the event's own channel (the other fifteen channels
are asked, when the plug-in is started, only of a plug-in that maps pitch bend on the first, so
a plug-in that takes no MIDI controllers is never asked about another channel; a channel it maps
nothing for moves nothing, never the first channel's parameter, as one note's bend would
otherwise bend every note: [MPE › Plug-in boundaries](mpe.md#plug-in-boundaries)), and gives the latest value of each to the edit
controller as well (`setParamNormalized`, on the main thread between messages), so the
plug-in's editor shows a wheel moved on the hardware; a CLAP host sends note events to note port 0 and
controllers, bend and channel pressure as MIDI messages, and gives a plug-in without audio
inputs (an instrument) no input port. A parameter event (automation) reaches a VST3
processor as a parameter change at its frame and a CLAP plug-in as a parameter event at its
frame.
the engine sends them. A plug-in slot plans each block's parameter events
before any of the block runs (`crates/engine/src/plugin_params.rs`): the values the project
sets on the device (`Device::params`, by parameter id, in the plug-in's own range) at the
start of the first blocks a processor runs and again after a restart, over the state it
loaded; a value `device.setParam` sets while it plays, at the start of the next block
(the same parameter message as a built-in device's, ADR 0005); and, while the transport
runs, each automation lane's value at the block's first frame, at each point inside it and
every 64 frames while it moves (a VST3 plug-in ramps between them, a CLAP plug-in steps).
The lanes follow the same delayed input timeline as the song position. A historical loop,
seek or play/stop boundary can split their block into several spans; each parameter event
keeps its offset in the block and then in the sub-block handed to the plug-in. Set and manual
values still go once, at the next block's start. Before another historical span, each lane
also sends the preceding span's final value, preserving a jump between adjacent samples
for VST3 interpolation. Before arrangement zero, lanes hold the
value at zero. See [PDC](plugin-delay-compensation.md) for the common contract and limits.
Only a switch (one step) or a list of choices holds each point's value until the next
point; any other parameter, one the plug-in lists with steps too (a cutoff knob in 1024
steps), moves along the line and the plug-in plays the step it is on (#1482,
[automation](automation.md)).
The slot hands each span it runs its share through `PluginProcessor::automate`, and the
session's processor merges them with the notes in frame order, a value before a note at
the same frame; a block the host could not take carries the latest value of each
parameter to the next. Nothing allocates on the audio thread: each slot has room for 512
events a block. After set and manual values, required starts of historical spans take
priority over intermediate lane points and boundary holds; overload retains the limits
described in [PDC](plugin-delay-compensation.md). A parameter value that reaches the processor from the engine (a panel
set, an automation lane) also goes to the edit controller on the main thread
(`setParamNormalized`: the same call a MIDI controller's mapped parameter gets, #812),
so the plug-in's editor follows the sound; and the host reports what was changed in its
editor back (`param_changed`, #828; each one wakes the window, so its lane and panel follow at once, #1205), so the session keeps
the project's values in step with it — no undo step of its own, and a change since the
last save. The VST3 host keeps the source of each queued value. Only a change from the
plug-in's editor (`performEdit`) goes back as an edit. Otherwise a value Suhina set earlier
could overwrite a newer setting on restart. When Suhina sets a control, the host and session
discard older edits still waiting for that control, keeping later edits and changes to other
controls. An editor change to a parameter an enabled lane
plays turns the lane off as one undo step, unless it is a value the lane sent
(#1205, [automation](automation.md#a-manual-change-turns-the-lane-off)).
While the transport is stopped, a lane sends its value at the playhead when the playhead moves
or the lane changes, so the editor follows it stopped too; a plug-in that starts keeps the state
it was given until then, so opening a project changes nothing in it. For automation lanes the host also names any value of a parameter in the plug-in's own
words (`get_param_texts`, [the protocol](plugin-protocol.md)), in the background, without setting
it.

## Block sync and the deadline

The engine signals the host, the host processes and signals
back. Primitives: a futex in the shared memory on Linux; duplicated auto-reset events on
Windows, waited on together with a high-resolution waitable timer that wakes the wait 1 ms
before the deadline, the rest spent yielding, so a miss ends on time and not on the system
timer's next 15.6 ms tick (#211).

On macOS 14.4 and later both sides use Apple's
[shared address waits](https://github.com/apple-oss-distributions/libplatform/blob/main/include/os/os_sync_wait_on_address.h).
Opening the link looks up `os_sync_wait_on_address_with_timeout` and
`os_sync_wake_by_address_all` together. After a short spin the kernel compares the shared
32-bit word and waits only if it still has the expected value. This covers a reply that
arrives just before the wait. The timeout is the remaining time in nanoseconds on the
Mach absolute clock. After a wake, interruption or timeout the caller checks the word
and deadline again. Each side can wake the other as soon as its work is ready.

If either function is missing or the system refuses a wait, the fallback spins for up
to 40 µs and sleeps for up to 250 µs at a time. Scheduling can delay the wake. Yielding
alone kept the thread runnable and led to scheduler demotion on an M3 under load.

The host's audio thread runs at the engine's real-time priority (MMCSS "Pro Audio" on Windows;
`SCHED_FIFO` on macOS). The engine waits at most the rest of the block's time.
On a miss it outputs the plug-in's input (an effect) or silence (an instrument) for that block
and counts the miss. Repeated unanswered requests, a dead process or an unanswered ping mark the plug-in
*crashed* or *hung*; the engine kills the process and offers a restart. A *hung* plug-in is
given 5 s (`HUNG_GRACE` in `crates/session/src/rack.rs`) to answer again before the session
gives up on it, since `HUNG_AFTER` blocks are only about 21 ms at 32 frames and a plug-in that
reloads its engine (an emulator after a ROM change) stalls longer and then keeps up. The grace
counts only time without a single answer: a host that answers between two looks at its health
(every 250 ms) and stalls again gets a new grace, told by the count of blocks it has answered
(`Plugin::answered`), and a restarted plug-in starts without the old process's. Offline renders wait
without a deadline (with a long timeout), so they run as fast as the plug-in allows; a block
left unanswered there says whether the process died (the plug-in crashed) or is still stuck.
The host's audio threads and the desktop app's render thread take their priority
from `suhina-realtime`, which says what each system gives. **Windows:** MMCSS "Pro Audio"
(`audio_thread_priority`, MPL-2.0), which also bounds a thread's share of a core;
`THREAD_PRIORITY_HIGHEST` only where MMCSS refuses. **Linux:** `SCHED_FIFO` at priority 10
set directly where the user has real-time rights (`rtprio`, the `audio` group); otherwise
rtkit over the system D-Bus (`zbus`, pure Rust, so nothing to install or ship), which grants
`SCHED_RR` at 10 or its ceiling when lower, after `RLIMIT_RTTIME` is set within rtkit's
maximum as it requires; otherwise the highest normal priority, and otherwise the normal one.
Priority 10 keeps the sound server's own threads (PipeWire, JACK) above the ones feeding
them. The D-Bus exchange runs on a helper thread with a 2 s limit, so a system bus that never
answers costs no more. rtkit's grant comes with a limit the kernel enforces: a real-time
thread that runs `RLIMIT_RTTIME` (200 ms by default) without waiting ends its process. The
render thread tells `RealTime` when it waits and how long each block took: it rests 50 µs
after an eighth of the limit without waiting (a device that drains faster than it plays, a
project too heavy to render in time), and leaves real-time scheduling for good when one
block alone takes a quarter of it, so an overloaded project drops out instead of ending
Suhina. The hosts' audio threads wait for every block, so only a plug-in stuck in one block
that long hits the limit, and the host process ending is then a crash the engine already
reports and restarts. **macOS:** `SCHED_FIFO` at 47, the top of the range the kernel gives an
ordinary user's process (`thread-priority`); otherwise the highest normal priority. This is
the class that keeps AUv3's second process boundary inside the deadline: with a 128-frame
buffer and Mighty Synth, 116 blocks in a four-second run missed (an instrument's block is
silence, heard as crackle) before the change and 0 to 3 after it, usually none, while the
host's own part of a block had a p99 under 0.3 ms. What a priority alone did not get: macOS
refuses QoS on a thread whose priority another call has already raised (set the class first);
the user-interactive class alone did not keep a waiting thread off the efficiency cores; and
the time-constraint policy (`THREAD_TIME_CONSTRAINT_POLICY`) on a thread that waits by
yielding defers its work to the policy's period — 81 % of blocks late in the same bench — and
with the napped wait in place it still had long tails here. The audio workgroup is still to
come (#1511).
Nothing fails over it: when real-time scheduling is refused the first stream in a process
adds a notice (the app shows it, `suhina-cli play` prints it), and the hosts' threads, which
ask the same system, play on silently. `SUHINA_NO_REALTIME=1` turns it off, to compare.

The hosts' audio threads run every plug-in block with subnormal numbers flushed to zero (#1258,
`crates/ipc/src/denormals.rs`, re-exported by `crates/plugin-host/src/denormals.rs`; the same
safe helper is used by native devices such as the Violin, Viola, Cello and Double Bass). On x86_64 that is MXCSR's flush-to-zero bit, and its
denormals-are-zero bit where the processor has one: the `MXCSR_MASK` that `fxsave` stores says
so, since `ldmxcsr` faults on a bit the processor lacks. On aarch64 it is FPCR's FZ bit, and
elsewhere nothing changes. Without it, a plug-in whose filters, delays or reverb tails decay
below the smallest normal float computes with subnormal numbers, many times slower, and feedback
can hold it there while its input is silent: its host process keeps a core busy and its blocks
come back late. Each Suhina host audio thread sets the mode when it starts and again before each
instance's part of a block, because a plug-in may change it while it runs. These Suhina-owned
threads run nothing else, so the mode is never put back there. The host's main thread keeps the
default mode, and so do the threads plug-ins start from it. The four bowed-string devices apply
the same helper on their audio thread before processing; at the native-device export boundary
(`crates/plugin-host/src/exports`) the adapter saves the incoming mode and restores it after the
block, since an exported device runs inside another host's audio thread. Other Suhina devices
rely on `crates/dsp` flooring filter state at `DENORMAL_FLOOR` and software state floors.

A late reply resets the hang counter when the next request is accepted: missing
an audio deadline does not mean the host stopped answering. Superseded starts
after a rate change are unloaded off the session thread, like accepted instances.

With measured render lead, the engine counts complete device periods in the queue and the
time left until the next take, one period after the last callback (#1494). When the next take
needs several more blocks, each gets its share of the remaining time by frame count. Before
the first callback or when the next one is overdue, that share is zero.

The engine normally reserves 3 ms of this total for finishing the mix and scheduling. It
always leaves the plug-ins at least 80 % of this block's share of the time until the next
take. The half-batch minimum still applies. With a track armed, the queue can empty on
every take. At 48 kHz with 128 frames, a block starting immediately then gets 2.13 ms of
the 2.67 ms period before any bus shares. One downstream bus with a plug-in, including
Main, leaves the track 1.60 ms. A later start leaves less time until the half-batch
minimum applies. This changes neither the queue depth nor delay compensation.

The 0.53 ms left in the immediate-start example must cover the remaining mix and any
early callback (#1497). A late plug-in can use up its entire share. If the rest of the
work takes longer than the time left, the device can run out of audio. Compare device
and input underruns alongside late plug-in blocks in the audio trace.

For the relationship between the device period and real-time work, see Apple's
[Understanding Audio Workgroups](https://developer.apple.com/documentation/audiotoolbox/understanding-audio-workgroups)
and Ardour's [Core Audio backend](https://github.com/Ardour/ardour/blob/060b6c53ff2607c1940042a85ad65bcbd22e5c3f/libs/backends/coreaudio/coreaudio_backend.cc#L1348-L1461)
and [thread scheduling](https://github.com/Ardour/ardour/blob/060b6c53ff2607c1940042a85ad65bcbd22e5c3f/libs/pbd/pthread_utils.cc#L465-L528).
Suhina sets its own 80 % share for waiting on out-of-process plug-ins.

All internal chunks of the batch share that absolute deadline. The 1024-frame internal limit must neither
cap a short processing burst while queued audio covers it nor renew the time allowed
for a hanging processor. Sustained overload still exhausts the queue and misses its
deadline; extra processing time does not add buffered audio or latency. Playback keeps four engine blocks
queued (or a device period and a block, whichever is larger); armed tracks keep
their shallower queue. Without measured lead the deadline is 60 % of a block's
playing time for all of a block's plug-ins together, one after another, so it depends on
the block: the audio output renders the engine in blocks of its own ahead of the device into a
ring, rather than in the device's buffers, after a driver that gave 3 ms buffers left 25
plug-ins 30 to 50 % of their blocks late (notes dropped, "stopped answering"). The block is
the buffer size the user chooses (Settings › Audio, `audio.setOutput`: 64 … 4096 frames,
rounded to a size the driver allows; 1024 when none is chosen), so the deadline follows that
choice: a smaller buffer is quicker to answer a key and leaves the plug-ins less time.
Ordinary playback keeps four blocks queued; armed input keeps its shorter queue.
The half-batch minimum and queued-period budget above retain the room needed by
plug-ins at small device buffers without capping a queue-covered batch at one block. The
driver is never asked for a size outside the buffer range it declared: a range holding no size
the engine renders in leaves the driver its own, with a notice that says which size plays.
With ASIO and WASAPI exclusive mode the device's buffer is that size too; WASAPI shared mode
keeps the period Windows gives it, and the ring holds a device buffer and a block when the
device takes more than a block at once. WASAPI offers sizes up to 2048 frames: past that a
shared stream only gains latency, and interfaces refuse such an exclusive period (N48). Where the device's buffer is not Suhina's to set, the
Settings row says *Engine block*, since the number is the engine's block and not the device's
buffer. The session counts each plug-in's blocks and late blocks
(`device.plugin`: `blocks`, `late_blocks`, `longest_us`, `no_time`, `longest_process_us`,
`average_process_us`), and the device panel shows the share. Even so the sum of 25 plug-ins' times (a heavy synth up to 9 ms a block)
passed the budget on half the blocks, so the chains no chain plays into now run their
plug-ins *at the same time*: every chain hands its block to its first plug-in
(`Link::send_with_events`, `PluginProcessor::send`); then the engine looks at the chains
whose blocks are out in turn (`Link::wait_answered`, `PluginProcessor::poll`), takes each
answer as it comes (`Link::wait`, `PluginProcessor::wait`) and runs that chain on to its
next plug-in at once, while the others are still out, until every chain is done (#151); a
bus or a return runs as soon as the chains that play into it (through their output or a send)
are done, in the same loop, its plug-ins' blocks out with the others', and Main last, once
every other chain is (#1261): a late track holds up only the buses it plays into. What a done
chain adds to its bus, its returns, the output and the cue bus is staged first and added in
chain order, so which plug-in answered first never changes a sum and offline renders stay bit
for bit as before. A chain with buses with plug-ins after it has its plug-ins waited for a
quarter of the block's time (from its start to the deadline) sooner per bus level, at most
three, so those buses have the rest when one of its plug-ins is late; without bus plug-ins
(a bus whose plug-ins are all switched off counts as one without, since it sends no block)
the deadline is as before. The quarter is a first value, to be set by measurement. The budget is then set by the slowest chain,
not the sum: the same project went from 30 to 50 % of blocks late to none, the longest
wait 6 ms. (Until #151 the chains went a stage at a time, every chain waiting for every
chain's answer before any went on, so a chain waited once per plug-in for the slowest
plug-in of that stage elsewhere: measured with three chains of three plug-ins whose heavy
one, 3 ms a block, is at another place in each, see *Measurements*.) While no answer is in,
the render thread sleeps until any of the plug-ins it waits for answers, or the earliest of
their deadlines (`suhina_ipc::wait_any`, #1256): on Windows on their links' events together
(63 at a time; with more, a millisecond at a time, so the others are looked at that often)
and a high-resolution timer, yielding only in the last millisecond, so a late plug-in no
longer keeps the render thread spinning for the whole wait (without that timer, on Windows 10
before 1803, on the events with their own timeout, cut a tick short, and with more than 63
links a millisecond at a time, which may end on the system timer's next tick); on Linux and macOS on the first
link still out, as a single link waits, which an answer on another link does not wake: on
Linux and macOS with several links out, the kernel address wait lasts at most 100 µs
(`RECHECK`) before checking all links again. The macOS polling fallback rechecks all
links after each nap. A plug-in the engine cannot watch (a
stand-in in tests) is waited on for at most 50 µs at a time (`ANSWER_SLICE`), and the others
looked at again. A wait that Windows refuses (`WAIT_FAILED`) falls back to the event's own,
coarser timeout instead of returning at once (a wait over several links on the first link's
event, a millisecond at a time, so the others are still looked at), and
`suhina_ipc::a_wait_failed` says it happened. A chain whose plug-in has not answered by the deadline misses that block, as before;
the others are not held up by it. An offline render gives each block out `OFFLINE_TIMEOUT`
from when it went. `longest_us` is each plug-in's longest round trip, timed from the block's
hand-over, since the engine may look at other chains before it takes an answer.
`longest_process_us` and `average_process_us` are the plug-in's own processing time: the host's
audio thread reads the clock around each instance's part of a block (its own and each follower's
in a joint block) and hands the times back with the answer (`suhina_ipc::Laps`,
`Link::process_us`, `Link::follower_process_us`; region version 4,
[plug-in protocol](plugin-protocol.md)). A follower's time reaches it through the engine
(`PluginProcessor::follower_process_us`, `followed_process_us`); a block given up on gives its
times once its late answer is in, before the plug-in's next block goes. Beside the round trip
it tells a slow plug-in from a host that woke late (#1262, [debugging](../debugging.md) ›
Audio dropouts). A plug-in still at a block it was late with (one whose answer
came after its deadline, as when a synthesizer takes longer over the notes of a start or a
stop's all-notes-off) is waited for like an answer: its chain hands it the next block as
soon as it is done (`PluginProcessor::ready`, `PluginAudio::ready`, `Link::wait_ready`),
while the other chains go on, and only until that block's deadline (#506). Only a plug-in
late with the block before alone is waited for; one that has not answered several in a row
(hung, or far behind) is not. After repeated misses, readiness lets the chain attempt a
send immediately, and no recovery watch is offered to the scheduler. The link refuses
the send until the old answer arrives; downstream devices and buses keep their block
budget. A later answer still permits the next send and resets the miss count.
With render threads ([render threads](render-threads.md)), every
chain but Main's may run on a render worker, plug-in chains too (#1507, ADR 0038 › 4): a worker
runs the chains it holds the same way, each on to its next plug-in as soon as the one before
answers, waiting for all their plug-ins together, until each block's deadline. Inside a chain,
the branches of a device group send their plug-ins the block at the same time, and the group goes
on with each branch as its plug-in answers, so it takes as long as its slowest branch. Each
nesting level yields the outstanding leaf plug-ins to the chain scheduler, so a nested group
does not hold up its sibling branches or another chain. A device after the group runs only
once all the group's branches have finished; their delays and sum are applied once, in branch
order. Each plug-in's time counts from the block's start: a plug-in whose input is ready is sent at once, and
its deadline is the block's, not a share left over by the plug-in before it. Measured with `measure_quick_play_and_stop` (see
*Measurements*): an instrument that took longer than a whole block over each press of play or
stop lost two blocks a press, the late one and the next, refused, with the notes it
brought; it now loses the late one only. A host still busy when the deadline comes refuses
the block (`Sent::Refused`): the round trip is one miss and the block is lost to the
plug-in, so an effect passes the sound through and an instrument is silent for that block,
as when it misses its deadline. The chain does not
try it again through `process`, which would count it a second time and make a slow host
*hung* after 16 round trips instead of 32 (#188). An offline render waits for the busy
host, up to `OFFLINE_TIMEOUT` (`PluginProcessor::send`'s patience, `Link::wait_ready`),
so no block of a render is lost to it. Misses count per round trip: a block is one, or
two when its events fill the chain's queue. `Sent::Unsupported` is for processors that do
not split a block, which run it with `process`. A restarted plug-in reads as running at
once (`Plugin::health` keeps what it found last, and a restart sets that), not as the
instance it replaced.

## State

The host pulls each plug-in's state on save and periodically;
the saved project keeps it in `Device::state` (a VST3 controller's in an extension), and the
open project keeps what it was opened with, so reading it is neither a change nor an undo
step (a state that changed in the editor since the last save still makes the project
unsaved, [ADR 0010](../decisions/0010-project-files.md) decision 7). A restart loads the last state and keeps the latency
the chain was compensated for. `project.save` asks every running plug-in for its state as it
is then, each on a thread of its own, waits at most a second for the answers (the last state
read stands in for one that has not answered) and writes that, with the last state of
stopped ones
([ADR 0010](../decisions/0010-project-files.md)).
A render from an open project (`project_render`) reads the states the same way
(`Session::project_as_heard`, which the save uses too) and starts its own offline instances
with them, so it plays what is heard, edits made in an editor since the project was opened
included (#363). The running instances are only asked for their state: the render's
instances are separate host processes, as for any offline render. An export from the app
gathers the same states over its window's frames, never waited for on its thread
(`Session::gather_export_data`): the round of reads is its own ledger, so a project stopped
mid-read takes the instances and not the answers, the deadline settles what did not answer
by name, and a cancelled export's late replies start nothing. Replies are consumed while
the round's ledger is still installed, including replies from detached instances. A failed
state read also names the plug-in before falling back. These warnings travel with the
export result, even when another tab is active. Attached MCP exports use the same frame
gather, including exports in batches; only one gather can own a project's reads at a time.

### Preset files

`device.loadPreset` (`track`, `device`, `path`) hands a preset file to a running plug-in as its
state. Which files a device reads follows its format:

| Device | File | What is handed over |
|---|---|---|
| VST3 | `.vstpreset` | the file's component state, and its controller state when it has one |
| VST3 | a VST2 bank (`.fxb`) | the bank, as a VST3 that stands in for a VST2 plug-in reads it (*Handing over the state*) |
| VST3 | a VST2 program (`.fxp`) | a program's chunk as a bank of that one program, with the plug-in's id and version kept; a program of values as it is |
| VST2 | a program (`.fxp`) or a bank (`.fxb`) | the file as it is |
| CLAP | | refused: CLAP has no preset file Suhina reads yet |
| VST3 | `.SerumPreset` for the Serum 2 instrument | component and controller state (*Serum 2 presets*, below) |
| other matches | a plug-in-specific file | the file itself, to the editor's window on Windows |

- **A `.vstpreset` file** is the VST3 SDK's preset file (`vstpresetfile.h`, MIT), little-endian:
  `VST3`, the format version, the plug-in's class id as 32 ASCII hex digits, the offset of the
  chunk list; the chunks' bytes; then the list: `List`, the number of entries (at most 64 are
  read) and for each its four-byte id, its offset and its size. `Comp` is the component's state,
  `Cont` the controller's; `Prog` and `Info` are not read. A file whose class id is not the
  device's is refused before the plug-in hears of it: a preset saved from another plug-in.
- **What kind a file is** is read from its first bytes, never from its name.
- **The plug-in decides.** One that does not take the state keeps the one it had, and the
  command fails with what the host said (a VST3 plug-in given a VST2 program chunk, for one).
- **Limits:** a file of at most 64 MiB; the device must be running (one that is loading, crashed
  or missing is refused with that reason); a frozen track's devices are not changed.
- **As a new device.** `device.add` and `track.add` take such a file as their `preset`: they
  add the installed plug-in the file is for with the file's state as the state it starts on, in
  one undo step; an instrument replaces the track's instrument, as `device.addPlugin` does.
  The new device is named after the preset file (its file name without the extension), which its
  header shows; hovering its title says "Preset of <plug-in>". The plug-in's own name stays what
  finds it among the installed plug-ins.
  Dragging the file from the browser or the system's file manager to a track does this, and the
  desktop app then opens the plug-in's editor once it runs, whatever *Open editor when added* says
  (except for the instrument described under *Serum 2 presets*). A preset
  of a plug-in that is not installed is refused with its format and id.
- **Which plug-in opens it.** A `.vstpreset` opens in the VST3 with its class id. A VST2 program
  or bank opens in a VST3 that stands in for that VST2 plug-in (it names the id in
  `IPluginCompatibility`, or its class id is derived from it) and, where there is none, in the
  VST2 itself; a program of plain parameter values goes to the VST2 first, since its numbers
  follow that plug-in's own parameter list. When the same product has separate mono and stereo
  VST2 builds for that id, the stereo build comes first. An explicit choice in the
  [plug-in manager](plugin-manager.md) takes priority over both defaults.
- **Loading is not an undo step.** The plug-in's state changes as it does when the person turns a knob in
  its editor: the project becomes unsaved, and the state is saved with the project.
- **Finding the files** is the browser's job: `.fxp`, `.fxb` and `.vstpreset` files in a folder
  the person added are listed under Presets ([browser](browser.md)), and `library.info` reads
  from a file's first 48 bytes which plug-in it was saved from, as the id `plugin.list` gives.
  Over MCP `path` must be inside the server's read roots ([`mcp.md`](../mcp.md)).
- **Not built:** dropping a file onto a plug-in's device to load it there, choosing one
  program of a bank, listing a plug-in's own preset browser (no format lets a host read it),
  CLAP's preset-load extension, saving a preset file.

#### Serum 2 presets

For the Serum 2 VST3 instrument class in `suhina_plugins::preset_file::OWN`, convert
`.SerumPreset` to a pair of VST3 states before adding a device or changing a running one.
The browser, desktop and MCP use the same commands. Loading needs no editor, file drop or
pointer movement. The normal desktop preference for opening an added instrument still applies.
An invalid file fails before changing the project. A refusal from a running instrument is
reported by `device.loadPreset`. A new device reports a refusal through `device.plugin`.

- The container starts with `XferJson` and a zero byte, then a little-endian 64-bit length
  and that many bytes of JSON metadata. Next come two little-endian 32-bit words (decoded
  length and encoding 2) and one Zstandard frame containing a definite-length CBOR map.
  Check the file type, lengths, encoding and optional MD5 checksum of the compressed data.
  Limit the header to 1 MiB, decoded data and decoder window to 64 MiB each, nesting to
  32 levels and a map to 4096 entries.
- Keep the preset's versions for the plug-in's own migration. In the processor map set
  `component` to `processor`, omit browser and panel fields, start the arpeggiator on clip
  zero if unspecified and replace a module's default parameter marker with an empty map.
  Preserve encoded sound values, including their floating-point widths and binary data.
- Give the controller its own `component`, product and version fields, preset name, author,
  description and macro and clip names. Leave out local paths, FX proxy assignments and
  MIDI controller mappings. Recompute lengths and checksums for both states.
- Sources: [container and state descriptions in serum2-preset-loader, README.md](https://github.com/wiillownet/serum2-preset-loader/blob/1603b40f12638322192238c5d680664d3095c2ca/README.md),
  [CBOR, RFC 8949](https://www.rfc-editor.org/rfc/rfc8949), and observation with Serum
  2.1.4 VST3 on Windows through the Suhina plug-in host. Passing the file unchanged or
  changing just its JSON header was refused. With separate processor and controller maps
  the instrument changed parameters and reported the selected name. Switching back to the
  first of three sounds reproduced its parameter values. Tests use synthetic data.

#### Presets only the plug-in reads

For other matches, including a different plug-in class chosen to open the extension,
Suhina hands the file to the plug-in as if dragged onto its window.

- **One step for the person.** `device.add` or `track.add` with the file as `preset`, which is
  what a drop on a track runs, adds the plug-in; as soon as it runs its editor opens and the file
  is handed over. `device.loadPreset` does the same for a running device, opening its editor when
  it is closed. The file waits in the rack by device (`Rack::hand_file`) and is forgotten when the
  device is removed, or the plug-in or its editor does not start.
- **How it is handed over** (`drop_file`, [protocol](plugin-protocol.md) version 24;
  `crates/plugin-host/src/window/file_drop.rs`). In the plug-in's own process the host finds the
  OLE drop target the view registered for its window, or for a window inside it, and calls it as
  a drag from the file manager does: `DragEnter` and `DragOver` with the shell's data object for
  the file, at the window's middle and then near its top, and `Drop` when the view answers that it
  takes it. No other window is involved. A refused file ends with `DragLeave`.
- **The pointer.** Those calls say where the file is, yet some views ask Windows where the pointer
  is instead and refuse the file while it is outside their window (seen with Serum 2: taken every
  time with the window under the pointer, refused every time with it elsewhere, 2026-12-23; the
  open-source VSTGUI library's `CDropTarget` works this way). When every view has refused the file,
  the host asks again with the pointer put on the window, and repeats that for the drop. The pointer
  is there only for as long as each call takes and then goes back, by as much as the person moved it
  meanwhile. A view that goes by the place it is given never has the pointer moved.
- **Windows only.** Windows has no documented call that returns a window's drop target; the host
  reads the window property OLE keeps it in (`OleDropTargetInterface`). Should that change, the
  plug-in is reported as taking no files and nothing else is affected. Elsewhere the commands say
  that the file is loaded in the plug-in's own window.
- **What is reported.** A window that takes no files, or not this one, is told in the status line;
  the plug-in stays on the track as it was. After a drop the plug-in reads the file on its own, and
  its new state is saved with the project like a change made in its editor. Suhina cannot see
  whether the plug-in could read the file.
- **`library.info`** gives such a file `format: "own"` with the plug-in's class id and name.

## Formats

CLAP first, then VST3, on the same boundary. CLAP goes through `clack-host`:
the instance stays on the host's main thread (with the plug-in's main-thread callbacks), the
started audio processor on its audio thread. Every audio port the plug-in declares gets a
buffer with the channels it declared (a plug-in may read them all, and one given fewer can
crash, #327). The host maps the link to the main ports by the same rule across formats
(`audio::feed_main` and `audio::collect_main` in `crates/plugin-host/src/audio.rs`).
A mono main input receives the average of the stereo pair, `(L + R) / 2`. Equal signals
keep their level, a signal on one side alone comes through at half amplitude, and opposite
signals of equal strength cancel. Channels 3 and 4 carry the [sidechain](sidechain.md#plug-in-buses)
and stay out of this average. Unused inputs receive silence. A wider main input repeats
the link's last channel, so a mono source reaches both sides of a stereo input. A wider link
repeats the last output channel, so a mono output reaches both sides of a stereo link.

Every format keeps a block's buffers in one
`planar::Planar` (buses × channels × the most frames a block has, allocated once, with the
channel pointer arrays VST3 and VST2 pass). CLAP and VST3 keep the parameter values waiting
for the next block in one `planar::ParamQueue`, which the audio thread takes from without
waiting for its lock, up to each format's limit per block; VST2 calls `setParameter` as the
value is set (`crates/plugin-host/src/planar.rs`, #764 › 10). A
plug-in is named `clap:<file>` or
`clap:<file>#<id>`; the only `unsafe` the host needs for it is opening the file. A CLAP gain
built into the host (`test:clap`, made with `clack-plugin`) lets the tests run the whole path
without a plug-in installed, and `test:clap-ports` has a rack's port layout (8-channel main
ports and stereo side ports); `SUHINA_TEST_CLAP` runs them against a real file too.
VST3 goes through the `vst3` bindings to the SDK: the component and controller on the main
thread (connected through their connection points, the controller given the component's
state; the host makes the messages and attribute lists they send each other,
`IHostApplication::createInstance` in `crates/plugin-host/src/vst3/message.rs`, without which
some plug-ins crash as soon as they are connected and others when given a state), `setProcessing` and `process` on the audio thread, the link on the main buses (by the rule above) and
separate buffers for auxiliary buses. A plug-in is named `vst3:<bundle or file>[#<class id>]`;
in a bundle, the executable is looked up per system: `Contents/<arch>-win/<name>` on Windows,
`Contents/<arch>-linux/<stem>.so` on Linux (`aarch64-linux` on 64-bit Arm, `x86_64-linux`
otherwise; `arch::LINUX_BUNDLE_FOLDER`; a bundle with code only in the other processor's
folder is read there, never loaded, and settled as built for that processor), and on macOS in `Contents/MacOS` (the file named
after the bundle without the extension, or else the first non-hidden file in the folder, as
the bundle format lets the executable be named anything). The module's entry is called the
same way per system, and it is optional: `InitDll`/`ExitDll` on Windows,
`ModuleEntry`/`ModuleExit` on Linux, `bundleEntry`/`bundleExit` on macOS, all called only
when the module exports them. On macOS the host makes the plug-in bundle a `CFBundle`
and passes its handle (`crates/plugin-host/src/vst3/bundle.rs`), released when the module
is; null stays where there is nothing to give (the plug-in is a bare file, or the path
will not read as UTF-8, or CoreFoundation will not make the bundle) and on the other
platforms (where the entry takes nothing or the library handle). A module may keep the
handle and read it later without a null check, so the null a bundle-less call passed has
been seen to crash one in its editor's open: Xfer's Serum 2 2.1.5 died on the main
thread inside its editor's first `createView`, before any callback reached the host
(#1223). The entry matters where modules build the plugin their class
information is read from in it, as DPF-built modules (Cardinal, plugdata) do on macOS:
answering a class query before the entry has run crashes them (a null dereference in the
module), which a scan would then report as a crash while loading.

the state handed to the engine is the component's. `test:vst3`, a gain with a separate
controller built into the host, plays the part of `test:clap`; `test:vst3-gate` is the same plug-in whose state reads alone honour the tests' state-read gate (`SUHINA_TEST_PLUGIN_STATE_GATE`), so a test that holds reads runs it in a host process of its own and no other test's reads are held; `test:vst3-late` has no parameters the first time it is asked for them, like a plug-in that lists them late; `test:vst3-announce` tells the host a gain as it loads. **Class ids** are written as
the SDK writes them (`moduleinfo.json`, the model): on Windows the first three fields of the
COM GUID layout are turned back into numbers, so the text matches across scanning, the
module's own description and imported projects.

Audio Units are the macOS format ([ADR 0041](../decisions/0041-audio-unit-hosting.md)). The
host loads an AUv2 named `au:<type>/<subtype>/<manufacturer>`, finds it through
`AudioComponentFindNext`, renders it through the same planar link with an input render
callback, and reads its latency, parameters and state from its AudioToolbox properties. An
AUv3 is named `au3:<type>/<subtype>/<manufacturer>`, instantiated with `AUAudioUnit`'s
asynchronous instantiation (asked to load out of process), and rendered through its render
block; its parameters come from the parameter tree, its state from `fullState`, and its editor
from the view controller of the same instance. The scanner asks
`suhina-plugin-host --scan-au` for every registered effect and instrument and lists each as an
`au:` entry, or an `au3:` one for an extension; the plug-in manager and the browser offer them,
and a project keeps the component triple. The processors a component is built for are read from
its bundle's own executable, and from the registry's configuration info when the bundle cannot
be found or read; a unit built only for another is marked *Wrong architecture* and never
loaded. The bundle that installs it is recorded for **Show in folder** when the component's
icon URL, its `.component` `Info.plist`, or `pluginkit` for an AUv3 names one, including when
the unit is *Wrong architecture*. Generators are instruments; AU MIDI processors are not
hosted, since the link carries no MIDI back to a following instrument. Every input bus is fed:
the main one the sound, the others the sidechain key from the link's third and fourth channels.
Every output bus is rendered, and the main one reaches the link. Each bus is offered the host's
planar float format at the link's two channels, at the channels the bus already reports, then at
one; the first it takes is used, and a bus that takes none is refused except an input bus that
reports no channels (an instrument or generator with no input side). Notes and controllers reach
instruments and music effects. Its AUv2 Cocoa view or AUv3 view controller opens in a resizable
window of the host's own, using the first published class that makes a view or the controller
the unit gives; parameters moved in the view go back to the session (through the unit's
listener or parameter tree, with a poll while an AUv2 view is open; an AUv3 reports a move in
its editor as the unit's own parameter automation events). A value the engine scheduled is not
reported back: the host keeps the engine's recent values and ignores an editor event that
matches one, and it ignores an editor's events for a parameter a lane is feeding, so a lane
keeps playing and the unit's editor cannot pull its old value back into the project. An AUv2
parameter the engine sets goes through `AUParameterSet`, so the unit's own editor listeners
hear it and the view follows automation as well as a move in the view. A parameter the unit
marks read-only, such as a meter, is not reported as a move. The unit's own modulation stays in
the unit instead of making every open knob and lane twitch. While the
engine holds a value it set against a preset or an older echo, a move of another parameter
still goes back. A move in an AUv3's editor takes over once the engine has stopped feeding the
parameter for a moment (its lane is off, or the transport stopped): a unit that reports no touch
gesture cannot be told from its own sync while a lane is playing, and the lane keeps the
parameter.
An AUv3 state load reads the parameter tree again, since a unit may change the parameters with
its state, and stops its audio thread while the watch the block uses is replaced. Transport,
tempo, beat, bar and loop are served through `kAudioUnitProperty_HostCallbacks` for AUv2 and
the musical context and transport blocks for AUv3, and a latency change restarts it for PDC.

Faust devices are a development tier of their own (ADR 0043, proposed): the host loads a `.dsp`
named `faust:<path>` with the pinned `faust` crate, compiles it with the Cranelift JIT (the
interpreter when the JIT refuses the program) when the instance loads (on the main thread, never
in the engine), and runs its `Dsp` on the audio thread through the same main-channel rule as a
plug-in. The program's UI tree becomes the instance's
parameters: a slider or number entry keeps its range, a button is a one-step parameter, a
bargraph is read-only. A parameter's id is a hash of its Faust path; the control thread writes
values into atomics, and the audio thread applies them at the start of a block. The state is a
versioned envelope of the source hash and the parameter values, so a state from another source is
refused. A program that fails to compile is a load error; a non-finite output sample is replaced
with zero. A program that declares `role "instrument"` runs one voice per note ([Faust
devices](faust-devices.md)); the first version has no editor. faust-rs is pinned to the revision
in `Cargo.toml`, and only `crates/plugin-host` depends on it.

## VST2 projects

When a project identifies a VST2 plug-in by id alone, the installed VST3 that declares it
replaces that plug-in gets its saved state. Without such a VST3, the scanned VST2
plug-in with the project's id runs through the VST2 host with its saved state
([ADR 0022](../decisions/0022-vst2-interface-description.md),
[the VST2 interface](plugin-vst2.md)); without that, a VST3 whose class id is derived from
its id. Without those either, a VST3 found by name or as a newer
version may stand in, or the device stays in the project as a *missing plug-in* with its state
intact, and the user can relink it by hand to a VST3 or CLAP version (ADR 0006 decision 8).

*Finding the replacement* (`crates/plugins/src/matching.rs`, `plugin.check`). A VST2 effect
added with a known input count of one or two keeps that count alongside its id. Playback,
rendering and the plug-in check require that VST2 id and input count. If the build is missing,
the device keeps its state until the build is available again.

For devices without a saved width, the catalog is searched in order of how sure the answer is:
the same id; an installed VST3 that declares it replaces the plug-in (`Compatibility` in
`moduleinfo.json`, or the module's `Plugin Compatibility Class`, which the scanner asks through
`IPluginCompatibility`); the scanned VST2 plug-in itself, by its id, when exactly one has it
(installation copies with identical name, vendor, version and features count as one, chosen
by stable path order, ignoring the channel words `mono` and `stereo`); a
VST3 whose class id is derived from the VST2 id by the SDK's convention (`VST`, the 4-byte id,
the first nine bytes of the name in lower case; the name part is not compared, as a project
keeps the name its host showed), which promises no state conversion: one answered a saved
chunk bank with yes and kept its own empty state (ADR 0006, Amendment: the VST2 itself
first); the same name once build words (`x64`, `64bit`, `.64`) and a
leading vendor name are set aside, or the name without its number when the installed
plug-in's version starts with that number (`Synth 5` finds a VST3 named `Synth` whose
version is 5.x and whose class id follows no convention); and last the nearest newer version
of the same name (`Synth` → `Synth 2`, `EQ 2` → `EQ 3`, and with the number inside
the name, `Suite 8 Imager` → `Suite 11 Imager`). The first four are expected to carry the state over (the third and fourth without a promise from the vendor);
for the last two the state is handed over and the plug-in decides, and the result says
which (`keeps_state`). Vendors declare their own older builds rather than older products:
an `EQ 3` module declares the VST2 builds of `EQ 3`, not `EQ 2`, which is why the name
steps exist.

*Handing over the state.* The importer keeps a VST2 plug-in's state as the standard VST2
bank (`CcnK`, the format the SDK's `vst2persistence` reads), and the host hands it to the
VST3 component's `setState` and mirrors it to the controller. A VST3 project's controller
state goes with the component's (`set_state` carries both) and is
restored after a restart. Parameter edits a VST3 made before it took the state (many tell the host
their default values as they load) are older than the state, so the host drops them and they do
not undo it with the first block. A plug-in that refuses the state runs with its defaults and the
caller is told (`offline::render_with_state`, `suhina-cli plugin run-device`). Measured on
a real project: two effects read their VST2 chunk banks (the output changes with the saved
settings); a third takes a parameter bank (`FxBk`) in `setState` without applying it. A
component that converts the state itself is authoritative: a newer synth that migrated its
predecessor's bank lost its sound when the host then queued the raw values over it. So the
host compares the component's own state (`getState`) before and after `setState`, and sets the
current program's value `i` to parameter id `i` only when the component refused the bank or
answered yes and left its state unchanged, and only when the VST3 class id is derived from
that bank's VST2 id and every required parameter id exists. With that the third plays with the
project's settings and the migrated synth keeps its own.
The values go to the controller (`setParamNormalized`) and to the processor through the
next block's parameter changes (`crates/plugin-host/src/vst3/params.rs`). A compatibility
declaration promises state conversion, not identical parameter numbering, so it does not
authorize this fallback.
A single program of values (`FxCk`, an `.fxp` file, from the CLI's `--state`) is set as
parameters the same way; a program chunk (`FPCh`) is refused, since the plug-in may answer
`setState` without reading it, and the caller is told (#1167;
[the VST2 interface](plugin-vst2.md) › State: chunks and banks).
A newer-version match gets a private host process, regardless of the installed plugin's
normal sharing setting. Both playback and offline rendering still try the saved state,
but a crash during that trial cannot terminate genuine instances of the replacement.

A name or newer-version match alone never authorizes copying numbered parameters. The
component may translate that state itself; if it refuses, the caller is told and the original
state remains in the project. A newer version of an EQ refuses its predecessor's state and
runs with its defaults. An
instrument found by the id convention plays a project's notes with its saved settings. A
synth's second version refuses the first version's state in every form tried: the bank, a
single program (`FPCh`, an `.fxp` file's contents) and the bare chunk; it opens the first
version's presets only from its own browser, so such a project plays with the defaults
until a way is found.

In a real project with 14 different VST2 plug-ins, 4 were found by the id
convention, 1 by name and 3 as newer versions; the other 5 exist on that machine only as
VST2.

## Scanning

runs in its own short-lived process with a timeout per plug-in, a cache keyed by
path, modification time and size, and a block list of plug-ins that crashed or hung. CLAP's
factory and VST3's `moduleinfo.json` are read without instantiating plug-ins where possible.
It looks in the system's standard folders (and, for CLAP, the folders in `CLAP_PATH`) plus
folders the user adds, so no setting is needed to find installed plug-ins. Audio Units are the
exception: macOS's registry is their source, and the standard Component folders are listed only
to switch that registry scan on and off (ADR 0041). Inside the Flatpak the system's folders
(`/usr/lib/clap`, `/usr/lib/vst3` and the others) are the runtime's, so the computer's own are
read under `/run/host`, which the Flatpak opens read only (ADR 0042 › 5). Implemented in
`suhina_plugins::scan` and `scan_pool` for CLAP and VST3:
- A VST3 bundle with a `moduleinfo.json` (JSON5) is read from it without loading anything.
Both ways note whether a plug-in supports ARA (an `ARA Main Factory Class` paired with it,
[ADR 0033](../decisions/0033-ara-hosting.md)).
- Everything else goes to a few long-lived `suhina-plugin-host --scan-worker` processes
(half the processor's threads, at most 4), each reading file after file. A worker that
crashes or hangs on a file is ended, the file is marked failed with the reason, and a new
worker takes the rest. With no files left a worker is ended at once: it has nothing to save, and a
normal exit would run the exit code of every plug-in it has loaded. Shells (files with many
plug-ins, such as a vendor's shell plug-in) go first and get 180 s, other files 30 s. The
Audio Unit registry answer is asked for on its own and gets 120 s, since asking every
component for its configuration can be slower than reading a file. If it does not answer, the
previous Audio Units stay and a failed `au:registry` row says so until the next scan.
- Measured on a Windows machine with 443 plug-in files: a process per file took 11.5 min and
timed the shells out; this takes 86 s and finds every plug-in (733). Starting a process
cost about a second there (antivirus checks each start), more than most plug-ins take to
load.
- A failure can be passing: a plug-in that waits on a lock another process of its vendor
holds (seen with a vendor's daily background sync) gives no factory or hangs, more often
when files load side by side. So the files that failed in the parallel pass are read once
more, one at a time, at the end of the same scan, and the second result is kept. A file
that still fails keeps its reason and is listed as failed; later plain scans try it again
while it is unchanged, one that hung at most once a day (a hang costs its whole timeout),
so a plug-in that always hangs slows one scan a day, not every start..
- Two results are settled: not read again while the file is unchanged, and not listed
among the failures. A file that loads and holds no audio plug-ins (a vendor's shell
bundle with no classes) is passed over; `plugin.list` with `ignored` lists it. A file
built only for another processor (an Intel-only plug-in on an Apple silicon Mac) is never
loaded: its executable's header (Mach-O, PE or ELF, `suhina_plugins::arch`) says so before
any load, and it is listed apart as `incompatible` with the processors it is built for.
The exception is a 32-bit Windows plug-in when the 32-bit host is installed: it is read
by that host's workers and listed like any other ([32-bit plug-ins on Windows](#32-bit-plug-ins-on-windows)),
and a file settled as `incompatible` before the 32-bit host was there is read again (and one
read through it, once it is gone).
The catalog (format 7) keeps when each file was last read; a catalog in format 2 is read
as it is. A catalog from before format 7 reads its VST2 files that hold plug-ins again, to learn
which effects are mono; one from before format 6 reads its `incompatible` VST3 entries again, so a
Linux bundle cached as built for another processor is settled with the current processor's
folder; format 5 clears the ambiguous VST3 ARA marks of format 4 and reads those files again;
one from before format 4 reads its VST3 plug-in files again for ARA support. A failure's
reason is kept to its first line (a loader can list every path it tried).
- A VST2 effect's features name its channels from the input count it declares
(`numInputs`): `mono` for one input, `stereo` for two, CLAP's words for them; an instrument,
or an effect of another width, gets neither. Some vendors install a plug-in's mono build as a
library of its own that reports the stereo one's name, sometimes even the same id.
When the same vendor, format, role and name have both a mono and a stereo build, lists show
`<name> (Mono)` and `<name> (Stereo)` (#1816). A lone build keeps its name. A VST3 sub-category
or CLAP feature can identify a build too. A plug-in supporting several widths, surround or
ambisonics keeps its plain name. `plugin.list` supplies the display name in `shown_name` and
the reported name in `name`. Projects, specs and owned marks keep their original names.
Adding by name alone prefers the stereo build of the same product when both are available.
A file spec or an exact display name selects that build.
- Each added folder is for one format (VST3, CLAP, VST2, or AU on macOS) or for every format
  Suhina hosts, and any folder, standard or added, can be switched off without removing it; its
  plug-ins leave the catalog with the next scan. A folder for every format takes `.clap` and `.vst3` files
(and `.vst` bundles on macOS); a plain library (`.dll`, `.so`) can be anything and loading it
runs its code, so those are taken from a VST2 folder only. A folder `CLAP_PATH` names is a folder for every
format, whatever its name. The standard Audio Unit Component folders are listed with the AU
format, and an added folder can be marked AU too; an AU folder is not walked: while one is on, a
scan asks the registry, and when every one is off the next scan drops its Audio Units.
- Plug-ins can be switched off (`plugin.setEnabled`, the plug-in manager). One switched off
stays in the catalog and in `plugin.list`, but sessions get the catalog without it: it is
not offered in the browser, not found by name, and a project that uses it finds it
missing, so it never loads.
- **ARA clip editing** in the plug-in manager controls clip hosting separately for each class.
  An ARA-disabled plug-in remains available as an insert and a scan cannot undo that choice.
- Plug-ins can be marked as owned (`plugin.setOwned`, the plug-in manager): a mark only, listed
by `plugin.list` (`owned`), that changes nothing a session offers or loads; the manager's
**Turn off the rest** of a vendor switches off its plug-ins not marked
([plugin-manager.md](plugin-manager.md) › Marking a plug-in as owned).
The `plugin.*` commands run scans and choose the added folders (ADR 0002 amendment); the
folders, the catalog, the plug-ins switched off and marked as owned, and the hosting choices
are kept as JSON in
Suhina's settings folder.

## 32-bit plug-ins on Windows

ADR 0006 › 11's 32-bit Windows host: the same `suhina-plugin-host`, built for
`i686-pc-windows-msvc` and installed beside the 64-bit one as `suhina-plugin-host-32.exe`
(`python scripts/bridge_host.py` builds and copies it). Nothing else changes: it speaks the
same protocol over the same shared memory, whose words are fixed-width (`u32` atomics,
`f32` samples, 16-byte events) and so read the same in a 32-bit process.

- **Which plug-ins.** `suhina_plugins::bridge` picks the host per plug-in file: when Suhina
  runs on x86-64 Windows and the file's PE header says 32-bit x86 only
  (`suhina_plugins::arch`), the 32-bit host beside the 64-bit one loads it, if it is there.
  A VST3 bundle with only 32-bit code holds it in `Contents/x86-win/`, which the 32-bit host
  loads and the scanner reads the header of; a bundle with both loads its 64-bit code.
- **Where.** `Plugin::start` swaps the host before it picks the group, so every caller (the
  rack, offline renders, the CLI, restarts after a crash) gets it, and since a group is keyed
  by its host, 32-bit instances share 32-bit processes only, grouped as the hosting choice
  says. The scanner sends 32-bit files to workers of the 32-bit host (`scan_file` too).
- **Folders.** With the 32-bit host installed, the standard folders gain the 32-bit programs'
  ones (`%CommonProgramFiles(x86)%\CLAP`, `VST3`, `VST2` and `VSTPlugins`,
  `%ProgramFiles(x86)%\VSTPlugins` and `Steinberg\VSTPlugins`).
- **Two copies of one plug-in.** A 64-bit and a 32-bit file of the same plug-in share their
  ids. Wherever a project's plug-in is looked for (by id, by a declared replacement, by the
  VST2 id convention, by name or newer version) and both copies would do, the copy that runs
  natively is taken, so installing the 32-bit host never moves a project to the 32-bit copy.
  A VST2 id is checked for two different plug-ins among the native copies only: a 32-bit
  copy of another version never leaves the 64-bit one unresolved, and two different native
  plug-ins with one id stay unresolved, as without the 32-bit host.
- **Shipped and checked.** The Windows packages carry `suhina-plugin-host-32.exe` (built with
  the static C runtime, like the rest). CI checks the 32-bit host with clippy and runs
  `crates/plugin-host/tests/bridge.rs` with `SUHINA_TEST_BRIDGE_HOST` naming it: the 64-bit
  side drives the test plug-ins of every format in the 32-bit host, with audio, a note,
  parameters and a state round trip; a package build scans `test:vst2` with it.
- **Without it.** With no `suhina-plugin-host-32.exe` beside the host, a 32-bit file is
  listed as `incompatible`, as before, and one read through the 32-bit host before is read
  again and settled so. The 32-bit programs' folders are no longer standard folders then, so
  the plug-ins found only there leave the list (a folder added by hand stays). A project that
  uses a 32-bit plug-in loads it as missing.
- **What it leaves out.** Only VST2, VST3 and CLAP files can select the bridge. Faust
  source runs in the native host, so the Windows x86 host omits the Faust compiler and
  its Cranelift backend. The bridge also omits ARA. Its bindings target 64-bit processors and check
  their layout as they compile, so the 32-bit host builds `ara_off.rs` in place of `ara.rs`,
  which binds no document. States read and write the same in both hosts
  (`suhina_plugins::protocol::wrap_ara_state`). An editor embedded in Suhina's window gets the window's handle, which
  Windows keeps to 32 significant bits, so embedding works across the two.

## Editors

open from the host process, by default floating above Suhina's window and
owned by it, as most hosts do: the window stays above Suhina, has no taskbar entry of its
own and is minimised with it. Owning works on every system and keeps the editor apart from Suhina's
own layout; embedding another process's window works only on X11 and Windows. The engine
names its window in `open_editor` (`owner`: a Win32 `HWND`, an X11 window id); the host makes the editor's window owned by it (Win32 owner window, X11
`WM_TRANSIENT_FOR`). The window's title bar names the track as the views show it and the plug-in,
such as `2 Bass – Serum 2`, or only the track when its name already holds the plug-in's, as in
`2 Serum 2`. It says so from the moment it opens and follows a rename or a move of the track.
Embedding is offered as a choice on top
of that, Options › Settings › Plug-ins › Editors: *Window* (the default) or *Device view*,
where the editor shows inside the device panel as part of the chain, as the wrapper
devices some users buy do by hand for one plug-in at a time. With *Device view* the engine
asks for the editor `embedded`, the host opens it over Suhina's
window (X11 a child of the window id; on Windows a frameless window that Suhina's `HWND`
owns, placed in screen pixels and moved with that window, because Suhina's window draws
through DirectComposition for its see-through backgrounds and that covers its child
windows: an editor made a `WS_CHILD` stayed invisible behind it; made per-monitor DPI
aware, as Suhina's window is) and hidden, answers its size, and the window lays the panel out
around it (the device as wide as the editor, the panel as tall) and says each frame where
it goes (`place_editor`: the editor's origin and the panel's visible area in the window's
pixels; the host keeps the editor inside a *clip* window of that area, so a scrolled or
cut-off editor never paints over the rest of Suhina, and an empty area hides it, as when
another track is shown or Settings is open). The plug-in may still resize its
editor (`editor_resized`, unasked); the user cannot drag an embedded one. A floating
editor is never resized by the panel. Changing the setting closes the open editors and
opens them again the other way; their state is in the plug-in, so nothing is lost. The
choice is shown but does nothing where the window is not a Win32 or X11 one. **macOS:**
the host's process cannot put a view inside another process's window, so an embedded
editor cannot open there: the host reports it and the rack falls back once to a window of
the editor's own, whatever the setting says. Without an X server (`DISPLAY` unset) Linux
cannot open its X11 windows either.
An owned or child window shares its input queue with the owner's thread on Windows, so
the host making one waits for Suhina's window thread; the session therefore opens and
closes an editor on a thread of its own and the command answers at once (`editor_open:
"opening"`), or both would wait for each other. More generally the window thread never
waits for a host process: `Plugin::health`, `editor_open` and `editor_size` answer from
what they last knew while the process is busy (a sibling loading in a shared process takes
seconds), `place_editor` is sent only when the process is free (and again at the next sync
when it was not) and is never answered, and reading a plug-in's state now and then, and
stopping it, run on threads of their own. A host whose window thread hangs can be ended
like any other (ADR 0006 › 4). The host's main loop waits for its windows' messages
(`MsgWaitForMultipleObjectsEx`, woken by the control messages' thread) rather than looking
every 10 ms, which made some editors lag; on X11 it looks every millisecond while
an editor is open.
*Linux:* the desktop app opens its window as an X11 one whenever an X server is there
(`DISPLAY` is set: the desktop's own X11, or XWayland, which every distribution's Wayland
desktop ships), through winit's `with_x11`, as other DAWs do: the hosts open editors as X11
windows, and only an X11 window of Suhina's can own or embed them. Without `DISPLAY` the
window is a Wayland one and plug-in editors cannot open (the host's windows are X11 ones).
**On Windows:** the host's main thread initialises OLE first (`OleInitialize`, and
so COM, apartment threaded), as a host's window thread is expected to: editors use it for
drag and drop, the clipboard and text services, and some failed to open in `attached`
without it (`crates/plugin-host/tests/manual.rs` opens one installed plug-in's editor by
hand). The host opens a top-level window of its own on
its main thread (`crates/plugin-host/src/window.rs`: Win32 here, `x11rb` on Linux), or for an embedded editor a
clip and a view window as children of Suhina's, and attaches the plug-in's view to it (VST3 `IPlugView`
with an `IPlugFrame` for size requests; CLAP's `gui` extension, embedded), pumps its
messages in the main loop between control messages, and tells the engine unasked when the
user closes it (`editor_closed`) or the plug-in resizes it
(`editor_resized`). Checked with two VST3 effects; no
CLAP plug-in with an editor was at hand.
**On Linux (X11):** the host's window comes from `x11rb` (an embedded editor's clip and
view are children of Suhina's window id), the plug-in's view is embedded by window id
(VST3 `X11EmbedWindowID`, CLAP `x11`), and the host serves the plug-in's own event loop
from its main loop (`crates/plugin-host/src/run_loop.rs`): VST3's `IRunLoop` on the
editor's frame and CLAP's `posix-fd-support` give it the descriptors it waits on (polled
without waiting each turn) and timers; CLAP's `timer-support` serves timers on every system.
Tested in CI under Xvfb with the VST3 test plug-in, floating and embedded in a window the
test makes; no real Linux plug-in has been tried yet. macOS: floating editors open (the
test VST3 through the engine's commands; real ones by hand, among them Xfer's Serum 2
2.1.5 once its module's `bundleEntry` was handed the bundle's `CFBundle`, which its
editor's view creation otherwise kept and dereferenced as null, #1223); Wayland comes later.

**Keys in an editor's window.** A key pressed in an editor's window (floating or embedded)
goes to the host's process, never to Suhina's window, so the host passes Suhina's keys on and
keeps them from the plug-in, unless one of the plug-in's text fields has the keyboard (a field
the system knows as one: a system Edit or RichEdit control, or one that shows a system caret; a
field a plug-in draws all by itself is not seen, and its Ctrl and Alt keys go to Suhina): Space
plays and stops (`transport_key`); while the computer keyboard plays notes, its note keys play
them (`typed_key`, #944); and on Windows the app's shortcuts run as if pressed in Suhina's
window (`shortcut_key`): a key with Ctrl or Alt, a function key, or Tab or Shift+Tab, when it
is the key of an action that acts on the project or the window as a whole (Ctrl+S saves, Ctrl+Z
undoes, F9 records, Tab switches the view; `keymap::from_plugin_window` lists them: the `file.`,
`edit.`, `project.`, `help.`, `settings.` and `transport.` actions and the views). The window
sends the host those keys (`editor_keys`) when it starts and when the key map changes. A key of
an action that acts on what Suhina has selected behind the plug-in stays with the plug-in, which
may use it itself: Ctrl+R (rename), F2 (color), Ctrl+C, Ctrl+V, Ctrl+X, Ctrl+D, Ctrl+A, Alt+E
(the gain envelope), the Arrangement's grid keys, and any action added later until it is listed.
Before the window has said, the host passes on every such key. Ctrl+Space and Alt+F4 stay
the plug-in's and the system's, and a key with AltGr (the right Alt, which types `@`, `{` or `€`
on the layouts that have it) is always the plug-in's. A plain key, or Shift with one (the arrows, Delete, the
letters), stays with the plug-in, which may use it in its own editor. The window runs a
`shortcut_key` through its key map like a key of its own, so a key bound in Settings follows
too. Settings › Plug-ins › **Shortcuts in plug-in windows** (on by default) keeps them all with
the plug-ins when off. macOS and X11 pass on Space only.

**The title bar of an editor's window** (Windows). An editor in a window of its own has the
title bar Suhina draws, as its own window's application bar looks, in place of the system's
caption: the theme's window background with the bars' line under it; at the left edge the
shortcuts button, a keyboard as wide and as tall as a window button, and the window's title beside it (`4 Audio – SerumFX`); Suhina's logo in the
middle of the window (`suhina-brand` draws it, its name in the theme's text color; a window too
narrow for it leaves it out); and at the right the window's buttons, the system's width each,
lit under the pointer and Close red: Close, and Maximize for an editor that can be resized. There
is no Minimize: the window belongs to Suhina's and is minimized with it, and minimized on its own
it would only leave a stub on the screen. The keyboard is lit in the theme's accent, on a tint of
it, while the shortcuts go to Suhina, and dim and struck through while they stay with the
plug-in; under the pointer the title gives way to where they go (**Shortcuts: Suhina** or
**Shortcuts: plug-in**). A click on it switches the setting for every editor window: the host
switches its own windows at once and tells the engine (`shortcuts_toggled`), whose setting keeps
it and goes back to every host process (`window_look`). The rest of the bar moves the window as a
caption does: a double-click maximizes an editor that can be resized, a right-click opens the
window's menu, and dragging it to a screen's edge snaps it; the window keeps the system's frame
at its sides and bottom, where it is resized, and its top edge resizes it too. The title bar
follows a change of theme while the window is open, and the window's border takes the bars' line
color (Windows 11). The window is as much taller as the title bar, 32 pixels at 100 %, scaled
with the monitor; the view under it is the editor's size, and a size the plug-in asks for or the
user drags is the view's. An embedded editor has no title bar: its device panel is around it.

## Choosing the parameters a panel shows

A running plug-in's generated panel lists every parameter its plug-in shows and lets be changed,
which is a lot for a synth or an effect with a hundred or more. In the panel's header, left of
**Sidechain**, it has **Configure**, which opens the plug-in's parameter manager. It is laid out
like the plug-in manager: a library sidebar (all, shown, hidden, and the parameter groups with
their counts), a searchable table of every parameter the plug-in lists in its order (a check box,
name, group, value, control and shown/hidden state), and a panel for the parameter picked last
with its id, range, default and value. A check box leaves that parameter out of the panel, or
shows it again; the choice is `device.setPluginParamShown` (`shown` false leaves it out), one
undo step, and **Show all** sends `device.showAllPluginParams`. The check box in the table's
heading does the same for every row the search and sidebar leave — showing each one, or hiding
each one, as one undo step through `device.setPluginParamsShown`. The Control column draws a
continuous parameter as a **Slider** (the default) or the generated panel's native **Knob**; the
word switches it, as `device.setPluginParamControl` does, one undo step. The dialog's title row
drags it about the window, and it closes with **Done**, Escape or its Close button; it stays open
while a choice is made. The Configure button
shows only while the plug-in has listed parameters; while the project is stopped its panel has
none to offer.

Hiding a parameter changes only its panel. Its value stays in the project (`Device::params`), its
automation lane still plays, and the plug-in's sound is untouched; the generated panel and the
parameter manager know which ids to leave out from the device's `hidden_params`, and which to
draw as knobs from its `knob_params`, both saved and read with the project
([file format](suhina-format.md) › `device`, version 29). An earlier project hides none and draws
every continuous parameter as a slider, so its panel shows every parameter its plug-in lists. A
parameter the plug-in itself marks hidden or read-only never appears, whether it is in
`hidden_params` or not.

`hidden_params` and `knob_params` each hold at most 65,536 ids — as many parameters as a plug-in
may list (`MAX_PARAMS` in the plug-in protocol) — so the heading check box hides or shows every
matching row in one undo step and every listed parameter can be drawn as a knob. An id the
plug-in no longer lists stays in its list, unused, and counts toward the cap: the parameter
manager notes the limit in its status line when `hidden_params` is full, and a command that
would add another id is refused with the window's error status.

## Plug-ins inside device groups

A plug-in inside a group still runs out of
process; a group is not a process boundary. Its key is made from its device id (#763 › 1), so
moving it into or out of a group keeps its process and state.
Inside a branch it runs its round trip within the block's deadline, one after another with
the branch's other devices. Independent branches, including nested groups, overlap their
round trips through the chain scheduler; plug-ins inside a branch do not share joint blocks.
A missed block
does what it does on a track: an effect passes its input, an instrument is silent, and the
rest of the group goes on. Its state is read and saved, and it restarts, by its key like any
other plug-in.

## In the engine

The engine never sees `plugins`: a plug-in device's slot in a
track's chain holds a `PluginProcessor` (`crates/engine/src/plugin.rs`), which the session
implements over `PluginAudio` (`Hosted`, `crates/session/src/rack.rs`). A slot runs once per
block with the block's notes at their frames (VST3 `inputEvents`, an empty list in a block without
notes, as some plug-ins read it unasked (#1916); CLAP note events; an
all-notes-off becomes the sustain pedal and controller 123), so the chain runs its devices
one after another over the whole block rather than piece by piece. The block's plug-ins wait
together until 60 % of the block's playing time has passed (ADR 0006 › 4); a slot that misses
leaves the sound as it was (an effect) or silent (an instrument) and counts the miss, and the
next block goes on. A block that is not sent at all (the host still busy with the one
before) keeps its releases (note-offs, the sustain pedal, all notes off) for the next block
that is, so no note is left hanging; stopping releases each held key on its own before the
all-notes-off, which many plug-ins ignore. A plug-in switched off, or kept in a switched-off
group, hears no notes meanwhile; its slot remembers the keys it was handed a note-on for and
no note-off since, the sustain pedals left down, per MIDI channel, and each identified note it
was handed a note-on for and no off or choke since. Its first blocks back start by releasing
what it held, a batch of up to 512 events at a time: the pedal up, a note-off for each held
key on its own channel, an identified note-off for each held occurrence, and no
all-notes-off, which many plug-ins ignore or apply to the whole block, silencing the notes
that start in it. Offline (`Renderer::set_offline`, every
`render_*` function, the CLI's and MCP's WAV renders) each block waits up to 10 s for a
host still busy with the block before, and up to 10 s for its own answer, through the same
round trips as playback, so no block of a render is lost to a slow plug-in.
Each plug-in device has a key made from its channel, its plug-in and its device id (#763 › 1),
so it keeps its running plug-in when devices are added, removed or moved around it, identical
plug-ins included (before, a key counted how many of the same plug-in came first, so removing
the first of two handed the second the first one's process and state); its processor reaches the audio thread as a message
(`Controller::send_plugin`), waits there for a graph that has its slot, and is handed from
graph to graph; a restarted plug-in's processor replaces the crashed one, which goes back to
be dropped off the audio thread.
The queue that carries the processors to the audio thread holds 64, and the audio thread empties
it block by block. When a big project opens, more plug-ins can finish starting between two
blocks than that: `Controller::send_plugin` then hands the processor back, the session keeps it
(`Rack::send_waiting`) and hands it over at a later sync, so every plug-in reaches the engine and
none is marked as failed for it (#1831). The plug-in itself runs meanwhile; one that crashes, or
whose track is frozen, while its processor waits has it dropped instead, and a change of sample
rate starts the plug-in again at the new rate, with the state it had: its start waits until that
state is read, also when its control half is out on another thread (a state read, an editor) and
the state is read once it comes back.

## Projects

While a project plays, the session finds each plug-in device in the catalog
(`plugin.check`'s matching), starts it with the saved state (and VST3 controller state) on a
thread of its own, and hands it over. A tab switch retains the project's renderer and
plug-in instances without processing background audio; returning resumes the same
instances. Closing the project releases them. Removing a plug-in device stops its
instance and keeps its last state for undo. A plug-in that is not installed is *missing*: no slot, the sound
passes, its state stays in the project untouched and is saved back as it was; the status bar
names it. Every 30 s the session reads each running plug-in's state, so a restart after a
crash gets back what was set in its editor (ADR 0006 › 5); saving the project
(`project.save`) reads each one's state then and writes it into the project, so a reopened
project, or a plug-in started again from scratch, gets the same settings. Those reads also
tell when a setting was changed in the editor since the project was saved, which makes the
project unsaved without an undo step ([ADR 0010](../decisions/0010-project-files.md), decision 7). Some plug-ins
apply a state a moment after they are given it, answering the load (the host replies with the
state read straight after setting it) and the reads for a while after with the state they had
before. The state is read just before each load: a plug-in that answers the load with exactly
that has not applied the new state yet, and while it still reports it, the state it was given
stands as its state, for backups, saves, restarts and ARA rebinds; the first read of anything else
is its state from then on. A plug-in that answers with something new took the state in a form of
its own (a VST2 bank read by its VST3 successor), and that form is its state
([#1674](https://github.com/suhina-daw/suhina-daw/issues/1674)). Crashes and hangs are noticed within 250 ms and shown on the
device; `device.restart` starts it again (one that could not start at all is started from
scratch with the project's state).

The CLI works on one device of a project the same way (#1155). `suhina-cli plugin
params-device` and `edit-device` open the project as the app does, trusting what the person's
library trusts; they decode its audio only for a plug-in that edits clips. They attach an engine
with no audio output. They run that engine's blocks themselves, a block each time they look at the
plug-in, so a VST3 plug-in still gets the parameter changes that travel with blocks. They limit
the rack to the one device (`Rack::only`), so the project's other plug-ins do not start. Then
they run `device.pluginParams`, `device.openEditor` and `device.closeEditor`, as an agent
would. They keep no backups of the plug-in's state, so a backup read never finds it busy.
`--save` asks the plug-in for its state right then (`Rack::state_now`) and fails if it does not
answer; it never falls back to a state read earlier. `plugin run-device` starts the device as an
export starts it (`start_offline_device`: the same installed plug-in, saved state, process group
and clips), with a `--state` file in place of the saved state. It then runs the input and the
track's notes through it in blocks (`offline::render_started`). Unlike an export, the plug-in
gets no song position, tempo or transport, and none of the project's automation.

## Latency

Latency is compensated: every track is heard as late as the one whose devices (built-in
and plug-ins, as each reports) delay it most, up to 2 s, through delay lines made with the
graph. A cumulative path beyond that limit fails graph preparation with an explicit error
instead of partial compensation ([PDC limits](plugin-delay-compensation.md)). A plug-in's
latency is known once it has started, which builds a new graph. The
playhead shows what the engine renders, so it runs ahead of what is heard by that delay.

Latency that changes while a plug-in runs (a lookahead the user sets; #110) is followed.
A CLAP plug-in asks for a restart (`request_restart`, the only way its latency may change
while it is active) or says `latency.changed`; a VST3 plug-in calls `restartComponent` with
`kLatencyChanged`. The host's main loop then stops the instance's audio thread (a VST3
processor first gets the parameter values still waiting, in a block of no samples, so it has
the value that changed its latency), deactivates and activates the plug-in as before, starts a
new audio thread on the same link and reads the latency again; when it differs, the host sends
`latency_changed` unasked. The engine side takes it in without waiting
(`Plugin::follow_latency`), and the session builds a new graph, as when a plug-in starts, so
the tracks are lined up again. Blocks that come during the restart (milliseconds) go
unanswered, as a late block does. An offline render started with its plug-ins keeps the
latencies they had when they started.

## Keeping instances across an output change

A renderer returning its processors marks them as carried. Before the replacement renderer
chases the current notes, its instrument chains queue explicit note-offs for all 128 keys,
then AllNotesOff for those retained processors. Explicit releases are necessary for instruments
that ignore controller 123, including VST3 instruments without its MIDI mapping.
The old renderer's note-off schedule no longer exists; keeping its voices while chasing notes
again would stack voices on every device or engine-block change. This does not reload presets,
restart host processes or reset effect tails. An ordinary graph edit keeps its existing note
schedule and does not use this output-replacement flag.

Protocol 14 adds `reconfigure {instance, sample_rate}` and
`reconfigured {instance, latency}`. The engine must quiesce the instance's audio
link before requesting a change. Its shared-memory maximum block capacity is
unchanged; engine block-size changes within that capacity require no new link.
Rates must be finite, positive and at most 768000 Hz.

The host stops and joins the instance's audio worker with the existing bounded
stop wait, deactivates the same component, changes its processing configuration,
and activates it again. CLAP uses its activate configuration; VST3 calls
setupProcessing while inactive on the host main thread. The editor and component
are retained, and the reply carries the newly reported latency. The caller must
not resume audio until the acknowledgement and its latency update are applied.
Failure is explicit and requires recovery; it must not be treated as a successful
rate change. Same-rate requests leave an already configured instance alone.

The output owner applies this transaction to retained processors before building
its new renderer, updating each slot's latency. The session acknowledges the
retained rate before its next rack sync; otherwise that sync would unload all
instances again. Starts still in flight are retired and restarted at the new
rate because they were not part of the returned renderer. A failed transaction
aborts opening the new renderer and reports the error instead of playing a graph
containing mixed processing rates. A later crash restart reads the acknowledged
rate shared with the control half.

## Stopping a hosted instrument

Project suspension is a hard audio boundary after the output has switched to its
silent renderer. A background control worker sends `reset_audio` to retained processors
with a shared bounded wait. Stopping an idle audio worker sets its stop flag and wakes
its IPC wait immediately; it does not wait for the periodic idle timeout. A request
already being processed still finishes before the worker joins. Their existing instances and editors stay loaded,
but processing is reactivated so old voices and effect buffers cannot replay on
return. The instrument's host-side stop envelope is set directly to silence;
the output already supplied the departure fade. A new Play or live note opens
the envelope again. Pending parameter edits survive; old note events do not.
Reactivation satisfies CLAP restart requests made by the previous processing run.
After joining its audio thread, the host consumes those requests before deactivation
and activation. A request made by the new activation or processing run remains pending.
Servicing latency changes after reset must not discard audio buffered since the reset.
The tab switch does not wait for this worker. Returning before its reply keeps the
project silent on the retained device; the existing control poll resumes it only
after successful completion. While waiting, the window shows **Preparing audio** with a
**Continue in the background** button, and the status bar keeps the preparation message
visible. Play during preparation asks the user to wait and try again; it does not
report a missing audio device or queue unexpected playback. Completion closes the
notice and changes the status to **Audio ready**. Completion wakes the existing control window once,
without a polling timer or continuous repaint requests. Failure reports an error instead of resuming an
instance with uncertain audio state. Closing a resetting project never joins the
busy worker on the UI thread. See [the protocol](plugin-protocol.md).

Some instruments reset their output immediately when the transport's playing flag
becomes false, even when ordinary note-off messages alone allow a smooth release.
The hosted instrument therefore fades its continuing output to zero over 5 ms
using a smooth polynomial gain envelope before delivering the stopped transport.
Its position continues during that short fade; Stop's return to the start marker
is deferred along with the flag. This is per instrument, before downstream effects
and delay compensation, so those effects can keep their tails. Instrument releases
are limited to this stop fade. A Play during the fade reverses it from its current
gain; a live note while paused reopens the gate at that note's frame offset.
Live notes arriving during the short fade wait, in order, until the first stopped
block, so that the delayed transport transition cannot reset their new voices.
This bounded queue does not allocate while rendering; overflow ends with a release.

While its gate changes or is closed, an instrument processes separately from
joint followers, so its envelope cannot mute downstream effects. Ordinary playback
keeps joint processing. The renderer does not add the older held-sample output
ramp when its instruments provide this soft-stop contract. Both offline and live
hosting use the same gate. This introduces no delay during ordinary playback.

## Host processes without a window

Host processes and scan workers start without a window of their own (`host_command`; on
Windows `CREATE_NO_WINDOW`), so the desktop app, which has no console, does not open a
console window for each; plug-in editors still open their windows.

## Measurements

These justify ADR 0006 › 2 and 4.

- Measured on Linux (4 cores, a container, the host at normal priority; test
`measure_joint_round_trips`, release build, four `test:gain` instances in one process, blocks
paced as in playback): at 64 frames four round trips took 350 to 365 µs a block on average
(99 %: 0.68 to 0.85 ms) and one joint round trip 120 to 140 µs (99 %: 0.31 to 0.54 ms); at
128 frames 395 to 450 µs (99 %: 1.06 to 1.77 ms) against 140 to 165 µs (99 %: 0.32 to
0.47 ms). The saving grows with the number of plug-ins, as each one left out of the chain of
round trips is a wake-up of each side less.
- Measured on Linux (4 cores, a container, hosts at normal priority; test
`measure_chains_waiting_for_their_own_plug_ins` in `crates/plugin-host/tests/chain_wait.rs`,
release build, three chains of three `test:busy` plug-ins each in its own process, one heavy
plug-in of 3 ms a block at another place in each chain, the others 0.3 ms, 1024 frames at
48 kHz, a deadline of 12.8 ms, three runs): a block took 10.2 to 10.4 ms on average a stage
at a time (99 %: 11.6 to 12.9 ms) and 5.1 to 5.3 ms with each chain going on as its own
plug-in answers (99 %: 9.6 to 10.0 ms), #151.
- Measured on Linux (4 cores, a container; test `measure_quick_play_and_stop` in
`crates/plugin-host/tests/quick_play_stop.rs`, release build, `test:burst` instruments that
take a set time over each block bringing notes, play and stop pressed every 4 blocks, 2000
blocks of 256 frames at 48 kHz, a deadline of 3.2 ms), #506: an instrument taking 6 ms over
a press (more than a whole block) was late with 999 blocks for 500 presses, the late block
and the next, refused; once a plug-in late with one block is waited for to take the next,
501. One taking 4 ms (past the deadline, within the block) loses its late block either way
(504 and 499); 2.5 ms and less loses next to none. With four instruments on four tracks,
one taking 6 ms and the others 1 ms or less, the others were late with 4 to 8 blocks of
2000, about as with 1 ms each on their own.
- Measured with `ipc` on Windows (test `round_trips_with_another_process`, 128 frames, the peer
at normal priority): blocks back to back take 0.7 µs per round trip, because the peer is still
spinning; with 2.5 ms between blocks, as in playback, 19 µs on average and 0.8 ms at worst,
the worst case being why the host's audio thread needs real-time priority.

## How the work went

Work goes in this order: this ADR; `ipc` with a host that crashes and hangs on purpose; CLAP;
a CLI command that runs a WAV through a plug-in; VST3; finding the replacements for a
project's VST2 plug-ins (done), then loading them with their state (done, [#1066](https://github.com/suhina-daw/suhina-daw/issues/1066)); plug-ins in the
engine's track chain together with built-in effects and instruments (LOOP-35, done, #100); editors (Windows
and X11 done, floating and embedded in the device panel).
