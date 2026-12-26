---
description: How sends and return tracks behave: what a send taps (before or after the fader), what a return plays, loops, solo and mute, latency, the commands and the send knobs
read_when: send, sends, return track, returns, pre-fader, post-fader, track.setSend, track.setSendMode, return.add, return.remove, return.rename, send knob, effect return, aux
type: spec
status: draft
last_verified: 2026-12-17
covers:
  - crates/engine/src/sends.rs
  - crates/engine/src/sends_tests.rs
  - crates/session/src/sends.rs
  - crates/session/tests/sends.rs
---

# Sends and returns

Own design. A **return track**, an **FX track** in the window ([its place](fx-tracks.md)), is a track whose mixer channel has the role `Effect`: it holds no
clips and plays only what other tracks send it. A **send** is a channel's tap into a return
(`Channel::sends` in the model: the return's channel, a linear level and `pre_fader`). Projects
saved by Suhina keep sends ([suhina format](suhina-format.md)); Live Sets bring theirs in, one
per return track, all after the fader ([als format](als-format.md) › Mixer).

## The sends a track has

A track has the sends it was given, and shows no others: a new track has none, and a new FX track
gives nobody one. A send is

- **added** from the plus in the strip's Sends heading (**+ Send** in a low strip), from **+ Add
  send** at the end of the list under a track's header, or from **Send to** in a track's menu. Each
  opens the same list: the FX tracks, groups and buses under a heading each, those the track sends to
  ticked, one that would make a loop grayed with the reason, and **New FX track**, which adds one with
  a send to it. With several tracks selected the pick is for them all. A new send starts at −12 dB,
  after the fader.
- **taken away** by the same tick, or with **Remove send** in the send's own menu. Turned all the way
  down, or double-clicked, it stays, silent.

The sends stand in the order of the tracks they go to. Dragging one of several selected tracks' sends
moves the same send of those that have it.

A project from where every track has a send to every return (a Suhina file from before version 30, a
DAWproject) opens without the ones that are silent and after the fader, which nobody turned up.

A send added while its track sounds comes up over some 30 ms, and one taken away fades out over 10 ms
while the FX track's own tail rings on, so neither clicks.

## What a send takes

- **After the fader (post, the default):** the track's sound after its devices, its own volume
  and its pan, times the send's level. A send at 0 dB from a centred track at 0 dB gives the
  return exactly what the track plays into its own output.
- **Before the fader (pre):** the track's sound after its devices, centred, times the send's
  level; the track's volume and pan do not change it. A track turned all the way down still
  feeds a return through a pre-fader send. The mute lane silences it all the same.
- **Mixer lanes:** a post-fader send follows the channel's volume, pan and mute lanes at the
  fader; a pre-fader send follows only the mute lane.
- The volume of a group the track plays into does not change its sends: they tap the track's
  own channel. A group's own sends take the group's sum; its pan applies once to its output
  and its post-fader sends.
- A track that is not heard sends nothing: turned off (mute), or silent because other tracks
  are soloed, or inside a group that is turned off.

## What a return plays

A return sums every send it gets, runs its devices over the sum and plays into its output, the
main channel or a group, at its own volume and pan like any track. Turning a return off silences
it. While tracks are soloed, the returns are still heard, so a soloed track keeps its reverb;
tracks that are not soloed send nothing.

A return can send to another return. Nothing may feed back into itself: a send is refused when
the return it goes to already plays, through outputs and other sends, into the sending track
(`track.setSend` says it would make a loop), and a return cannot send to itself. A project that
holds such a loop anyway (a hand-edited file) opens and plays; the engine leaves out each send
that closes a loop, in channel order.

A shared group may also receive sends, through the same channel and device chain as its primary
inputs. Solo follows both primary routes and positive sends to and from that group. The send
commands accept a group target; return removal and renaming still require a return. Groups
with incoming sends appear among send destinations without becoming duplicate return tracks. A
[bus](buses.md) is one from the start, after the returns, with nothing sent into it yet.

## Latency

Every send path is compensated like a group's: a return's input waits for the slowest track
that feeds it, and the output for the slowest path. A lookahead limiter on a return delays the
dry tracks by its lookahead, so dry and wet arrive together; a lookahead device on a sending
track delays what it sends, once.

## Commands

| Command | Parameters | Does |
|---|---|---|
| `track.setSend` | `track`, `return`, `level` (dB, at most 0; `"-inf"` is silence) | Sets the level of the track's send to the return, making the send (after the fader) when there is none |
| `track.addSend` | `track` or `tracks`, `return`, `level` (optional, default -12) | Gives the tracks a send to it; one that has it keeps it as it is |
| `track.removeSend` | `track` or `tracks`, `return` | Takes the send away |
| `track.setMixerValues` | `tracks`, `control` (`volume`, `pan` or `send`), `values` (one per track), `return` with `send`, `gesture` | Sets each track's volume, pan or send to the return to its own value, one undo step (a drag on a selection) |
| `track.setSendMode` | `track`, `return`, `mode` (`pre` or `post`) | Takes the send before or after the track's volume and pan; makes a silent send when there is none |
| `return.add` | `name` (optional), `tracks` (optional) | Adds a return after every other track, playing into the main channel, with a send to it from each of `tracks`; named A FX, B FX and so on when no name is given |
| `return.remove` | `return` | Removes the return and every send to it |
| `return.rename` | `return`, `name` | Renames it |

Each is one undo step. `return` names a return track (id or name), or a group or a bus for the
send commands. Other kinds of track are an error, as is a level above 0 dB. A project saved with a louder send keeps it until the send is moved. `project.tracks` lists every track's sends (return, level in
dB, mode).

## In the window

The Launcher view's mixer strip has one knob for each send of the track, as many as the row
holds, with the letter of what it goes to in it
([components](../design/components.md) › Mixer strip). A vertical drag sets the level
(`track.setSend`, 0.25 dB a point, Shift finer, up to 0 dB, −70 dB and below is off), a double-click turns
the send off, and a right-click opens a menu with **Before the fader (pre)** and **After the
fader (post)** (`track.setSendMode`); a dot under the knob marks a send before the fader. While
the knob is dragged, the strip's left value shows the return's letter and the level. Return
columns have no send knobs.

A send knob dragged on one of several selected tracks, in either view, moves the same send of them
all by the same amount while it is dragged (`track.setMixerValues`, one undo step), each keeping
its distance from the others; a send at silence counts as −70 dB, and a drag down to silence silences them all. A number typed or a double-click sets them
all to that value. A fader or a pan knob in the Launcher
view's strip moves its selection the same way.

## Not decided yet

- Send fields in the Arrangement track headers (planned at 114 px and taller), and a way to
  reach returns beyond the third in a narrow strip.
- Sends to returns as automation targets (with automation).
