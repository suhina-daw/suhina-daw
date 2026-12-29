#!/usr/bin/env python3
# Copyright (C) 2026 The Suhina contributors
# SPDX-License-Identifier: GPL-3.0-or-later

"""Renders the Faust references in `crates/dsp/reference` into the golden files the tests read.

This is a development tool, not part of the build: `cargo test` never runs it, and CI does not
need Faust. See `crates/dsp/reference/README.md` for why the fixtures are not blessed from the
Rust side.

Usage:
  python3 scripts/faust_render.py                 # every scenario
  python3 scripts/faust_render.py svf-lowpass-impulse
  FAUST=/path/to/faust CXX=/path/to/c++ python3 scripts/faust_render.py

The scenarios below are the only record of what each fixture is: keep them in step with
`crates/dsp/reference/README.md` and with the test that reads the file.
"""

from __future__ import annotations

import math
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
REFERENCE = ROOT / "crates" / "dsp" / "reference"
GOLDEN = ROOT / "crates" / "dsp" / "tests" / "golden"
BUILD = ROOT / "target" / "faust"

SCENARIOS = {
    "svf-lowpass-impulse": {
        "dsp": "svf.dsp",
        "input": "impulse",
        "amplitude": 1.0,
        "frequency": 1_000.0,
        "frames": 4_096,
        "outputs": 1,
        "sample_rate": 48_000,
        "params": {"cutoff": 1_000.0, "q": math.sqrt(0.5)},
    },
    "svf-lowpass-impulse-192k": {
        "dsp": "svf.dsp",
        "input": "impulse",
        "amplitude": 1.0,
        "frequency": 1_000.0,
        "frames": 4_096,
        "outputs": 1,
        "sample_rate": 192_000,
        "params": {"cutoff": 1_000.0, "q": math.sqrt(0.5)},
    },
    "svf-lowpass-impulse-352k8": {
        "dsp": "svf.dsp",
        "input": "impulse",
        "amplitude": 1.0,
        "frequency": 1_000.0,
        "frames": 4_096,
        "outputs": 1,
        "sample_rate": 352_800,
        "params": {"cutoff": 1_000.0, "q": math.sqrt(0.5)},
    },
    "svf-lowpass-impulse-384k": {
        "dsp": "svf.dsp",
        "input": "impulse",
        "amplitude": 1.0,
        "frequency": 1_000.0,
        "frames": 4_096,
        "outputs": 1,
        "sample_rate": 384_000,
        "params": {"cutoff": 1_000.0, "q": math.sqrt(0.5)},
    },
}


def tool(variable: str, *names: str) -> str:
    """The path of a tool: the environment variable first, then the first name found."""
    if (value := os.environ.get(variable)) is not None:
        return value
    for name in names:
        if (found := shutil.which(name)) is not None:
            return found
    sys.exit(f"faust-render: {variable} is not set and none of {', '.join(names)} is on PATH")


def faust_prefix() -> Path:
    """Where the Faust headers are: the environment variable, then Homebrew, then /usr/local."""
    if (value := os.environ.get("FAUST_PREFIX")) is not None:
        prefix = Path(value)
    else:
        prefix = Path("/usr/local")
        if (brew := shutil.which("brew")) is not None:
            result = subprocess.run([brew, "--prefix", "faust"], capture_output=True, text=True)
            if result.returncode == 0:
                prefix = Path(result.stdout.strip())
    if not (prefix / "include" / "faust" / "dsp" / "dsp.h").is_file():
        sys.exit(f"faust-render: no Faust headers under {prefix}/include; set FAUST_PREFIX")
    return prefix


def run(command: list[str]) -> None:
    print("+", " ".join(command))
    subprocess.run(command, check=True)


def number(value: float) -> str:
    """A float with every digit the double holds, so the renderer and the test agree."""
    return format(value, ".17g")


def render(name: str, scenario: dict) -> None:
    build = BUILD
    build.mkdir(parents=True, exist_ok=True)
    cpp = build / f"{name}.cpp"
    executable = build / name

    run(
        [
            tool("FAUST", "faust"),
            "-lang",
            "cpp",
            "-double",
            "-a",
            str(REFERENCE / "render.cpp"),
            "-cn",
            "suhina_render",
            str(REFERENCE / scenario["dsp"]),
            "-o",
            str(cpp),
        ]
    )
    run(
        [
            tool("CXX", "c++"),
            "-std=c++17",
            "-O2",
            "-DFAUSTFLOAT=double",
            f"-I{faust_prefix() / 'include'}",
            str(cpp),
            "-o",
            str(executable),
        ]
    )

    command = [
        str(executable),
        "--sr",
        str(scenario["sample_rate"]),
        "--frames",
        str(scenario["frames"]),
        "--input",
        scenario["input"],
        "--amp",
        number(scenario["amplitude"]),
        "--freq",
        number(scenario["frequency"]),
    ]
    for path, value in scenario["params"].items():
        command += ["--set", f"{path}={number(value)}"]

    print("+", " ".join(command), ">", GOLDEN / f"{name}.f32")
    result = subprocess.run(command, stdout=subprocess.PIPE)
    if result.returncode != 0:
        sys.exit(f"faust-render: {name}: renderer exited with status {result.returncode}")
    expected = scenario["frames"] * scenario["outputs"] * 4
    if len(result.stdout) != expected:
        sys.exit(f"faust-render: {name}: {len(result.stdout)} bytes, expected {expected}")
    GOLDEN.mkdir(parents=True, exist_ok=True)
    target = GOLDEN / f"{name}.f32"
    temporary_path = None
    try:
        with tempfile.NamedTemporaryFile(
            mode="wb", dir=GOLDEN, prefix=f".{name}.", suffix=".tmp", delete=False
        ) as temporary:
            temporary_path = Path(temporary.name)
            temporary.write(result.stdout)
        os.replace(temporary_path, target)
    finally:
        if temporary_path is not None:
            temporary_path.unlink(missing_ok=True)
    print(f"  {len(result.stdout) // 4} samples")


def main(arguments: list[str]) -> None:
    names = arguments or sorted(SCENARIOS)
    unknown = [name for name in names if name not in SCENARIOS]
    if unknown:
        sys.exit(f"faust-render: unknown scenario(s) {', '.join(unknown)}; choose from {', '.join(sorted(SCENARIOS))}")
    for name in names:
        render(name, SCENARIOS[name])


if __name__ == "__main__":
    main(sys.argv[1:])
