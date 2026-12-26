# Copyright (C) 2026 The Suhina contributors
# SPDX-License-Identifier: GPL-3.0-or-later

"""Tests for trace-summary.py: python3 -m unittest discover -s scripts -p 'test_*.py'"""

import contextlib
import importlib.util
import io
import os
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
SPEC = importlib.util.spec_from_file_location("trace_summary", os.path.join(HERE, "trace-summary.py"))
ts = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(ts)

START = 1_780_000_000_000
MIB = 1024 * 1024

# (seconds from the start, process id, text): the window is 100, its hosts 4812 and 5120.
LOG = [
    (0, 100, "app memory: 201 MB in all, the app 201 MB, 0 hosts 0 MB"),
    (0, 100, "app memory parts: 1 project, audio 0 files 0 MB, plug-in states 0 copies 0 MB, textures 2 in 2 MB, undo 0 steps"),
    (1, 100, "loaded plug-ins: 1 plug-in in 1 host process"),
    (1, 100, 'loaded plug-ins: host 4812, no memory report yet: Sampler 8 [vst3, same] on "guitar"'),
    (2, 4812, f"host sends Memory {{ bytes: {300 * MIB} }}"),
    (3, 100, "action device.addPlugin"),
    (4, 100, "loaded plug-ins: 3 plug-ins in 2 host processes"),
    (4, 100, 'loaded plug-ins: host 4812, 1.8 GB: Sampler 8 [vst3, same] on "guitar"; Sampler 8 [vst3, same] on "keys; pads"'),
    (4, 100, 'loaded plug-ins: host 5120, 41 MB: Echo [clap, newer-version] on "A-Delay"'),
    (4, 100, 'loaded plug-ins: no host process known: an unknown plug-in on "bass" (missing)'),
    (5, 4812, f"host sends Memory {{ bytes: {1900 * MIB} }}"),
    (5, 5120, f"host sends Memory {{ bytes: {41 * MIB} }}"),
    (65, 4812, f"host sends Memory {{ bytes: {1843 * MIB} }}"),
    (65, 100, "app memory: 2.4 GB in all, the app 575 MB, 2 hosts 1.8 GB"),
    (65, 100, "app memory parts: 1 project, audio 12 files 310 MB, plug-in states 10 copies 48 MB, textures 214 in 96 MB, undo 34 steps"),
]


def report(lines):
    """The --memory report of a log with these lines."""
    with tempfile.TemporaryDirectory() as folder:
        path = os.path.join(folder, "trace.log")
        with open(path, "w", encoding="utf-8") as f:
            f.write("not a trace line\n")
            for seconds, pid, text in lines:
                f.write(f"{START + seconds * 1000} [{pid}] {text}\n")
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            code = ts.main(["trace-summary.py", path, "--memory"])
        return code, out.getvalue()


class Memory(unittest.TestCase):
    def test_the_list_is_the_one_last_written(self):
        code, text = report(LOG)
        self.assertEqual(code, 0)
        self.assertIn("Loaded plug-ins (as listed at 0:04)", text)
        self.assertIn("  3 plug-ins in 2 host processes\n", text)
        self.assertNotIn("1 plug-in in 1 host process", text)
        self.assertNotIn("no memory report yet", text)

    def test_each_plug_in_of_a_host_has_a_line_of_its_own(self):
        _, text = report(LOG)
        self.assertIn(
            '  host 4812, 1.8 GB: Sampler 8 [vst3, same] on "guitar"\n'
            '      Sampler 8 [vst3, same] on "keys; pads"\n'
            '  host 5120, 41 MB: Echo [clap, newer-version] on "A-Delay"\n'
            '  no host process known: an unknown plug-in on "bass" (missing)\n',
            text,
        )

    def test_a_host_s_memory_is_followed_from_first_to_last(self):
        _, text = report(LOG)
        self.assertIn("  [4812] 300 MB -> 1843 MB, highest 1900 MB at 0:05 (3 reports)\n", text)
        self.assertIn("  [5120] 41 MB -> 41 MB, highest 41 MB at 0:05 (1 report)\n", text)
        # The largest host comes first.
        self.assertLess(text.index("[4812]"), text.index("[5120]"))

    def test_the_app_s_readings_come_with_their_parts(self):
        _, text = report(LOG)
        self.assertIn(
            "  1:05  total 2.4 GB, the app 575 MB, 2 hosts 1.8 GB\n"
            "        1 project, audio 12 files 310 MB, plug-in states 10 copies 48 MB, textures 214 in 96 MB, undo 34 steps\n",
            text,
        )
        self.assertIn("lowest total 201 MB at 0:00, highest 2458 MB at 1:05", text)
        self.assertNotIn("device.addPlugin", text)

    def test_a_log_without_the_lines_says_so(self):
        code, text = report([(0, 100, "action project.open"), (1, 4812, "host up")])
        self.assertEqual(code, 0)
        self.assertIn("none listed", text)
        self.assertIn("none reported", text)
        self.assertIn("none (a build before these lines were added", text)

    def test_an_empty_log_is_reported(self):
        code, text = report([])
        self.assertEqual(code, 0)
        self.assertIn("the log has no trace lines", text)


class Sizes(unittest.TestCase):
    def test_sizes_are_read_as_the_app_writes_them(self):
        self.assertEqual(ts.megabytes("575 MB"), 575.0)
        self.assertEqual(ts.megabytes("1.5 GB"), 1536.0)
        self.assertEqual(ts.megabytes("unknown"), 0.0)


if __name__ == "__main__":
    unittest.main()
