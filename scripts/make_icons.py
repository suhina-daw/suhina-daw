# Copyright (C) 2026 The Suhina contributors
# SPDX-License-Identifier: GPL-3.0-or-later

"""Make the icon files the installers and the Windows executable use from the app's icon.

    python scripts/make_icons.py

Reads `assets/brand/suhina-icon.png` (1024 x 1024) and writes, beside it:

- `suhina.ico`: 16, 24, 32, 48, 64, 128 and 256 px, for `suhina.exe` (its build script embeds it),
  the Windows installer, its shortcuts and the `.suhina` file type;
- `icons/suhina-<size>.png`: 16 to 512 px, the hicolor icon theme sizes the Linux packages install
  for the app and the `.suhina` file type.

macOS makes its `.icns` from the same PNG with `sips` and `iconutil` (`scripts/macos_app.sh`).
The files are committed, so a build needs nothing beyond the repository; run this again when
`suhina-icon.png` changes and commit what it writes. It needs Pillow (`pip install pillow`), which
nothing else in the repository uses.
"""

from __future__ import annotations

import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BRAND = ROOT / "assets" / "brand"
SOURCE = BRAND / "suhina-icon.png"
ICO = BRAND / "suhina.ico"
PNG_FOLDER = BRAND / "icons"
ICO_SIZES = (16, 24, 32, 48, 64, 128, 256)
PNG_SIZES = (16, 24, 32, 48, 64, 128, 256, 512)


def png_name(size: int) -> str:
    """The file name of the `size` px PNG in `icons/`."""
    return f"suhina-{size}.png"


def main() -> int:
    try:
        from PIL import Image
    except ImportError:
        print("make_icons.py needs Pillow: pip install pillow", file=sys.stderr)
        return 1
    image = Image.open(SOURCE).convert("RGBA")
    if image.size != (1024, 1024):
        print(f"{SOURCE} is {image.size[0]} x {image.size[1]}, not 1024 x 1024", file=sys.stderr)
        return 1
    image.save(ICO, format="ICO", sizes=[(s, s) for s in ICO_SIZES])
    PNG_FOLDER.mkdir(exist_ok=True)
    for size in PNG_SIZES:
        image.resize((size, size), Image.Resampling.LANCZOS).save(PNG_FOLDER / png_name(size), optimize=True)
    print(f"wrote {ICO.relative_to(ROOT)} and {len(PNG_SIZES)} PNGs in {PNG_FOLDER.relative_to(ROOT)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
