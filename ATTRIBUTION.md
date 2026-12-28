# Attribution

Every non-code asset in this repository, with its author, source and license. Suhina's own
code and original assets are GPL-3.0-or-later (see [`LICENSE`](LICENSE) and [`NOTICE`](NOTICE)).
When you add an asset (sample, impulse response, preset, font, icon, image), add a row here in the
same change. Third-party assets must have a GPLv3-compatible license (for example MIT, BSD, ISC,
Apache-2.0, OFL, CC0, CC BY) and keep their license file next to them.

## Bundled in the app

| Path | Title | Author | Source | License |
|---|---|---|---|---|
| `crates/style/data/color-names.tsv` | Curated color names (1,066 entries; changes and source hash in adjacent README) | Randall Munroe and xkcd color survey contributors; Wikipedia contributors | [xkcd name/RGB table](https://xkcd.com/color/rgb.txt); [Wikipedia: List of colors](https://en.wikipedia.org/wiki/List_of_colors:_A%E2%80%93F) (A–F, G–M, N–Z) | CC0-1.0 (`crates/style/data/LICENSE-CC0.txt`) for the xkcd names; CC-BY-SA-4.0 (`crates/style/data/LICENSE-CC-BY-SA-4.0.txt`) for the Wikipedia names |
| `crates/ui/fonts/manrope/Manrope-Variable.ttf` | Manrope (default UI typeface) | The Manrope Project Authors | [google/fonts](https://github.com/google/fonts/tree/main/ofl/manrope) | OFL-1.1 (`crates/ui/fonts/manrope/OFL.txt`) |
| `crates/ui/fonts/encode-sans/EncodeSansSemiExpanded-Regular.ttf` | Encode Sans Semi Expanded Regular (the UI typeface) | The Encode Project Authors (Pablo Impallari, Andres Torresi, Jacques Le Bailly) | [google/fonts](https://github.com/google/fonts/tree/main/ofl/encodesanssemiexpanded) | OFL-1.1 (`crates/ui/fonts/encode-sans/OFL.txt`) |
| `crates/ui/fonts/ibm-plex-mono/IBMPlexMono-Regular.ttf` | IBM Plex Mono Regular (numbers, times, positions) | IBM Corp. | [google/fonts](https://github.com/google/fonts/tree/main/ofl/ibmplexmono) | OFL-1.1 (`crates/ui/fonts/ibm-plex-mono/OFL.txt`) |
| `crates/ui/themes/nord/theme.css` | Nord color palette, mapped onto Suhina's tokens | Sven Greb | [nordtheme/nord](https://github.com/nordtheme/nord) | MIT (`crates/ui/themes/licenses/nord.txt`) |
| `crates/ui/themes/catppuccin-mocha/theme.css`, `catppuccin-latte/theme.css` | Catppuccin Mocha and Latte color palettes, mapped onto Suhina's tokens | Catppuccin | [catppuccin/palette](https://github.com/catppuccin/palette) | MIT (`crates/ui/themes/licenses/catppuccin.txt`) |
| `suhina-light/theme.css`, `high-contrast/theme.css` | Suhina's own themes | Suhina contributors | Original work | GPL-3.0-or-later |
| `assets/icons/piano-roll/*.svg` | The piano roll toolbar's icons (also the Arrangement's tools) | Juha Mikael (Suhina contributors) | Original work | GPL-3.0-or-later |
| egui's default fonts (`epaint_default_fonts` crate, compiled in as fallbacks) | Ubuntu Light, Hack, Noto Emoji, emoji-icon-font | Canonical / Dalton Maag; Source Foundry; Google; John Slegers | [crates.io: epaint_default_fonts](https://crates.io/crates/epaint_default_fonts) | Ubuntu Font Licence 1.0, MIT, OFL-1.1 and Apache-2.0 (per font, in the crate) |
| `assets/brand/suhina.ico`, `assets/brand/icons/suhina-*.png` | Suhina's icon at the sizes Windows and Linux use, made from `assets/brand/suhina-icon.png` by `scripts/make_icons.py` | Suhina contributors | Original work | GPL-3.0-or-later |

## In the installers

The installers ([ADR 0042](docs/decisions/0042-installers.md)) carry, besides Suhina's own files,
the program that installs them, made by a tool the release workflow downloads at a pinned version:

| Installer | What it carries | Author | Source | License |
|---|---|---|---|---|
| `suhina-…-windows-x86_64-setup.exe` | The setup and uninstall program of Inno Setup 7.1.1 | Jordan Russell, Martijn Laan | [jrsoftware.org](https://jrsoftware.org/isinfo.php), [jrsoftware/issrc](https://github.com/jrsoftware/issrc) | Inno Setup License ([license.txt](https://jrsoftware.org/files/is/license.txt)), permissive; its copyright notice stays in the setup |
| `Suhina-…-x86_64.AppImage` | The AppImage type 2 runtime (20251108), which mounts the image and starts Suhina; it links squashfuse 0.5.2, libfuse 3.15.0 (patched), zstd, zlib, mimalloc and the musl C library statically | AppImage project contributors | [AppImage/type2-runtime](https://github.com/AppImage/type2-runtime) (its build scripts name the source of each library it links) | MIT; libfuse LGPL-2.1-or-later, squashfuse BSD-2-Clause, zstd BSD-3-Clause, zlib Zlib, mimalloc MIT, musl MIT |

## Documentation

| Path | Title | Author | Source | License |
|---|---|---|---|---|
| `docs/spec/color-picker-palette.svg` | Track palette, luminance and color-vision simulation chart | Suhina contributors | Original chart; scientific sources in the color-picker spec | GPL-3.0-or-later |
| `docs/design/reference/color-picker-*.png` | Color window in its Steps and Field states, in dark, light and high-contrast themes | Suhina contributors | Suhina's own theme renderer, [CI run 44599410716](https://github.com/suhina-daw/suhina-daw/actions/runs/44599410716), commit `83f0ee40797f3767bc7204420ee2181575a2ed9e` | GPL-3.0-or-later |
| `docs/design/reference/session-minimal-v3.png`, `arrangement-minimal-v3.png` | Suhina Session and Arrangement design mockups (minimal v3) | Suhina contributors | Original work, exported from the project's design canvas | GPL-3.0-or-later |

## Ported code

Code translated from other open-source projects; each file keeps its notices and says what
changed. The full list with copyright lines is in [`NOTICE`](NOTICE).

| Path | Ported from | Author | Source | License |
|---|---|---|---|---|
| `crates/flp/src/{records,import,effects,automation,stretch,patcher}.rs` | os-flp records, os-dsp mixer/level laws and os-engine effect state layouts | ItsAlphaNeon, thacer13 | [Pinned source](https://github.com/ItsAlphaNeon/Lemon-Studio/tree/011a03f23d9db7f10f07cd7d165cc978a9dda263/crates) | GPL-3.0-or-later |
| `crates/flp/src/wrapper.rs` | os-flp `wrapper.rs`, os-vst2 `state.rs` and os-vst3 `{fl_state,lib}.rs`: the plug-in wrapper's records and the VST2 and VST3 states in them; bounded reads, canonical class ids, conversion to Suhina's host state | ItsAlphaNeon | [Pinned source](https://github.com/ItsAlphaNeon/Lemon-Studio/tree/011a03f23d9db7f10f07cd7d165cc978a9dda263/crates) | GPL-3.0-or-later |
| `crates/model/src/lib.rs` (`FadeShape::gain_bent`, the cosine branch, in snippet tags) | os-model `lib.rs` `fade_curve`: the raised-cosine tension law, over Suhina's normalised curve | ItsAlphaNeon | [Pinned source](https://github.com/ItsAlphaNeon/Lemon-Studio/blob/011a03f23d9db7f10f07cd7d165cc978a9dda263/crates/os-model/src/lib.rs) | GPL-3.0-or-later |
| `crates/dsp/src/spectral_dynamics.rs` (the cliff, floor, power-mean, timing, neighborhood and spread constants, in snippet tags) | resonance-suppressor `src/dsp/Suppressor.h` `Tuning`: eight of its fitted constants, rounded | Michael Chen (saltyeg) | [Pinned source](https://github.com/saltyeg/resonance-suppressor/blob/db2fc4ac0de1e363938c1317f57282760985800d/src/dsp/Suppressor.h) | AGPL-3.0-only (`crates/dsp/LICENSE-AGPL-3.0.txt`) |
| `crates/stretch` | Signalsmith Stretch, Signalsmith Linear (STFT) | Geraint Luff / Signalsmith Audio | https://github.com/Signalsmith-Audio/signalsmith-stretch, https://github.com/Signalsmith-Audio/linear | MIT |
| `devices/fm-synth/src/{env,lfo,core,voice}.rs`, `crates/dsp/src/fm/{operator,tables}.rs` | MSFA engine as found in Dexed | Google Inc., Pascal Gauthier, Jean Pierre Cimalando | https://github.com/asb2m10/dexed (`Source/msfa`) | Apache-2.0 |
| `crates/plugin-host/src/vst2/vestige.rs` | VeSTige header (VST2 interface definitions), as Ardour distributes it | Javier Serrano Polo (written for LMMS) | https://github.com/Ardour/ardour/blob/365cc92cba0e016c30fea34aed168a0957aeeca0/libs/ardour/ardour/vestige/vestige.h | GPL-2.0-or-later, used as GPL-3.0-or-later |

## Vendored code

Third-party source kept in `third_party/`. The ASIO SDK's host part is unchanged and built only
with the `asio` feature. LAME's encoder sources are unchanged and always built (for MP3 export),
with Suhina's own `fft.c` in place of upstream's, which is not redistributed.

| Path | Title | Author | Source | License |
|---|---|---|---|---|
| `third_party/asiosdk` | Steinberg ASIO SDK 2.3.4, host part (`asio` feature) | Steinberg Media Technologies GmbH | https://www.steinberg.net/asiosdk | GPL-3.0 (`third_party/asiosdk/LICENSE.txt`; see `VENDORED.md`) |
| `third_party/asio-sys` | asio-sys 0.4.0 with initialized driver information | RustAudio cpal contributors | https://github.com/RustAudio/cpal/tree/e1612d5d98152f8dc2a62e1b51ef7cbf4f7f26b7/asio-sys | Apache-2.0 (`third_party/asio-sys/LICENSE`; see `VENDORED.md`) |
| `third_party/cpal` | CPAL 0.18.2 with ASIO callback and clock corrections | RustAudio CPAL contributors | https://github.com/RustAudio/cpal/tree/v0.18.2 | Apache-2.0 (`third_party/cpal/LICENSE`; see `third_party/cpal/VENDORED.md`) |
| `third_party/lame` | LAME 3.100, the MP3 encoder's sources | The LAME Project (Mike Cheng, Mark Taylor and the authors named in its README) | https://downloads.sourceforge.net/project/lame/lame/3.100/lame-3.100.tar.gz | LGPL-2.0-or-later, used as LGPL-2.1-or-later (`third_party/lame/COPYING`; see `VENDORED.md`) |
| `third_party/zbus` | zbus 5.19.0 | Zeeshan Ali Khan and zbus contributors | https://github.com/z-galaxy/zbus/tree/7518d73db4dbf830ec1c9c43865bf8aeae9a8ffd/zbus | MIT (`third_party/zbus/LICENSE`, see `third_party/zbus/VENDORED.md`) |
| `third_party/nam-rs` | nam-rs 0.4.0 with NeuralAmpModelerCore's fast tanh and sigmoid | Leigh (OpenSauce) | https://github.com/OpenSauce/nam-rs/tree/97fba1ea22dc19e68d408adf2abd72252af5e4d6 | MIT (`third_party/nam-rs/LICENSE`, `NOTICE`; see `VENDORED.md`) |
| `third_party/faust-libraries` | Faust standard libraries: the aggregators' closure | GRAME, Centre National de Creation Musicale, and the Faust contributors | [faustlibraries at c0af057](https://github.com/grame-cncm/faustlibraries/tree/c0af057) | LGPL-2.1-or-later with the Faust output exception (`third_party/faust-libraries/LICENSE-LGPL-2.1.txt`); the `dx7/` files `env.lib`, `lfo.lib`, `operator.lib` and `pitchenv.lib` are Apache-2.0 (`third_party/faust-libraries/licenses/apache-2.0.txt`); `quantizers.lib` is the Unlicense (`third_party/faust-libraries/licenses/unlicense.txt`); per-function AGPL-3.0-only, GPL-3.0-only, GPL-2.0-or-later, LGPL-2.1-only, LGPL-3.0-only, MIT, BSD-3-Clause and ISC declarations, with their texts, are in `third_party/faust-libraries/LICENSES.md` and `licenses/`; see `VENDORED.md` |
| `third_party/viola-ex-machina-synth` | Viola Ex Machina `synth` crate: FFT bowed-string synthesis and the embedded instrument and bow-noise responses | Peter Eastman | [ViolaExMachina at 5ddfdaae](https://github.com/peastman/ViolaExMachina/tree/5ddfdaae519b062b5be6d9be662f16e388961e30/synth) | LGPL-2.1-or-later (`third_party/viola-ex-machina-synth/LICENSE`; see `VENDORED.md`) |

## Test data in the repository

| Path | Title | Author | Source | License |
|---|---|---|---|---|
| `devices/fm-synth/tests/golden/scenarios.txt` | FM synth test voices and notes | Suhina contributors | Original work | GPL-3.0-or-later |
| `devices/fm-synth/tests/golden/*.f32` | Reference renders of those scenarios | Suhina contributors | Rendered with the MSFA engine by `tests/reference/harness.cpp` | GPL-3.0-or-later |
| `devices/fm-synth/tests/reference/harness.cpp`, `stubs/` | The reference renderer and the stand-in headers it builds Dexed's MSFA sources with (a logger, scale tuning, the MTS-ESP client: declarations only, so the build needs nothing else); not built into Suhina, and no Dexed source is committed | Suhina contributors | Original work | GPL-3.0-or-later |
| `crates/engine/tests/golden/*.f32` | Reference renders of clip fades | Suhina contributors | Rendered by Suhina's engine (`src/fade_tests.rs`) | GPL-3.0-or-later |
| `crates/media/tests/data/tones-*.stem.mp4`, `tones-alac.stem.m4a` | Stem files of sine tones | Suhina contributors | Generated with ffmpeg by `scripts/stems-fixture.py` | GPL-3.0-or-later |

## Test data (not committed, not shipped)

`corpus/` is gitignored. Test projects are authored by Suhina contributors (see
[`CONTRIBUTING.md`](CONTRIBUTING.md) › Clean-room) and are GPL-3.0-or-later. Never add projects,
samples, presets or Packs that ship with a commercial DAW.

| Path | Title | Author | Source | License |
|---|---|---|---|---|
| _(none yet)_ | | | | |
