# Copyright (C) 2026 The Suhina contributors
# SPDX-License-Identifier: GPL-3.0-or-later

"""Run file operations on disposable inputs. Stand in for the Apple tools on Linux."""

import gzip
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest

import fm_synth_presets
from test_installers import expected_files
from workflow_test_env import workflow_env

SCRIPTS = Path(__file__).resolve().parent
BASH = shutil.which("bash")
if os.name == "nt":
    BASH = str(Path(os.environ.get("ProgramFiles", "C:/Program Files")) / "Git/bin/bash.exe")


class FileScripts(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.dist = self.root / "dist"
        self.dist.mkdir()

    def run_script(self, name, *args, **env):
        return subprocess.run([BASH, (SCRIPTS / name).as_posix(), *args], cwd=self.root,
                              env=workflow_env(**env), capture_output=True, text=True, timeout=60)

    def run_python(self, name, *args):
        return subprocess.run([sys.executable, "-I", SCRIPTS / name, *args], cwd=self.root,
                              env=workflow_env(), capture_output=True, text=True, timeout=30)

    def test_duplicate_xml_ids_do_not_hide_changes(self):
        for name in ("before", "after"):
            (self.root / name).write_text(f'<Set><Item Id="1">{name}</Item><Item Id="1"/></Set>')
        result = self.run_python("als-diff.py", "before", "after")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("'before' -> 'after'", result.stdout)

    def test_existing_frames_prevent_mixing_recordings(self):
        frame = self.dist / "f0009.jpg"
        frame.write_bytes(b"old")
        result = self.run_python("video_frames.py", "extract", "movie.mp4", "dist")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("already contains frames", result.stderr)
        self.assertEqual(frame.read_bytes(), b"old")

    def test_oversize_preset_does_not_replace_a_good_file(self):
        params = {key for _, _, values in fm_synth_presets.PRESETS.values() for key in values}
        device = {"id": "fm-synth", "params": [{"id": key, "default": 0} for key in params]}
        device["params"].append({"id": "extra", "default": "x" * 65536})
        (self.root / "devices.json").write_text(json.dumps([device]))
        name = next(iter(fm_synth_presets.PRESETS.values()))[0]
        preset = self.root / "presets/fm-synth" / f"{name}.fm-synth.preset.suhina"
        preset.parent.mkdir(parents=True)
        preset.write_bytes(b"good")
        result = self.run_python("fm_synth_presets.py", "devices.json")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("size limit", result.stderr)
        self.assertEqual(preset.read_bytes(), b"good")

    def test_extract_keeps_good_xml_and_reports_failure_after_later_success(self):
        (self.root / "bad.als").write_bytes(b"not gzip")
        old = self.root / "bad.als.xml"
        old.write_bytes(b"old")
        (self.root / "new clip.alc").write_bytes(gzip.compress(b"<clip/>"))
        result = self.run_script("als-extract.sh", "bad.als", "new clip.alc", "missing")
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(old.read_bytes(), b"old")
        self.assertEqual((self.root / "new clip.alc.xml").read_bytes(), b"<clip/>")
        self.assertFalse(list(self.root.glob(".als-extract.*")))
        self.assertNotEqual(self.run_script("als-extract.sh", "bad.als", "new clip.alc").returncode, 0)
        self.assertEqual(self.run_script("als-extract.sh", "new clip.alc").returncode, 0)

    @unittest.skipIf(os.name == "nt", "the whole path would pass Windows's path limit")
    def test_extract_takes_a_name_as_long_as_its_xml_allows(self):
        name = "x" * 247 + ".als"
        (self.root / name).write_bytes(gzip.compress(b"<set/>"))
        result = self.run_script("als-extract.sh", name)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual((self.root / (name + ".xml")).read_bytes(), b"<set/>")

    def make_release(self):
        for name in expected_files("nightly"):
            data = name.encode()
            (self.dist / name).write_bytes(data)
            suffix = f" *{name}\r\n" if "windows" in name else f"  {name}\n"
            (self.dist / (name + ".sha256")).write_bytes((hashlib.sha256(data).hexdigest() + suffix).encode())

    def test_release_outputs_only_verified_files(self):
        self.make_release()
        result = self.run_script("release_packages_check.sh", "dist", "nightly")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertCountEqual(result.stdout.splitlines(), ["dist/" + p.name for p in self.dist.iterdir()])
        workflow = (SCRIPTS.parent / ".github/workflows/release.yml").read_text(encoding="utf-8")
        self.assertEqual(workflow.count('"${assets[@]}"'), 3)
        self.assertNotIn(" dist/* \\", workflow)

    def test_release_rejects_bad_pairs_and_extra_files_without_listing_any(self):
        package = self.dist / expected_files("nightly")[0]
        checksum = package.with_name(package.name + ".sha256")
        digest = hashlib.sha256(package.name.encode()).hexdigest().encode()
        for path, content in [(package, None), (package, b""), (package, b"wrong"), (checksum, None),
                              (checksum, b""), (checksum, digest + b"  wrong\n"),
                              (checksum, digest + b"  " + package.name.encode() + b"\nextra\n"),
                              (self.dist / ".extra", b"extra")]:
            with self.subTest(path=path, content=content):
                self.make_release()
                if content is None:
                    path.unlink()
                else:
                    path.write_bytes(content)
                result = self.run_script("release_packages_check.sh", "dist", "nightly")
                self.assertNotEqual(result.returncode, 0)
                self.assertEqual(result.stdout, "")

    @unittest.skipIf(os.name == "nt", "requires POSIX symbolic links")
    def test_app_bundle_preserves_inputs_on_failure_and_refuses_a_second_run(self):
        script = self.root / "scripts" / "macos_app.sh"
        script.parent.mkdir()
        shutil.copyfile(SCRIPTS / script.name, script)
        (self.root / "third_party/faust-libraries").mkdir(parents=True)
        for tool in ("sips", "iconutil", "plutil", "codesign"):
            stub = self.root / tool
            stub.write_text('#!/bin/sh\nexit 0\n')
            stub.chmod(0o755)
        env = {"PATH": str(self.root) + os.pathsep + os.environ["PATH"]}
        bins = ("suhina", "suhina-cli", "suhina-plugin-host", "suhina-lua-runner")
        for binary in bins[:-1]:
            (self.dist / binary).write_text(binary)
        app = self.dist / "Suhina.app"
        self.assertNotEqual(self.run_script(script, "dist", "1.0", **env).returncode, 0)
        self.assertFalse(app.exists())
        (self.dist / bins[-1]).write_text(bins[-1])
        (self.root / "codesign").write_text("#!/bin/sh\nexit 1\n")
        self.assertNotEqual(self.run_script(script, "dist", "1.0", **env).returncode, 0)
        self.assertCountEqual([p.name for p in self.dist.iterdir()], bins)
        (self.root / "codesign").write_text("#!/bin/sh\nexit 0\n")
        result = self.run_script(script, "dist", "1.0", **env)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertNotEqual(self.run_script(script, "dist", "1.0", **env).returncode, 0)
        self.assertTrue((self.dist / "suhina-cli").is_symlink())
        for binary in bins:
            self.assertEqual((app / "Contents/MacOS" / binary).read_text(), binary)

    @unittest.skipIf(os.name == "nt", "requires POSIX symbolic links")
    def test_disk_image_replaced_only_after_verification(self):
        (self.dist / "Suhina.app").mkdir()
        image = self.root / "app.dmg"
        image.write_bytes(b"good")
        for name, script in [("ditto", 'cp -R "$1" "$2"'), ("codesign", "exit 0"),
                             ("hdiutil", 'if [ "$1" = verify ]; then exit "$VERIFY"; fi\nfor file do :; done\nprintf new > "$file"')]:
            stub = self.root / name
            stub.write_text("#!/bin/sh\n" + script + "\n")
            stub.chmod(0o755)
        for status, expected in [(1, b"good"), (0, b"new")]:
            result = self.run_script("macos_dmg.sh", "dist", "app.dmg", VERIFY=str(status),
                                     PATH=str(self.root) + os.pathsep + os.environ["PATH"])
            self.assertEqual(result.returncode, status, result.stderr)
            self.assertEqual(image.read_bytes(), expected)
