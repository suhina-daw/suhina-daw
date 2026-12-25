# Copyright (C) 2026 The Suhina contributors
# SPDX-License-Identifier: GPL-3.0-or-later

"""Exercise the audio measurement client's deadline and cleanup without an audio device."""

import importlib.util
import io
from pathlib import Path
import subprocess
import unittest
from unittest import mock

SPEC = importlib.util.spec_from_file_location("measure_audio", Path(__file__).with_name("measure-audio.py"))
audio = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(audio)


class AudioClientTests(unittest.TestCase):
    def setUp(self):
        self.proc = mock.Mock(stdin=io.StringIO(), stdout=io.StringIO('{"id": 1}\n'))
        popen = mock.patch.object(subprocess, "Popen", return_value=self.proc)
        popen.start()
        self.addCleanup(popen.stop)

    def test_deadline_kills_a_stalled_server_and_closes_its_pipes(self):
        with mock.patch.object(audio.threading, "Timer") as timer:
            timer.side_effect = lambda seconds, abort: mock.Mock(start=abort)
            with self.assertRaisesRegex(TimeoutError, "initialize"):
                audio.Server("cli", ".", None)
        self.proc.kill.assert_called_once()
        self.proc.wait.assert_called_once()
        self.assertTrue(self.proc.stdin.closed and self.proc.stdout.closed)

    def test_close_reaps_a_server_that_ignores_eof(self):
        server = audio.Server("cli", ".", None)
        self.proc.wait.side_effect = [subprocess.TimeoutExpired("cli", 10), 0]
        server.close()
        self.proc.kill.assert_called_once()
        self.assertEqual(self.proc.wait.call_count, 2)

    def test_notifications_and_rpc_errors(self):
        self.proc.stdout = io.StringIO('{"method":"notice"}\n{"id":1}\n{"id":2,"error":"failed"}\n')
        with audio.closing(audio.Server("cli", ".", None)) as server:
            with self.assertRaisesRegex(RuntimeError, "failed"):
                server.run("project.tracks")
        self.proc.kill.assert_not_called()
        self.assertTrue(self.proc.stdout.closed)
