---
description: User guide to sending a memory report, for a tester who sees Suhina use more memory than expected: start the app with a trace, what the loaded plug-ins list and the memory lines say, and how to pull them out of the log
read_when: user guide, memory usage, RAM, too much memory, memory report, memory grows, memory leak, loaded plug-ins, which plug-ins are loaded, host processes, how many plug-in hosts, Task Manager, send a trace, tester, trace-summary --memory
type: howto
status: current
last_verified: 2026-12-08
covers:
  - crates/ui/src/app/memory_trace.rs
  - scripts/trace-summary.py
---

# Sending a memory report

Use this when Suhina takes more memory than you expect, or when the RAM field in the control bar
moves in a way you cannot explain. It takes about five minutes.

**What the log holds.** No audio and no notes, but more than memory: the project's name, every
action you take with its details (the names of tracks, clips and files, and the folders they are
in), and the files your plug-ins load from. A folder's path can hold your user name. Read the log
before you send it and take out what you would rather not share, or send only its memory lines
([below](#sending-only-the-memory-lines)): those name the tracks and the plug-ins and nothing
else of the project.

Every plug-in runs outside the app, in a process called *Suhina plug-in host*, so one that
crashes cannot take the project with it. The RAM field shows the app and all its hosts together.
By default the plug-ins that come from one file share one host; a plug-in can also be given a
host of its own in the plug-in manager (the menu on its row).

## 1. Record a trace

Start Suhina with a trace log. Nothing is written without it.

On Windows, open PowerShell in the folder that holds `suhina.exe` and run:

```powershell
.\suhina.exe --trace "$HOME\Desktop\suhina-trace.log"
```

On macOS and Linux:

```bash
suhina --trace ~/suhina-trace.log
```

Then:

1. Open the project that shows the problem.
2. Wait until every plug-in has loaded, then leave it open for **two minutes** or more. The
   memory is written at the start, once a minute, and whenever it moves by more than a tenth.
3. If the memory moves when you do something (play, open a plug-in's window, switch scenes), do
   that too, and note roughly when.
4. Close Suhina.

Send `suhina-trace.log` to the person who asked for it, in a private message, not a public
channel, with what the RAM field and your system's process list (Task Manager on Windows)
showed. The log is plain text; zip it if it is large. The whole log says the most, since it also
shows what happened around a change in memory.

### Sending only the memory lines

To leave everything else out, write the memory lines to a file of their own and send that. On
Windows in PowerShell:

```powershell
Select-String -Path "$HOME\Desktop\suhina-trace.log" -Pattern '^\d+ \[\d+\] (loaded plug-ins:|app memory|host sends Memory)' | ForEach-Object { $_.Line } | Set-Content "$HOME\Desktop\suhina-memory.log"
```

On macOS and Linux:

```bash
grep -E '^[0-9]+ \[[0-9]+\] (loaded plug-ins:|app memory|host sends Memory)' ~/suhina-trace.log > ~/suhina-memory.log
```

The pattern takes a line only when it starts with one of the three, right after the time and the
process id, so a project or a clip that happens to have such words in its name is not copied.
`suhina-memory.log` holds each plug-in host's memory over time, the app's memory, and the list of
plug-ins with the tracks they are on. It is short: look through it too before you send it, and
take out a track's name you would rather keep to yourself.

## 2. What the log says about memory

Three kinds of lines hold the answer, so they can be read without the rest of the log:

```text
loaded plug-ins: 5 plug-ins in 2 host processes
loaded plug-ins: host 4812, 1.8 GB: Sampler 8 [vst3, same] on "guitar"; Sampler 8 [vst3, same] on "keys"
loaded plug-ins: host 5120, 41 MB: Echo [clap, same] on "A-Delay"
loaded plug-ins: no host process known: an unknown plug-in on "bass" (missing)
app memory: 2.4 GB in all, the app 575 MB, 2 hosts 1.8 GB
app memory parts: 1 project, audio 12 files 310 MB, plug-in states 10 copies 48 MB, textures 214 in 96 MB, undo 34 steps
```

- **`loaded plug-ins:`** is the list of the project's plug-ins by the host process that runs
  them. `host 4812` is the process id your system's process list shows, followed by that
  process's memory. After each name come its format and how the installed plug-in was matched to
  the one the project names (`same`: the very plug-in; `same-name`: found by its name;
  `newer-version`: a later version found by name, which always gets a host of its own), then the
  track or channel it is on. The list is
  written again whenever it changes and once a minute with the current memory.
- **`app memory:`** is what the RAM field shows, split into the app's own memory and the hosts'
  together.
- **`app memory parts:`** is what the app can count of its own share: decoded audio, the copies
  of plug-in states it keeps, the pictures it made for the window and the undo steps. What is
  left over is the graphics driver, the browser's library and the rest.

The file of memory lines made [above](#sending-only-the-memory-lines) shows only these, and each
host's own reports (`host sends Memory`). With Python and Suhina's source at hand, one command
makes a report of either file: the list as last written, each host's memory from its first
report to its last with its highest, and the app's readings over time.

```bash
python scripts/trace-summary.py suhina-trace.log --memory
```

## 3. What to look for

| In the list | It means |
|---|---|
| The same plug-in under several hosts | Each of them loads its own copy of the plug-in and of what it shares between instances (a sampler's samples, for one). It is set to a host of its own in the plug-in manager, or it was matched as `newer-version` |
| One host far larger than the rest | The memory is that plug-in's own: its samples, wavetables or models |
| Many small hosts | Each host costs some memory of its own on top of its plug-in, so many different plug-ins add up |
| A host whose memory keeps rising while nothing is done | A leak in that plug-in or in how the host runs it: report it with the log |
| `the app` rising while the parts stay the same | Memory the app does not count yet: report it with the log |

The whole trace log and its other lines are described in
[`debugging.md`](../debugging.md#1-the-trace-log).
