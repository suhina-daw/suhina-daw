---
description: Audio previews over MCP, sharing permissions and local measurements
read_when: implementing audio_listen, audio sharing permissions or the MCP audio test
type: spec
status: draft
last_verified: 2026-12-25
covers:
  - crates/automation/tests/audio_transport.rs
  - crates/automation/src/server/listen.rs
  - apps/suhina-cli/src/cmd/audio.rs
  - crates/session/src/excerpt.rs
  - crates/dsp/src/measurement.rs
---

# MCP audio previews

The local compatibility test opens an in-memory MCP connection to Suhina and calls
`audio_listen` for a synthetic MIDI phrase. The response carries text followed by a single
audio content block with MIME type `audio/wav` and the base64-encoded bytes. It omits
`structuredContent` so clients can consume the audio from `content`.

## Selection and permission

Project audio previews require an approved MCP session and a separate audio sharing
setting, off by default. Check the setting before rendering and again before returning
audio. Send a bounded preview only in response to an explicit tool call. A request
can select a sample, an audio or MIDI clip, a track, a group, the mix or a reference.
Long selections can be requested one time range at a time. Use the offline engine
for project audio so the preview includes the relevant project processing. Distinguish
raw samples, isolated clips with processing, and passages in the mix. Include the
source, returned range and any omitted processing in the text accompanying the audio.

The MCP client selects the model and controls any onward transfer. The audio setting
applies to responses from Suhina. The user checks the rights to share the material with
their chosen client or service. Local measurement commands return numeric results.

The attached tool `audio_listen` returns up to four seconds (192,000 frames at most) of stereo PCM16 per
call. Time is in seconds relative to the selected source. Omit the duration to
request the next available part. Continue at the returned next start until it is
null. Compare the returned `start_frame` with the preceding `end_frame` (exclusive)
to detect a gap or overlap. If the source ends before an explicit duration runs
out, `missing_tail` identifies that unavailable interval in source seconds.
A transport split leaves that field null until the final chunk. Revoking
permission invalidates outstanding requests even after re-enabling.
The compatibility test exercises the local protocol. Model input support requires
a separate end-to-end check with the chosen client and model.

## Recent playback

With sharing enabled the active player keeps up to 30 seconds of stereo main output
in a bounded memory ring. Include only real-time playback, after the main processing
and fades, excluding the separate cue bus. Stopping leaves the tail available.
Changing the active player or revoking permission invalidates the history. The audio
callback never waits for a reader, allocates memory or encodes WAV.

Use `audio_listen` with `recent: true` for the latest playback. Optional `before`
ends the selection that many seconds before the latest captured frame. The usual
four-second and 192,000-frame limits apply. Return the available part of a short
history and report capture-relative frame bounds, independent of arrangement seeks
and loops. Reject other sources, arrangement start, unavailable history and inactive
projects. Never start a render as a fallback. Without recent mode the existing
offline selections keep their meanings.

A raw sample or reference is read in blocks. A request late in a WAV starts at the
packet containing the selected frame. Other formats can decode earlier packets
without retaining them. A selection does not have to fit in the project audio pool.

## Local measurements

`audio.analyze` uses the same source and time selection. It measures the complete
selection by default, up to one hour: a source that goes on past the hour is measured up
to it, with a warning and no `next_start`. It returns channel peak and RMS in dBFS,
clipping above full scale, crest factor, true peak in dBTP, normalized L/R
correlation, side energy as a fraction of mid plus side energy, and the strongest
frame-to-frame change per side. Frequency bands sum the powers of both channels
using Hann-windowed FFTs. Project renders use 48 kHz. Files use their native rate.
Mono files play on both sides. Measurements describe that stereo playback.
For example, `suhina-cli audio analyze song.suhina --track Bass --start 12 --seconds 4`
prints the measurements of four seconds of the Bass track as JSON.

EBU loudness uses K-weighted channel energy and gating for integrated loudness
and range. Integrated loudness uses 400 ms blocks with 75% overlap, an absolute
gate at −70 LUFS and a relative gate 10 LU below the absolute-gated mean. Range
uses the 10th and 95th percentiles of 3 s windows after the absolute gate and a
relative gate 20 LU below the absolute-gated mean. Momentary and short-term
describe the last 400 ms and 3 s. A missing
window, undefined correlation or silent logarithmic level returns null. A stereo
1 kHz sine at −23 dBFS per side should measure −23 LUFS within 0.1 LU.

`events.transient_seconds` lists where notes start, relative to the selection, found
as `clip.transients` finds them: one for each hit of a low drum, not one for each
swing of its tone. A note the selection starts on is not listed. `unavailable`
explains null measurements.
Spectrum fractions divide energy at 60, 250, 2000, 6000 and 12000 Hz. Correlation
is the channel dot product divided by their norms. Width is the energy of L−R
divided by the sum of the energies of L+R and L−R.

Tests synthesize the stereo calibration signals in EBU Tech 3341 (tests 1 and
16) and Tech 3342 (test 1). The 20-second 1 kHz tone measures −23 LUFS within
0.1 LU. Two consecutive 20-second tones at −20 and −30 dBFS span 10 LU.
At a quarter of the sample rate, a half-scale sine starting at 45 degrees
has an intersample peak of −6 dBTP (−0.4 to +0.2 dB tolerance).

## Sources

- [EBU Tech 3341](https://tech.ebu.ch/docs/tech/tech3341.pdf) and [Tech 3342](https://tech.ebu.ch/docs/tech/tech3342.pdf).
- [ITU-R BS.1770](https://www.itu.int/rec/R-REC-BS.1770/en).
- [ebur128 0.1.11](https://github.com/sdroege/ebur128/blob/34f8d0fa02e25220253b4bd10be7b1b038e81898/src/ebur128.rs).

- [MCP 2025-06-18 tool results](https://modelcontextprotocol.io/specification/2025-06-18/server/tools).
- [Rust SDK 3.12.1 tool content types](https://github.com/modelcontextprotocol/rust-sdk/blob/f68d901718a0df0d05ac8d205bc883d93f09aa3e/crates/rmcp/src/model/content.rs).
- Self-authored PCM test waveform in `crates/automation/tests/audio_transport.rs`.
