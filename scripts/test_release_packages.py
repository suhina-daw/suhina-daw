# Copyright (C) 2026 The Suhina contributors
# SPDX-License-Identifier: GPL-3.0-or-later

"""The packages carry every helper the desktop app starts beside itself."""

import re
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
WORKFLOWS = (ROOT / ".github/workflows/release.yml", ROOT / ".github/workflows/test-build.yml")
BINARIES = ("suhina", "suhina-cli", "suhina-plugin-host", "suhina-lua-runner")


class ReleasePackageTests(unittest.TestCase):
    def test_every_platform_build_builds_every_binary(self):
        for workflow in WORKFLOWS:
            source = workflow.read_text(encoding="utf-8")
            builds = [
                line.strip()
                for line in source.splitlines()
                if re.match(r"\s*cargo build --release --locked -p suhina-cli\b", line)
            ]
            self.assertTrue(builds, f"{workflow.name}: no package build found")
            for build in builds:
                with self.subTest(workflow=workflow.name, build=build):
                    for binary in BINARIES:
                        self.assertIn(f"-p {binary}", build)

    def test_the_release_package_copies_the_runner(self):
        source = (ROOT / ".github/workflows/release.yml").read_text(encoding="utf-8")
        self.assertIn("  RUNNER: suhina-lua-runner\n", source)
        self.assertEqual(source.count('for bin in "$BIN" "$APP" "$HOST" "$RUNNER"; do'), 3)
        self.assertIn('if [ ! -f "$binary" ]; then', source)

    def test_the_test_build_package_copies_the_runner(self):
        source = (ROOT / ".github/workflows/test-build.yml").read_text(encoding="utf-8")
        self.assertIn("for bin in suhina-cli suhina suhina-plugin-host suhina-lua-runner; do", source)
        self.assertIn('test -f "$runner"', source)

    def test_the_macos_bundle_moves_and_signs_the_runner(self):
        source = (ROOT / "scripts/macos_app.sh").read_text(encoding="utf-8")
        self.assertIn("for bin in suhina suhina-cli suhina-plugin-host suhina-lua-runner; do", source)
        self.assertIn('"$app/Contents/MacOS/suhina-lua-runner"', source)


if __name__ == "__main__":
    unittest.main()
