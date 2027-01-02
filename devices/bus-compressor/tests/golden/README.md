# Golden renders of the bus compressor

`renders_like_the_golden_files` (in `src/golden_tests.rs`) renders every scenario listed there and
compares it, sample for sample (within 1e-6), with the file of the same name here. The other tests
check what the bus compressor must do (static curves, times, Range, soft clip, side-chain, Dry/Wet,
oversampling); these catch any change in how it sounds, so a change to the DSP that was not meant
to change the sound shows up here.

Each scenario sets some controls, feeds a signal in blocks of 256 frames, and may move a control
part way through (a change splits its block):

- `defaults`: every control at its default, a tone at 48 kHz.
- `ratio-2`: Ratio 2, Attack 0.01 ms, Release 0.1 s, Makeup 6 dB, Threshold -20 dB, at 16 kHz.
- `ratio-10-attack-30`: Ratio 10, Attack 30 ms, Release 0.2 s, Threshold -20 dB.
- `release-auto`: Release A after a loud burst.
- `range-15`: the Range limit at 15 dB with Ratio 10 and Threshold -30 dB.
- `soft-clip`: noise pushed 12 dB into Soft clip.
- `parallel-mix`: Dry/Wet at 50 % with Makeup 9 dB.
- `sidechain-listen-eq`: Listen on, an own-signal Bell boost at 1 kHz.
- `oversample`: Oversampling on at 44.1 kHz with Soft clip and Makeup.
- `changes`: threshold, makeup, mix, ratio and release moved while bursts play.

The signals are tones (220 Hz left, 330 Hz right at 0.4), 1 kHz bursts or repeatable noise. The
files are little-endian 32-bit floats, left and right interleaved, every n-th frame as the scenario
says, so that no file is over 32 KB.

## Making the renders again

Only when a change to the sound is intended, and the spec says so:

```sh
SUHINA_BLESS=1 cargo test -p suhina-device-bus-compressor renders_like_the_golden_files
```

A new scenario gets its file the same way; `every_scenario_has_its_own_file` fails while a
scenario has no file or a file no scenario.
