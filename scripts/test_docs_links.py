# Copyright (C) 2026 The Suhina contributors
# SPDX-License-Identifier: GPL-3.0-or-later

"""Tests for the link check of `scripts/docs.py check`:
python3 -m unittest discover -s scripts -p 'test_*.py'

A works-now fragment (docs/works-now/<section>/<name>.md) is copied into ROADMAP.md after the
merge, so its links are followed from the repository root, not from the fragment's folder.
"""

import contextlib
import io
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))

import docs  # noqa: E402

FRAGMENT = "docs/works-now/m2/feature-x.md"


class Links(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        # check_links resolves each link, so the root is resolved too (a temp folder can be a link).
        self.root = Path(self.tmp.name).resolve()
        for name, value in (("ROOT", self.root), ("DOCS", self.root / "docs"), ("GENERATED", ())):
            patcher = mock.patch.object(docs, name, value)
            patcher.start()
            self.addCleanup(patcher.stop)
        self.files: list[str] = []
        self.add("ROADMAP.md", "# Roadmap\n\n## What works now\n\n### M2 Playing\n")
        self.add("docs/spec/drum-kit.md", "# Drum kit\n\n## Pads\n")
        self.add("docs/works-now/README.md", "# Fragments\n\n[the roadmap](../../ROADMAP.md)\n")

    def add(self, rel: str, text: str) -> None:
        path = self.root / rel
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8")
        self.files.append(rel)

    def check(self) -> tuple[int, str]:
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            errors = docs.check_links(self.files)
        return errors, out.getvalue()

    def test_a_fragment_links_from_the_repository_root(self):
        self.add(FRAGMENT, "- a kit ([spec](docs/spec/drum-kit.md)),\n  its [pads](docs/spec/drum-kit.md#pads)\n")
        self.assertEqual(self.check(), (0, ""))

    def test_a_fragment_link_written_from_its_own_folder_leaves_the_repository(self):
        self.add(FRAGMENT, "- a kit\n  ([spec](../../spec/drum-kit.md)).\n")
        errors, out = self.check()
        self.assertEqual(errors, 1)
        self.assertIn(f"file={FRAGMENT},line=2::BROKEN_LINK: ../../spec/drum-kit.md leaves the repository", out)
        self.assertIn("write its links from the repository root", out)

    def test_a_fragment_link_to_a_missing_file(self):
        self.add(FRAGMENT, "- a kit ([spec](docs/spec/missing.md))\n")
        errors, out = self.check()
        self.assertEqual(errors, 1)
        self.assertIn("BROKEN_LINK: docs/spec/missing.md: no such file in the repository", out)
        self.assertIn("write its links from the repository root", out)

    def test_a_fragment_anchor_is_a_heading_of_the_roadmap(self):
        self.add(FRAGMENT, "- see [M2](#m2-playing), not [M9](#m9-later)\n")
        errors, out = self.check()
        self.assertEqual(errors, 1)
        self.assertIn("BROKEN_ANCHOR: #m9-later", out)
        self.assertNotIn("#m2-playing", out)

    def test_a_fragment_link_to_a_missing_heading(self):
        self.add(FRAGMENT, "- a kit ([spec](docs/spec/drum-kit.md#chokes))\n")
        errors, out = self.check()
        self.assertEqual(errors, 1)
        self.assertIn("BROKEN_ANCHOR: docs/spec/drum-kit.md#chokes", out)

    def test_a_url_in_a_fragment_is_not_checked(self):
        self.add(FRAGMENT, "- a kit ([site](https://example.invalid/x.md))\n")
        self.assertEqual(self.check(), (0, ""))

    def test_no_link_to_a_fragment_or_its_section_folder(self):
        # The fold copies the link into ROADMAP.md and deletes what it points at.
        self.add("docs/works-now/m2/b.md", "- another bullet\n")
        self.add(FRAGMENT, "- like [b](docs/works-now/m2/b.md) in [m2](docs/works-now/m2/),\n  see [how](docs/works-now/README.md)\n")
        self.add("docs/guide.md", "# Guide\n\n[b](works-now/m2/b.md), [how](works-now/README.md), [folder](works-now/)\n")
        errors, out = self.check()
        self.assertEqual(errors, 3)
        self.assertIn(f"file={FRAGMENT},line=1::BROKEN_LINK: docs/works-now/m2/b.md: a works-now bullet is deleted", out)
        self.assertIn(f"file={FRAGMENT},line=1::BROKEN_LINK: docs/works-now/m2/: a works-now bullet is deleted", out)
        self.assertIn("file=docs/guide.md,line=3::BROKEN_LINK: works-now/m2/b.md: a works-now bullet is deleted", out)
        self.assertNotIn("README.md", out)

    def test_other_files_link_from_their_own_folder(self):
        # The folder's README is a file of its own, not a fragment, and so is a document.
        self.add("docs/guide.md", "# Guide\n\n[spec](spec/drum-kit.md), [wrong](docs/spec/drum-kit.md)\n")
        errors, out = self.check()
        self.assertEqual(errors, 1)
        self.assertIn("file=docs/guide.md,line=3::BROKEN_LINK: docs/spec/drum-kit.md: no such file", out)
        self.assertNotIn("repository root", out)


if __name__ == "__main__":
    unittest.main()
