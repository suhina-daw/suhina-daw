# Recorded bow strokes

The 216 single-note recordings here come from
[VS Chamber Orchestra 2 Community Edition](https://github.com/sgossner/VSCO-2-CE/tree/52ceb8232052f43e60090dbdccc6eff7d0252ac2/Strings)
at commit `52ceb8232052f43e60090dbdccc6eff7d0252ac2`, published by Versilian Studios under
[CC0 1.0 Universal](LICENSE). Sam Gossner (Versilian Studios) and Simon Dalzell (Ivy Audio)
recorded the instruments. Elan Hickler (Soundemote) cut the samples. See the publisher's
[project page](http://vis.versilstudios.net/vsco-community.html) and [original notes](Readme.txt).
The credits identify the source. They imply no affiliation or endorsement.

## Source folders

Each WAV retains its source filename. The folders below are relative to the upstream
`Strings` directory. [The bank](../src/recorded/bank.rs) lists the exact key assignments
and loop returns in frames. The source filenames use different octave numbering conventions.

| Device | Recorded (two dynamics) | Short Bow (two alternating takes) |
| --- | --- | --- |
| Violin | `Solo Violin/Arco Vib` | `Violin Section/Spic` through MIDI 86, then `Solo Violin/spic` for the top register |
| Viola | `Viola Section/susvib` | `Viola Section/spic` |
| Cello | `Cello Section/susvib` | `Cello Section/spic` |
| Double Bass | `Solo Contrabass/SusVib` | `Solo Contrabass/Spic` |

## Preparation

The recordings use mono 16-bit little-endian PCM at 32 kHz. Each WAV has a 44-byte header.
Both sets together take about 19.8 MiB. The engine reads the embedded bytes directly.
No recording is downloaded or decoded on the audio thread.

- Sustains use 76,800 frames (2.4 s). We filtered rumble below 23 Hz, removed DC,
  trimmed leading silence while keeping up to 40 ms of lead-in, and faded in over 3 ms.
  We matched the steady level to 0.15 RMS with a 0.93 peak ceiling. To loop, we matched
  the final 300 ms against an earlier segment by normalized cross-correlation near 0.8 s.
  A cosine crossfade with a correction for correlation is baked into the end of each take.
- Short bows use 19,200 frames (0.6 s). We kept up to 15 ms of lead-in, removed DC,
  applied short fades at both ends, and padded shorter tails with silence. We matched
  the first 200 ms to 0.15 RMS with a 0.91 peak ceiling. Each pair uses RR1 and RR2
  at the same dynamic (v2 for Violin, Viola and Cello, v1 for Double Bass).

The adjacent CC0 license covers the recordings. Suhina's playback code retains the
license in its own source headers.
