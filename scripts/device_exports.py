#!/usr/bin/env python3
# Copyright (C) 2026 The Suhina contributors
# SPDX-License-Identifier: GPL-3.0-or-later
"""Build/package the experimental native-device export and run actual sandbox-host tests."""

import argparse
import json
import os
import platform
import plistlib
from pathlib import Path
import shutil
import subprocess
import sys


def find_test_library(messages: str, filename: str) -> Path:
    """Find the CDylib built for this test, including when Cargo reused a fresh artifact."""
    libraries = []
    for line in messages.splitlines():
        message = json.loads(line)
        if message["reason"] == "compiler-artifact" and message["target"]["name"] == "suhina_device_exports":
            libraries.extend(Path(path) for path in message["filenames"] if Path(path).name == filename)
    if len(libraries) != 1:
        raise RuntimeError(f"Expected one test artifact named {filename}, got {libraries}")
    return libraries[0]


def package_library(source: Path, output: Path, system: str, machine: str) -> tuple[Path, Path]:
    """Package a native library without running Cargo or loading foreign platform code."""
    architecture = {"amd64": "x86_64", "x86_64": "x86_64", "arm64": "aarch64", "aarch64": "aarch64"}.get(machine.lower())
    if system not in ("win32", "linux", "darwin") or architecture is None:
        raise ValueError(f"Unsupported plug-in platform: {system}/{machine}")
    output.mkdir(parents=True, exist_ok=True)
    clap = output / "SuhinaDevices.clap"
    bundle = output / "SuhinaDevices.vst3"

    def apple_bundle(path: Path, identifier: str) -> None:
        destination = path / "Contents" / "MacOS"
        destination.mkdir(parents=True, exist_ok=True)
        shutil.copy2(source, destination / "SuhinaDevices")
        with (path / "Contents" / "Info.plist").open("wb") as output_file:
            plistlib.dump({"CFBundleExecutable": "SuhinaDevices", "CFBundleIdentifier": identifier,
                          "CFBundlePackageType": "BNDL", "CFBundleName": "Suhina Devices"}, output_file)

    if system == "darwin":
        apple_bundle(clap, "org.suhina.devices.clap")
        apple_bundle(bundle, "org.suhina.devices.vst3")
    else:
        shutil.copy2(source, clap)
        platform_architecture = "arm64" if system == "win32" and architecture == "aarch64" else architecture
        folder = f"{platform_architecture}-{'win' if system == 'win32' else 'linux'}"
        binary = "SuhinaDevices.vst3" if system == "win32" else "SuhinaDevices.so"
        destination = bundle / "Contents" / folder
        destination.mkdir(parents=True, exist_ok=True)
        shutil.copy2(source, destination / binary)
    return clap, bundle


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=["build", "test"])
    args = parser.parse_args()
    root = Path(__file__).resolve().parent.parent
    target = Path(os.environ.get("CARGO_TARGET_DIR", root / "target")).resolve()
    filename = {"win32": "suhina_device_exports.dll", "darwin": "libsuhina_device_exports.dylib"}.get(sys.platform, "libsuhina_device_exports.so")
    if args.action == "build":
        subprocess.run(["cargo", "build", "-p", "suhina-plugin-host", "--lib", "--bin", "suhina-plugin-host", "--features", "device-exports"], cwd=root, check=True)
        source = target / "debug" / filename
    else:
        # Match the workspace test build's dependency features. Cargo builds the host and
        # CDylib for this integration test together, but only the host goes in target/debug.
        test = ["cargo", "test", "--locked", "--workspace", "--test", "device_exports",
                "--features", "suhina-plugin-host/device-exports"]
        build = subprocess.run([*test, "--no-run", "--message-format=json-render-diagnostics"],
                               cwd=root, check=True, stdout=subprocess.PIPE, encoding="utf-8")
        source = find_test_library(build.stdout, filename)
    output = target / "device-exports"
    clap, bundle = package_library(source, output, sys.platform, platform.machine())
    print(f"CLAP: {clap}", flush=True)
    print(f"VST3: {bundle}", flush=True)
    if args.action == "test":
        environment = dict(os.environ, SUHINA_TEST_EXPORT_CLAP=str(clap), SUHINA_TEST_EXPORT_VST3=str(bundle))
        subprocess.run([*test, "--", "--ignored"], cwd=root, env=environment, check=True)


if __name__ == "__main__":
    main()
