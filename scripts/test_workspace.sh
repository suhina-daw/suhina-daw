#!/usr/bin/env bash
# Copyright (C) 2026 The Suhina contributors
# SPDX-License-Identifier: GPL-3.0-or-later

# Runs the full workspace tests with bounded parallelism, so a developer machine does not
# exhaust its memory building or running them.
#
#   scripts/test_workspace.sh                  two build jobs, two test threads
#   scripts/test_workspace.sh --parallel       cargo and the test harness choose their defaults
#   RUST_TEST_THREADS=1 scripts/test_workspace.sh
#
# Extra arguments go to `cargo test`; arguments after `--` reach every test binary. CI runs the
# workspace with nextest and the `ci` profile in .config/nextest.toml, not with this script.
set -euo pipefail

usage() {
    cat <<'EOF'
usage: scripts/test_workspace.sh [--parallel] [cargo test arguments...] [-- test arguments...]

  --parallel   Do not set CARGO_BUILD_JOBS or RUST_TEST_THREADS; use every core.
  -h, --help   Show this help.

By default the script sets CARGO_BUILD_JOBS=2 and RUST_TEST_THREADS=2 unless either is already
set in the environment. Set RUST_TEST_THREADS=1 for the lowest memory use.
EOF
}

parallel=0
case "${1:-}" in
    --parallel)
        parallel=1
        shift
        ;;
    -h | --help)
        usage
        exit 0
        ;;
esac

if [ "$parallel" -eq 0 ]; then
    export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-2}"
    export RUST_TEST_THREADS="${RUST_TEST_THREADS:-2}"
fi

cargo test --workspace --no-fail-fast "$@"
