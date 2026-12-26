#!/usr/bin/env bash
# Copyright (C) 2026 The Suhina contributors
# SPDX-License-Identifier: GPL-3.0-or-later

# Checks that a release's folder holds every platform's package and installers, each with its
# verified checksum. Prints only the paths to upload, one per line (.github/workflows/release.yml).
#
#   scripts/release_packages_check.sh DIST NAME [--without-macos]
#
# DIST is the folder the artifacts were downloaded into, NAME the version part of the package
# names (suhina-NAME-linux-x86_64.tar.gz and so on). With --without-macos the macOS files may be
# missing: a nightly is published without them when their build did not succeed (docs/releasing.md
# › A nightly without macOS). Exits 1 and names what is missing when a package is not there, for
# example after one build was re-run once the others' artifacts expired.
set -euo pipefail

if [ "$#" -lt 2 ] || [ "$#" -gt 3 ] || [ "${3:---without-macos}" != "--without-macos" ]; then
  echo "usage: $0 DIST NAME [--without-macos]" >&2
  exit 2
fi
dist=$1
name=$2
without_macos=${3:-}

# One package per platform the build job's matrix makes, and the installers made from them
# (docs/releasing.md › Installers): the build job's for Windows and macOS, linux-installers' for
# Linux. The installers' names never begin like a package's, `suhina-NAME-<platform>.`, which
# an older updater picks its package by.
expected=(
  "suhina-$name-linux-x86_64.tar.gz"
  "suhina-$name-windows-x86_64.zip"
  "suhina-$name-macos-universal.tar.gz"
  "suhina-$name-windows-x86_64-setup.exe"
  "Suhina-$name-macos-universal.dmg"
  "suhina_${name}_amd64.deb"
  "Suhina-$name-x86_64.AppImage"
  "Suhina-$name-x86_64.flatpak"
)

# Include hidden entries in the count. Every expected file must be present
# exactly once and only these paths are passed to gh release create.
shopt -s dotglob nullglob
entries=("$dist"/*)
files=()
for package in "${expected[@]}"; do
  if [ -n "$without_macos" ] && [[ "$package" == *-macos-universal.* ]]; then continue; fi
  for file in "$package" "$package.sha256"; do
    if [[ ! -f "$dist/$file" || -L "$dist/$file" || ! -s "$dist/$file" ]]; then
      echo "::error::$file is missing, empty or not a regular file. Re-run the whole workflow." >&2
      exit 1
    fi
    files+=("$dist/$file")
  done
  # The Windows runner may write CRLF and the binary marker. Compare the
  # complete record, including the basename, without following a supplied path.
  if command -v sha256sum >/dev/null; then
    actual=$(sha256sum < "$dist/$package")
  else
    actual=$(shasum -a 256 < "$dist/$package")
  fi
  if ! sed $'s/\r$//;s/ [*]/  /' "$dist/$package.sha256" |
      cmp -s - <(printf '%s  %s\n' "${actual%% *}" "$package"); then
    echo "::error::SHA-256 or filename mismatch for $package" >&2
    exit 1
  fi
done
if (( ${#entries[@]} != ${#files[@]} )); then
  echo "::error::Unexpected files in release directory" >&2
  exit 1
fi
printf '%s\n' "${files[@]}"
