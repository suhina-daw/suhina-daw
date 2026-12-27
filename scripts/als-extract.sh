#!/usr/bin/env bash
# Copyright (C) 2026 The Suhina contributors
# SPDX-License-Identifier: GPL-3.0-or-later

# Decompress Live project/preset files (.als .alc .adg .adv: gzip-compressed XML) to .xml next to them.
# Usage: scripts/als-extract.sh <file-or-directory>...
# Then diff two variants: git diff --no-index a.xml b.xml   (or: code --diff a.xml b.xml)
set -euo pipefail
[ "$#" -gt 0 ] || { echo "usage: $0 <file-or-directory>..." >&2; exit 2; }
list=$(mktemp)
tmp=
trap 'rm -f "$list"; if [[ -n "$tmp" ]]; then rm -f "$tmp"; fi' EXIT
failed=0
for arg in "$@"; do
  case "$arg" in -*) arg="./$arg" ;; esac
  find "$arg" -type f \( -name '*.als' -o -name '*.alc' -o -name '*.adg' -o -name '*.adv' \) \
    -not -path '*/Backup/*' -print0 > "$list" || failed=1
  while IFS= read -r -d '' f; do
    # A short name beside the input: the same file system for the rename, and no longer than
    # the input's own name, which may already be near the limit.
    if ! tmp=$(mktemp "$(dirname "$f")/.als-extract.XXXXXXXX"); then
      echo "Could not extract $f" >&2
      tmp=
      failed=1
      continue
    fi
    if gzip -dc < "$f" > "$tmp" && [[ ! -d "$f.xml" ]] && mv -f "$tmp" "$f.xml"; then
      printf '%s\n' "$f.xml"
    else
      echo "Could not extract $f" >&2
      rm -f "$tmp"
      failed=1
    fi
    tmp=
  done < "$list"
done
exit "$failed"
