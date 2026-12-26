# Copyright (C) 2026 The Suhina contributors
# SPDX-License-Identifier: GPL-3.0-or-later

"""Pass test inputs and basic tool paths to workflow subprocesses. Run untrusted code in isolation."""

import os


def workflow_env(**inputs):
    # Do not forward the developer's tokens, runner command files or startup hooks.
    keys = ("PATH", "SystemRoot", "COMSPEC", "PATHEXT", "TEMP", "TMP", "TMPDIR", "LANG", "LC_ALL")
    return {**{k: os.environ[k] for k in keys if k in os.environ}, **inputs}
