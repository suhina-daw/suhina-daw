# Stock presets

Presets that ship with Suhina for its built-in effects and instruments, one folder per device
(`presets/<device id>/`), one file per preset, named `<preset name>.<device id>.preset.suhina`. A
preset is only its file: the build finds it here, and nothing else needs a change. The rules and the
file format are in [ADR 0014](../docs/decisions/0014-stock-presets.md).

## Licence

Everything in this folder is dedicated to the public domain under
[CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/) (`SPDX-License-Identifier: CC0-1.0`).
Use the presets, and anything you make with them, without conditions. By adding a preset here
you agree to release it under CC0.

## Adding presets

1. Set the device in Suhina and choose **Save as preset…** in its menu. The file is written to
   `Documents/Suhina/Presets/<device id>/User/`.
2. Copy the file to `presets/<device id>/` here (make the folder when the device has none yet) and
   add who made it and at least one tag beside its name: `"author": "your name"` and
   `"tags": ["bass", "warm"]`. A name to show in the author's place (`"artist"`) and a `"description"`
   of what the preset is for are optional. The limits are in ADR 0014 › Amendment: preset version 4.
3. Run `cargo test -p suhina-device-registry`. It checks every preset the same way: the file reads,
   lies in its device's folder and is named after the preset, every parameter is given and in its
   range, and the preset is heard and stays under full scale. It names the file and the field when
   something is wrong. A wrong file name, or two that are the same but for case and punctuation,
   already fail the build. `suhina-cli preset check <file>` checks one file by the same rules
   ([preset rules](../docs/spec/preset-rules.md)), without its place, its file's name and its sound.
4. Open a pull request with the
   [preset template](https://github.com/suhina-daw/suhina-daw/compare/next...next?template=preset.md)
   (choose your branch on that page).

Names and tags describe the sound in your own words and do not name commercial products; banks or
files from commercial products are not accepted. A preset is not named like a device ("Reverb"): the
two would look the same in a list.

A preset that has shipped keeps its file's name: people's pins and recent items find it by that name.
