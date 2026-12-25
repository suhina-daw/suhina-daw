# Copyright (C) 2026 The Suhina contributors
# SPDX-License-Identifier: GPL-3.0-or-later

"""Only an explicit --apply in the script's own checkout can change tracked files."""

import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest

from workflow_test_env import workflow_env


class ScriptModes(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name).resolve()
        self.other = self.root / "other"
        self.other.mkdir()
        (self.root / "scripts").mkdir()
        self.scripts = []
        for name in ("license_header.py", "rename_suhina.py"):
            script = self.root / "scripts" / name
            shutil.copyfile(Path(__file__).with_name(name), script)
            self.scripts.append(script)
        for folder in (self.root, self.other):
            subprocess.run(["git", "init", "-q"], cwd=folder, env=workflow_env(), check=True)
            (folder / "Cargo.toml").write_text('suhina-engine = { path = "crates/engine" }\n')
            self.original = b"// loop" + b"werk\n"
            (folder / "sample.rs").write_bytes(self.original)
            subprocess.run(["git", "add", "sample.rs", "Cargo.toml"], cwd=folder, env=workflow_env(), check=True)

    def invoke(self, script, folder, *args):
        return subprocess.run([sys.executable, "-I", script, *args], cwd=folder, env=workflow_env(), capture_output=True, timeout=30)

    def test_help_checks_and_bad_arguments_do_not_write(self):
        for script in self.scripts:
            for args, code in [((), 2), (("--help",), 0), (("--check",), 1), (("--chek",), 2),
                               (("--app",), 2), (("--check", "--apply"), 2)]:
                with self.subTest(script=script, args=args):
                    result = self.invoke(script, self.root, *args)
                    self.assertEqual(result.returncode, code, result.stderr)
                    self.assertEqual((self.root / "sample.rs").read_bytes(), self.original)
            result = self.invoke(script, self.other, "--apply")
            self.assertEqual(result.returncode, 2, result.stderr)
            for folder in (self.root, self.other):
                self.assertEqual((folder / "sample.rs").read_bytes(), self.original)
                self.assertEqual(subprocess.check_output(["git", "show", ":sample.rs"], cwd=folder, env=workflow_env()), self.original)

    def test_workspace_marker_is_required_even_inside_the_correct_checkout(self):
        (self.root / "Cargo.toml").write_text("[workspace]\n")
        for script in self.scripts:
            result = self.invoke(script, self.root, "--apply")
            self.assertEqual(result.returncode, 2, result.stderr)
            self.assertEqual((self.root / "sample.rs").read_bytes(), self.original)

    @unittest.skipIf(os.name == "nt", "uses a shell stub for Cargo")
    def test_explicit_rename_updates_content_and_path_in_the_same_checkout(self):
        old_name = "loop" + "werk.rs"
        old = self.root / old_name
        old.write_bytes(self.original)
        subprocess.run(["git", "add", old_name], cwd=self.root, env=workflow_env(), check=True)
        cargo = self.root / "cargo"
        cargo.write_text("#!/bin/sh\nexit 0\n")
        cargo.chmod(0o755)
        env = workflow_env(PATH=str(self.root) + os.pathsep + os.environ["PATH"])
        result = subprocess.run([sys.executable, "-I", self.scripts[1], "--apply"],
                                cwd=self.root, env=env, capture_output=True, timeout=30)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertFalse(old.exists())
        self.assertEqual((self.root / "suhina.rs").read_bytes(), b"// suhina\n")
        self.assertEqual((self.other / "sample.rs").read_bytes(), self.original)

    def test_explicit_header_write_keeps_line_endings(self):
        sample = self.root / "sample.rs"
        sample.write_bytes(b"fn main() {}\r\n")
        result = self.invoke(self.scripts[0], self.root, "--apply")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn(b"SPDX-License-Identifier", sample.read_bytes())
        self.assertTrue(sample.read_bytes().endswith(b"\r\n\r\nfn main() {}\r\n"))
        self.assertEqual(self.invoke(self.scripts[0], self.root, "--check").returncode, 0)
