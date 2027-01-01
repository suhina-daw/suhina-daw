## Presets

<!-- Which device, and what each preset is for, in a line each. Link the issue if there is one. -->

## How I tested it

<!-- Load each file (device.add with the preset, or from a folder in the browser) and listen to it. -->

## Checklist

- [ ] Every preset is a `<name>.<device id>.preset.suhina` file in `presets/<device id>/` in the format of
      [ADR 0014](https://github.com/suhina-daw/suhina-daw/blob/main/docs/decisions/0014-stock-presets.md),
      with at least one tag and every parameter given and inside its range. Nothing else needs a
      change: the build finds the files itself.
- [ ] I release these presets under CC0 1.0 ([`presets/README.md`](https://github.com/suhina-daw/suhina-daw/blob/main/presets/README.md)),
      and every commit ends with a `Signed-off-by:` line (`git commit -s`).
- [ ] Names, tags and descriptions are my own words and don't name commercial products or their
      presets; no banks or files from commercial products are included.
- [ ] I listened to every preset; `cargo test -p suhina-device-registry` passes
      (it names the file and the field when something is wrong).
